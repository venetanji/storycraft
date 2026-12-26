use super::*;
use crate::platform::PrivateOptions;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::BTreeMap, io::Write, path::Path};

fn detach_unknown(workspace: &mut Workspace, params: &Value) -> Result<Value, String> {
    if params["confirm"] != true {
        return Err(
            "Explicit confirm:true is required to release an unresolved reservation".into(),
        );
    }
    let reason = params["reason"]
        .as_str()
        .filter(|s| (10..=500).contains(&s.trim().len()))
        .ok_or("A reason of 10-500 characters is required")?;
    let project = workspace
        .projects
        .iter_mut()
        .find(|p| Some(p.id.as_str()) == params["project_id"].as_str())
        .ok_or("Project not found")?;
    let job = project
        .jobs
        .iter_mut()
        .find(|j| Some(j.submission_id.as_str()) == params["preparation_id"].as_str())
        .ok_or("Submitted job not found")?;
    let reservable = job.status == "submission_unknown"
        || (job.backend == Backend::BflStudio && job.status == "completed");
    if !reservable || job.downloaded || job.detached_reason.is_some() {
        return Err("Only an unknown submission or Studio output awaiting import can release its local reservation".into());
    }
    job.detached_reason = Some(reason.trim().into());
    Ok(
        json!({"preparation_id":job.submission_id,"job_id":job.id,"status":job.status,"detached_reason":job.detached_reason,"provider_cancelled":false,"late_output":"Retained in library without changing the selected take"}),
    )
}

pub(super) fn build_prepared(
    project: &Project,
    backend: Backend,
    base: &str,
    params: &Value,
    submission_id: &str,
) -> Result<PreparedGeneration, String> {
    let shot_id = params["shot_id"].as_str();
    let node_id = params["node_id"].as_str();
    if shot_id.is_some() == node_id.is_some() {
        return Err("Select exactly one shot_id or generator node_id".into());
    }
    let kind = match params["kind"].as_str().unwrap_or("Image") {
        "Image" | "image" => Kind::Image,
        "Video" | "video" => Kind::Video,
        _ => return Err("MCP generation supports Image or Video".into()),
    };
    let (authored, generation) = if let Some(shot_id) = shot_id {
        let shot = project
            .shots
            .iter()
            .find(|s| s.id == shot_id && !s.black_gap)
            .ok_or("Shot not found")?;
        let prompt = if kind == Kind::Image {
            &shot.anchor_prompt
        } else {
            &shot.description
        };
        (prompt.clone(), shot.generation.clone())
    } else {
        let node = project
            .nodes
            .iter()
            .find(|n| {
                Some(n.id.as_str()) == node_id && n.design_role == Some(DesignRole::Generator)
            })
            .ok_or("Image generator not found")?;
        if kind != Kind::Image {
            return Err("Concept generators produce images".into());
        }
        (node.prompt.clone(), Generation::default())
    };
    let sheet_stage = node_id.is_some_and(|id| {
        project
            .nodes
            .iter()
            .any(|node| node.id == id && node.generator_task == Some(GeneratorTask::CharacterSheet))
    });
    let character_sheet = if sheet_stage || params.get("character_sheet").is_some() {
        if backend != Backend::BflStudio || kind != Kind::Image || node_id.is_none() {
            return Err("Character Sheet requires an image generator stage and BFL Studio".into());
        }
        if params.get("timed_keyframes").is_some() || params.get("variants").is_some() {
            return Err("Character Sheet takes one selected source, not video keyframes or concept variant overrides".into());
        }
        let saved_options = node_id
            .and_then(|id| project.nodes.iter().find(|node| node.id == id))
            .and_then(|node| node.character_sheet_options.clone());
        let defaults = saved_options.unwrap_or_else(|| crate::character_sheet::Options {
            instruction: authored.clone(),
            ..Default::default()
        });
        let mut merged = serde_json::to_value(defaults).map_err(|e| e.to_string())?;
        if let Some(value) = params.get("character_sheet") {
            for (key, value) in value
                .as_object()
                .ok_or("character_sheet must be an options object")?
            {
                merged[key] = value.clone();
            }
        }
        let mut options: crate::character_sheet::Options =
            serde_json::from_value(merged).map_err(|e| e.to_string())?;
        if let Some(prompt) = params["prompt"].as_str() {
            if params["character_sheet"].get("instruction").is_some()
                && options.instruction.trim() != prompt.trim()
            {
                return Err(
                    "Choose one Character Sheet instruction, not conflicting prompt and options"
                        .into(),
                );
            }
            options.instruction = prompt.into();
        }
        options.validate()?;
        Some(options)
    } else {
        None
    };
    if character_sheet.is_none() && params.get("source_asset_id").is_some() {
        return Err(
            "source_asset_id requires Character Sheet options or a Character Sheet stage".into(),
        );
    }
    let prompt = character_sheet
        .as_ref()
        .map(|options| options.instruction.as_str())
        .unwrap_or_else(|| params["prompt"].as_str().unwrap_or(&authored));
    if character_sheet.is_none() && prompt.trim().is_empty() {
        return Err("A generation prompt is required".into());
    }
    let default_model = if kind == Kind::Image {
        backend.default_model(&kind)
    } else {
        &generation.model
    };
    let model = params["model"]
        .as_str()
        .unwrap_or(if character_sheet.is_some() {
            crate::character_sheet::MODEL
        } else {
            default_model
        });
    if character_sheet.is_some() && model != crate::character_sheet::MODEL {
        return Err("Character Sheet uses the configured character-sheet-v1 tool".into());
    }
    let seconds = params["seconds"]
        .as_u64()
        .unwrap_or(generation.seconds as u64);
    if kind == Kind::Video && !(5..=20).contains(&seconds) {
        return Err("Video duration must be 5-20 seconds".into());
    }
    let variants = params
        .get("variants")
        .cloned()
        .map(serde_json::from_value::<BTreeMap<String, String>>)
        .transpose()
        .map_err(|e| e.to_string())?
        .unwrap_or_default();
    let camera = params
        .get("camera")
        .map(|value| value.as_str().ok_or("camera must be a string"))
        .transpose()?;
    if camera.is_some() && kind != Kind::Video {
        return Err("Camera direction is only supported for video generation".into());
    }
    let mut inputs = if character_sheet.is_some() {
        let source = params
            .get("source_asset_id")
            .map(|value| {
                value
                    .as_str()
                    .ok_or("source_asset_id must be an image asset ID")
            })
            .transpose()?;
        crate::character_sheet::compile(project, node_id.unwrap(), source, prompt)?
    } else {
        inputs::compile_with_options(
            project,
            shot_id,
            node_id,
            &kind,
            model,
            prompt,
            inputs::CompileOptions {
                variants: &variants,
                camera,
            },
        )?
    };
    if let Some(frames) = params.get("timed_keyframes") {
        let frames = frames
            .as_array()
            .ok_or("timed_keyframes must be an array")?;
        if !frames.is_empty() {
            if backend != Backend::BflStudio
                || kind != Kind::Video
                || !["flux-3-video", "flux-3-max"].contains(&model)
                || inputs.first_frame.is_none()
                || frames.len() > 9
            {
                return Err("Timed keyframes require a pinned FLUX 3 start frame and at most nine additional images".into());
            }
            let mut previous = 0.;
            for frame in frames {
                let time = frame["seconds"]
                    .as_f64()
                    .ok_or("Keyframe seconds must be finite numbers")?;
                if !time.is_finite() || time <= previous || time > seconds as f64 {
                    return Err("Keyframe times must increase strictly after zero and fit the video duration".into());
                }
                let asset_id = frame["asset_id"]
                    .as_str()
                    .ok_or("Keyframe asset_id is required")?;
                let image = project
                    .assets
                    .iter()
                    .find(|a| a.id == asset_id && a.kind == Kind::Image)
                    .ok_or("Keyframes require existing imported image assets")?;
                inputs.timed_keyframes.push(inputs::TimedKeyframe {
                    seconds: time,
                    image: inputs::reference(
                        image,
                        None,
                        format!("keyframe-{}", inputs.timed_keyframes.len() + 1),
                        "Exact timed keyframe",
                    )?,
                });
                previous = time;
            }
        }
    }
    if backend == Backend::Easel
        && (inputs.references.len() > 1
            || inputs.first_frame.is_some()
            || inputs.references.iter().any(|r| r.kind != Kind::Image))
    {
        return Err("This Easel connection cannot carry these reference inputs".into());
    }
    let resolution = params["resolution"]
        .as_str()
        .unwrap_or(if kind == Kind::Image {
            "2k"
        } else {
            &generation.resolution
        });
    Ok(PreparedGeneration {
        project: project.id.clone(),
        backend,
        base: base.into(),
        session: project
            .sessions
            .first()
            .cloned()
            .unwrap_or_else(|| "Session 1".into()),
        node: node_id.map(str::to_owned),
        shot: shot_id.map(str::to_owned),
        request: api::Request {
            kind: kind.clone(),
            model: model.into(),
            prompt: inputs.effective_prompt.clone(),
            size: "1024x1024".into(),
            seconds: seconds as u32,
            studio_options: if kind == Kind::Video {
                generation.studio_options.clone()
            } else {
                None
            },
            lyrics: String::new(),
            reference: None,
            submission_id: submission_id.into(),
            aspect_ratio: params["aspect_ratio"]
                .as_str()
                .unwrap_or(&generation.aspect_ratio)
                .into(),
            resolution: resolution.into(),
            anchor_asset_id: None,
            media_refs: inputs.references.clone(),
            first_frame: inputs.first_frame.clone(),
            timed_keyframes: inputs.timed_keyframes.clone(),
            library_bindings: Vec::new(),
            character_sheet,
            pricing_revision: None,
            studio_envelope: None,
            studio_identity: None,
        },
        inputs,
    })
}

#[derive(Clone, Serialize, Deserialize)]
struct Preparation {
    id: String,
    operation_id: String,
    params: Value,
    project: String,
    status: String,
    error: Option<String>,
    prepared: Option<PreparedGeneration>,
    auto_submit: bool,
}
#[derive(Clone, Serialize, Deserialize)]
struct RenderTask {
    shot: String,
    kind: Kind,
    preparation: Option<String>,
    #[serde(default)]
    attempt: u32,
}
#[derive(Clone, Serialize, Deserialize)]
struct RenderBatch {
    id: String,
    operation_id: String,
    params: Value,
    project: String,
    status: String,
    tasks: Vec<RenderTask>,
    error: Option<String>,
}
#[derive(Clone, Serialize, Deserialize)]
struct ExportRecord {
    id: String,
    operation_id: String,
    params: Value,
    project: String,
    status: String,
    result: Option<Value>,
    error: Option<String>,
}
#[derive(Serialize, Deserialize)]
pub(super) struct GenerationState {
    #[serde(default)]
    mcp_protocol: u32,
    preparations: Vec<Preparation>,
    batches: Vec<RenderBatch>,
    #[serde(default)]
    exports: Vec<ExportRecord>,
    #[serde(skip)]
    error: Option<String>,
}
impl Default for GenerationState {
    fn default() -> Self {
        Self {
            mcp_protocol: 1,
            preparations: Vec::new(),
            batches: Vec::new(),
            exports: Vec::new(),
            error: None,
        }
    }
}
impl GenerationState {
    pub fn load(root: &Path) -> Self {
        let path = root.join("control-generations.json");
        if !path.exists() {
            return Self::default();
        }
        match std::fs::read(&path)
            .map_err(|e| e.to_string())
            .and_then(|bytes| serde_json::from_slice::<Self>(&bytes).map_err(|e| e.to_string()))
        {
            Ok(mut state) => {
                if state.mcp_protocol == 0 {
                    for record in &mut state.preparations {
                        if record
                            .prepared
                            .as_ref()
                            .is_some_and(|p| p.backend == Backend::BflStudio)
                        {
                            record.auto_submit = false;
                        }
                    }
                    for batch in &mut state.batches {
                        if batch.status == "running" {
                            batch.status = "paused".into();
                            batch.error=Some("Saved render paused for the Studio MCP migration. Review its requests and resume explicitly.".into());
                        }
                    }
                    state.mcp_protocol = 1;
                }
                for record in &mut state.preparations {
                    if record.status == "preparing" {
                        record.status = "failed".into();
                        record.error=Some("Preparation interrupted before submission; inspect and resume the scene".into());
                    }
                }
                for export in &mut state.exports {
                    if export.status == "exporting" {
                        export.status = "failed".into();
                        export.error=Some("Export interrupted. Existing files are preserved; export again with a new operation_id.".into());
                    }
                }
                state
            }
            Err(error) => Self {
                error: Some(format!("Generation journal unavailable: {error}")),
                ..Default::default()
            },
        }
    }
    fn save(&self, root: &Path) -> Result<(), String> {
        if let Some(error) = &self.error {
            return Err(error.clone());
        }
        let path = root.join("control-generations.json");
        let temp = root.join(format!(".control-generations-{}.tmp", id()));
        let result = (|| {
            let mut file = std::fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .private_file()
                .open(&temp)?;
            file.write_all(&serde_json::to_vec(self)?)?;
            file.sync_all()?;
            std::fs::rename(&temp, &path)?;
            #[cfg(unix)]
            std::fs::File::open(root)?.sync_all()?;
            Ok::<_, anyhow::Error>(())
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(temp);
        }
        result.map_err(|e| e.to_string())
    }
}

pub(super) async fn freeze(
    mut prepared: PreparedGeneration,
    root: PathBuf,
) -> Result<PreparedGeneration, String> {
    let root_copy = root.clone();
    prepared = tokio::task::spawn_blocking(move || {
        inputs::freeze_files(&root_copy, &mut prepared.inputs)?;
        prepared.request.media_refs = prepared.inputs.references.clone();
        prepared.request.first_frame = prepared.inputs.first_frame.clone();
        prepared.request.timed_keyframes = prepared.inputs.timed_keyframes.clone();
        Ok::<_, String>(prepared)
    })
    .await
    .map_err(|e| e.to_string())??;
    if prepared.request.character_sheet.is_some() {
        return Err("The connected Studio MCP does not advertise a Character Sheet tool. Its graph and selected source are preserved; use an image generator for supported MCP generation.".into());
    }
    Ok(prepared)
}

impl App {
    pub(super) fn control_shot_has_work(&self, project_id: &str, shot_id: &str) -> bool {
        self.control_generations.error.is_some()
            || self.control_generations.preparations.iter().any(|record| {
                record.project == project_id
                    && matches!(record.status.as_str(), "preparing" | "ready")
                    && (record.params["shot_id"].as_str() == Some(shot_id)
                        || record
                            .prepared
                            .as_ref()
                            .is_some_and(|prepared| prepared.shot.as_deref() == Some(shot_id)))
            })
            || self.control_generations.batches.iter().any(|batch| {
                // A saved batch can be resumed after it stops running.
                batch.project == project_id && batch.tasks.iter().any(|task| task.shot == shot_id)
            })
    }

    fn control_start_preparation(
        &mut self,
        params: Value,
        auto_submit: bool,
    ) -> Result<Value, String> {
        let operation = params["operation_id"]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() <= 200)
            .ok_or("operation_id is required")?;
        if let Some(record) = self
            .control_generations
            .preparations
            .iter()
            .find(|r| r.operation_id == operation)
        {
            if record.params != params {
                return Err("operation_id was already used with different inputs".into());
            }
            return self.control_preparation_status(&record.id);
        }
        let project_id = params["project_id"]
            .as_str()
            .ok_or("project_id is required")?;
        let project = self
            .w
            .projects
            .iter()
            .find(|p| p.id == project_id)
            .ok_or("Project not found")?;
        let token = id();
        let base = if self.w.backend == Backend::BflStudio {
            bfl::BASE
        } else {
            &self.w.easel
        };
        let prepared = build_prepared(project, self.w.backend, base, &params, &token)?;
        let reference_count = prepared.inputs.references.len()
            + usize::from(prepared.inputs.first_frame.is_some())
            + prepared.inputs.timed_keyframes.len();
        if project.jobs.iter().any(|j| {
            j.reserves_target()
                && j.shot == prepared.shot
                && j.node == prepared.node
                && j.kind == prepared.request.kind
        }) {
            return Err("The target already has an active generation".into());
        }
        if self.control_generations.preparations.iter().any(|r| {
            r.project == project_id
                && matches!(r.status.as_str(), "preparing" | "ready")
                && r.params["shot_id"] == params["shot_id"]
                && r.params["node_id"] == params["node_id"]
                && r.params["kind"]
                    .as_str()
                    .unwrap_or("Image")
                    .eq_ignore_ascii_case(params["kind"].as_str().unwrap_or("Image"))
        }) {
            return Err("The target already has an active preparation".into());
        }
        self.control_generations.preparations.push(Preparation {
            id: token.clone(),
            operation_id: operation.into(),
            params: params.clone(),
            project: project_id.into(),
            status: "preparing".into(),
            error: None,
            prepared: None,
            auto_submit,
        });
        if let Err(error) = self.control_generations.save(&self.root) {
            self.control_generations.preparations.pop();
            return Err(error);
        }
        self.notice=format!("Checking {reference_count} selected reference files in the background. The MCP agent will attach their Library IDs.");
        let root = self.root.clone();
        let tx = self.tx.clone();
        let event_token = token.clone();
        self.runtime.spawn(async move {
            let result = freeze(prepared, root).await;
            let _ = tx.send(Event::ControlPrepared(event_token, Box::new(result)));
        });
        self.control_preparation_status(&token)
    }
    fn control_preparation_status(&self, token: &str) -> Result<Value, String> {
        let record = self
            .control_generations
            .preparations
            .iter()
            .find(|r| r.id == token);
        let Some(record) = record else {
            return self.w.projects.iter().find_map(|project|project.jobs.iter().find(|job|job.submission_id==token&&job.mcp.is_some()).map(|job|json!({"preparation_id":token,"status":"submitted","project_id":project.id,"studio_sign_in_required":desktop_generation::studio_sign_in_required(job),"job":job}))).ok_or_else(||"Preparation not found".into());
        };
        let job = self
            .w
            .projects
            .iter()
            .find(|p| p.id == record.project)
            .and_then(|p| p.jobs.iter().find(|j| j.submission_id == record.id));
        let studio_sign_in_required = job.is_some_and(desktop_generation::studio_sign_in_required);
        let job=job.map(|j|json!({"id":j.id,"submission_id":j.submission_id,"status":j.status,"downloaded":j.downloaded,"download_error":j.download_error,"shot_id":j.shot,"node_id":j.node,"model":j.model,"detached_reason":j.detached_reason,"detail":if j.status=="failed"||j.status=="submission_unknown" {j.detail.chars().take(1200).collect::<String>()} else {String::new()}}));
        Ok(
            json!({"preparation_id":record.id,"status":if job.is_some(){"submitted"}else{&record.status},"error":record.error,"studio_sign_in_required":studio_sign_in_required,"job":job,"review":record.prepared.as_ref().map(|p|json!({"project_id":p.project,"shot_id":p.shot,"node_id":p.node,"request":p.request,"inputs":p.inputs}))}),
        )
    }
    fn control_submit_preparation(&mut self, token: &str, desktop: bool) -> Result<Value, String> {
        let record = self
            .control_generations
            .preparations
            .iter()
            .find(|r| r.id == token)
            .cloned()
            .ok_or("Preparation not found")?;
        if self
            .w
            .projects
            .iter()
            .find(|p| p.id == record.project)
            .is_some_and(|p| p.jobs.iter().any(|j| j.submission_id == token))
        {
            return self.control_preparation_status(token);
        }
        if record.status != "ready" {
            return Err(format!("Preparation is {}", record.status));
        }
        let prepared = record.prepared.ok_or("Frozen request missing")?;
        if desktop {
            self.submit_gui_prepared(prepared)?;
        } else {
            self.submit_prepared(prepared)?;
        }
        let record = self
            .control_generations
            .preparations
            .iter_mut()
            .find(|r| r.id == token)
            .unwrap();
        record.status = "submitted".into();
        self.control_generations.save(&self.root)?;
        self.control_preparation_status(token)
    }
    pub(super) fn control_prepared(
        &mut self,
        token: String,
        result: Result<PreparedGeneration, String>,
    ) {
        if !self
            .control_generations
            .preparations
            .iter()
            .any(|record| record.id == token && record.status == "preparing")
        {
            return;
        }
        if let Ok(prepared) = &result {
            self.record_library_bindings(&prepared.project, &prepared.inputs.library_bindings);
        }
        if let Some(record) = self
            .control_generations
            .preparations
            .iter_mut()
            .find(|r| r.id == token)
        {
            match result {
                Ok(prepared) => {
                    record.prepared = Some(prepared);
                    record.status = "ready".into();
                }
                Err(error) => {
                    record.error = Some(error);
                    record.status = "failed".into();
                }
            }
        }
        if let Err(error) = self.control_generations.save(&self.root) {
            self.control_generations.error = Some(error);
        }
    }
    pub(super) fn control_generation(
        &mut self,
        method: &str,
        params: Value,
    ) -> Result<Value, String> {
        if let Some(error) = &self.control_generations.error {
            return Err(error.clone());
        }
        match method {
            "generation.mcp_pending"
            | "generation.mcp_bind"
            | "generation.mcp_receipt"
            | "generation.mcp_cancel"
            | "generation.mcp_adopt"
            | "generation.mcp_import"
            | "generation.mcp_import_status" => self.control_mcp(method, params),
            "generation.detach" => self.control_apply_mutation(method, &params, |workspace| {
                detach_unknown(workspace, &params)
            }),
            "generation.recover" => {
                let token = params["preparation_id"]
                    .as_str()
                    .ok_or("preparation_id required")?;
                let (project, job) = self
                    .w
                    .projects
                    .iter()
                    .find_map(|p| {
                        p.jobs
                            .iter()
                            .find(|j| j.submission_id == token)
                            .map(|j| (p.id.clone(), j.clone()))
                    })
                    .ok_or("Submitted job not found")?;
                if job.backend == Backend::BflStudio {
                    let action = if job.mcp.is_none() {
                        "Inspect the existing Studio request and owned output. Adopt a completed historical receipt with generation.mcp_adopt before local import. Never purchase it again; an explicit detach can release its local reservation."
                    } else if job.mcp.as_ref().is_some_and(|mcp| mcp.legacy_import_only) {
                        "Import the existing historical output. This receipt cannot create a new provider call."
                    } else {
                        "Recover the existing Studio MCP operation/request, record its receipt, then import its local output. No generation is resubmitted."
                    };
                    return Ok(json!({"preparation_id":token,"job":job,"agent_action":action}));
                }
                if job.status == "completed" && !job.downloaded {
                    self.auto_downloads.remove(&job.id);
                    self.fetch_for(project, job);
                } else if !self.busy.contains(&job.id) {
                    let api = self
                        .api(&job.base, job.backend)
                        .ok_or("Job connection unavailable")?;
                    self.busy.insert(job.id.clone());
                    let tx = self.tx.clone();
                    self.runtime.spawn(async move {
                        let result = api.poll(&job).await.map_err(|e| e.to_string());
                        let _ = tx.send(Event::Polled(project, job.id, result));
                    });
                }
                self.control_preparation_status(token)
            }
            "generation.discard" => {
                let token = params["preparation_id"]
                    .as_str()
                    .ok_or("preparation_id required")?;
                if self
                    .w
                    .projects
                    .iter()
                    .any(|p| p.jobs.iter().any(|j| j.submission_id == token))
                {
                    return Err(
                        "This request was already submitted. Discard does not cancel remote jobs."
                            .into(),
                    );
                }
                let record = self
                    .control_generations
                    .preparations
                    .iter_mut()
                    .find(|r| r.id == token)
                    .ok_or("Preparation not found")?;
                record.status = "discarded".into();
                record.prepared = None;
                record.auto_submit = false;
                self.control_generations.save(&self.root)?;
                self.control_preparation_status(token)
            }
            "generation.prepare" => self.control_start_preparation(params, false),
            "generation.status" => self.control_preparation_status(
                params["preparation_id"]
                    .as_str()
                    .ok_or("preparation_id required")?,
            ),
            "generation.submit" | "generation.submit_desktop" => {
                if params["confirm"] != true {
                    return Err("confirm:true is required to submit generation".into());
                }
                self.control_submit_preparation(
                    params["preparation_id"]
                        .as_str()
                        .ok_or("preparation_id required")?,
                    method == "generation.submit_desktop",
                )
            }
            "concept.render" => {
                if params["confirm"] != true {
                    return Err("confirm:true is required to render".into());
                }
                self.control_start_preparation(params, true)
            }
            "timeline.export" => self.control_export(params),
            "timeline.status" => {
                let record = self
                    .control_generations
                    .exports
                    .iter()
                    .find(|r| Some(r.id.as_str()) == params["export_id"].as_str())
                    .ok_or("Export not found")?;
                serde_json::to_value(record).map_err(|e| e.to_string())
            }
            "scene.render" => self.control_start_batch(params),
            "scene.status" => {
                let batch = self
                    .control_generations
                    .batches
                    .iter()
                    .find(|b| Some(b.id.as_str()) == params["render_id"].as_str())
                    .ok_or("Render not found")?;
                Ok(
                    json!({"render_id":batch.id,"project_id":batch.project,"status":batch.status,"error":batch.error,"tasks":batch.tasks.iter().map(|t|json!({"shot_id":t.shot,"kind":t.kind,"generation":t.preparation.as_deref().map(|id|self.control_preparation_status(id))})).collect::<Vec<_>>()}),
                )
            }
            "scene.resume" => {
                let batch = self
                    .control_generations
                    .batches
                    .iter_mut()
                    .find(|b| Some(b.id.as_str()) == params["render_id"].as_str())
                    .ok_or("Render not found")?;
                if params["confirm"] != true {
                    return Err("confirm:true required".into());
                }
                for task in &mut batch.tasks {
                    if let Some(record) = self
                        .control_generations
                        .preparations
                        .iter()
                        .find(|r| Some(&r.id) == task.preparation.as_ref())
                    {
                        if matches!(record.status.as_str(), "failed" | "discarded")
                            && !self
                                .w
                                .projects
                                .iter()
                                .any(|p| p.jobs.iter().any(|j| j.submission_id == record.id))
                        {
                            task.preparation = None;
                            task.attempt += 1;
                        }
                    }
                    if let Some(record) =
                        self.control_generations
                            .preparations
                            .iter_mut()
                            .find(|record| {
                                Some(&record.id) == task.preparation.as_ref()
                                    && record.status == "ready"
                            })
                    {
                        record.auto_submit = true;
                    }
                }
                batch.status = "running".into();
                batch.error = None;
                let id = batch.id.clone();
                self.control_generations.save(&self.root)?;
                Ok(json!({"render_id":id,"status":"running"}))
            }
            _ => Err(format!("Unknown generation method: {method}")),
        }
    }
    fn control_start_batch(&mut self, params: Value) -> Result<Value, String> {
        if params["confirm"] != true {
            return Err("confirm:true is required to render a scene".into());
        }
        let operation = params["operation_id"]
            .as_str()
            .ok_or("operation_id is required")?;
        if let Some(batch) = self
            .control_generations
            .batches
            .iter()
            .find(|b| b.operation_id == operation)
        {
            if batch.params != params {
                return Err("operation_id was already used with different inputs".into());
            }
            return Ok(json!({"render_id":batch.id,"status":batch.status}));
        }
        let project_id = params["project_id"]
            .as_str()
            .ok_or("project_id is required")?;
        let project = self
            .w
            .projects
            .iter()
            .find(|p| p.id == project_id)
            .ok_or("Project not found")?;
        if params["scene_id"].as_str().is_none() && params["collection"].as_str().is_none() {
            return Err("scene_id or collection is required".into());
        }
        let scenes: HashSet<_> = project
            .scenes
            .iter()
            .filter(|s| {
                params["scene_id"].as_str().is_some_and(|id| s.id == id)
                    || params["collection"]
                        .as_str()
                        .is_some_and(|c| s.collection == c)
            })
            .map(|s| s.id.as_str())
            .collect();
        let shots: Vec<_> = project
            .shots
            .iter()
            .filter(|s| !s.black_gap && scenes.contains(s.scene.as_str()))
            .collect();
        if shots.is_empty() {
            return Err("No shots in selected scene or collection".into());
        }
        if shots.len() > params["max_shots"].as_u64().unwrap_or(100) as usize {
            return Err("Selection exceeds max_shots".into());
        }
        let mut tasks = Vec::new();
        for shot in shots {
            let still = params["stills"]
                .as_array()
                .is_some_and(|a| a.iter().any(|s| s.as_str() == Some(&shot.id)));
            if params["anchors"] == true || still {
                if shot.anchor_prompt.trim().is_empty() {
                    return Err(format!("{} needs an anchor prompt", shot.title));
                }
                if !(params["skip_existing"] == true && shot.anchor_asset.is_some()) {
                    tasks.push(RenderTask {
                        shot: shot.id.clone(),
                        kind: Kind::Image,
                        preparation: None,
                        attempt: 0,
                    });
                }
            }
            if !still && !(params["skip_existing"] == true && shot.video_asset.is_some()) {
                tasks.push(RenderTask {
                    shot: shot.id.clone(),
                    kind: Kind::Video,
                    preparation: None,
                    attempt: 0,
                });
            }
        }
        let batch = RenderBatch {
            id: id(),
            operation_id: operation.into(),
            params: params.clone(),
            project: project_id.into(),
            status: "running".into(),
            tasks,
            error: None,
        };
        let response =
            json!({"render_id":batch.id,"status":batch.status,"tasks":batch.tasks.len()});
        self.control_generations.batches.push(batch);
        if let Err(error) = self.control_generations.save(&self.root) {
            self.control_generations.batches.pop();
            return Err(error);
        }
        Ok(response)
    }
    pub(super) fn control_tick(&mut self) {
        if self.control_generations.error.is_some() {
            return;
        }
        let ready: Vec<_> = self
            .control_generations
            .preparations
            .iter()
            .filter(|r| r.auto_submit && r.status == "ready")
            .map(|r| r.id.clone())
            .collect();
        for token in ready {
            if let Err(error) = self.control_submit_preparation(&token, false) {
                if let Some(record) = self
                    .control_generations
                    .preparations
                    .iter_mut()
                    .find(|r| r.id == token)
                {
                    record.status = "failed".into();
                    record.error = Some(error);
                }
                let _ = self.control_generations.save(&self.root);
            }
        }
        let Some(index) = self
            .control_generations
            .batches
            .iter()
            .position(|b| b.status == "running")
        else {
            return;
        };
        let batch = self.control_generations.batches[index].clone();
        for (task_index, task) in batch.tasks.iter().enumerate() {
            if let Some(token) = &task.preparation {
                let record = self
                    .control_generations
                    .preparations
                    .iter()
                    .find(|r| &r.id == token);
                let job = self
                    .w
                    .projects
                    .iter()
                    .find(|p| p.id == batch.project)
                    .and_then(|p| p.jobs.iter().find(|j| j.submission_id == *token));
                if let Some(job) = job {
                    if job.status == "completed" && job.downloaded {
                        continue;
                    }
                    if job.terminal() && job.status != "completed" {
                        self.control_fail_batch(
                            index,
                            format!(
                                "{}: {} ({}); submission not retried",
                                task.shot, job.status, job.id
                            ),
                        );
                    } else if !job.download_error.is_empty() {
                        self.control_fail_batch(
                            index,
                            format!("Output download failed: {}", job.download_error),
                        );
                    }
                } else if let Some(record) = record {
                    if matches!(record.status.as_str(), "failed" | "discarded") {
                        self.control_fail_batch(
                            index,
                            record.error.clone().unwrap_or_else(|| {
                                format!(
                                    "Preparation {}. Resume the scene explicitly to prepare again.",
                                    record.status
                                )
                            }),
                        );
                    }
                }
                return;
            }
            let mut params = json!({"project_id":batch.project,"shot_id":task.shot,"kind":task.kind,"operation_id":format!("{}:task:{}:{}",batch.id,task_index,task.attempt),"confirm":true});
            if task.kind == Kind::Video {
                for key in ["model", "resolution", "aspect_ratio"] {
                    if let Some(value) = batch.params.get(key) {
                        params[key] = value.clone();
                    }
                }
            }
            match self.control_start_preparation(params, true) {
                Ok(response) => {
                    self.control_generations.batches[index].tasks[task_index].preparation =
                        response["preparation_id"].as_str().map(str::to_owned);
                    let _ = self.control_generations.save(&self.root);
                }
                Err(error) => self.control_fail_batch(index, error),
            }
            return;
        }
        self.control_generations.batches[index].status = "completed".into();
        let _ = self.control_generations.save(&self.root);
    }
    fn control_fail_batch(&mut self, index: usize, error: String) {
        self.notice = format!("Scene render stopped: {error}");
        let batch = &mut self.control_generations.batches[index];
        batch.status = "blocked".into();
        batch.error = Some(error);
        let _ = self.control_generations.save(&self.root);
    }
    pub(super) fn control_export(&mut self, params: Value) -> Result<Value, String> {
        self.control_export_with_dialogue(params, None)
    }

    pub(super) fn control_export_with_dialogue(
        &mut self,
        params: Value,
        audition: Option<(&str, &str)>,
    ) -> Result<Value, String> {
        let operation = params["operation_id"]
            .as_str()
            .ok_or("operation_id required")?;
        if let Some(record) = self
            .control_generations
            .exports
            .iter()
            .find(|r| r.operation_id == operation)
        {
            if record.params != params {
                return Err("operation_id was used with different inputs".into());
            }
            return serde_json::to_value(record).map_err(|e| e.to_string());
        }
        let project_id = params["project_id"].as_str().ok_or("project_id required")?;
        let project = self
            .w
            .projects
            .iter()
            .find(|p| p.id == project_id)
            .ok_or("Project not found")?;
        if audition.is_none()
            && params["all_scenes"] != true
            && params["scene_id"].as_str().is_none()
            && params["collection"].as_str().is_none()
        {
            return Err("scene_id or collection required".into());
        }
        let scenes: HashSet<_> = project
            .scenes
            .iter()
            .filter(|s| {
                params["scene_id"].as_str().is_some_and(|id| s.id == id)
                    || params["collection"]
                        .as_str()
                        .is_some_and(|c| s.collection == c)
            })
            .map(|s| s.id.as_str())
            .collect();
        let shots: Vec<_> = project
            .shots
            .iter()
            .filter(|s| match audition {
                Some((shot, _)) => s.id == shot,
                None => params["all_scenes"] == true || scenes.contains(s.scene.as_str()),
            })
            .cloned()
            .collect();
        let alternate = audition
            .map(|(_, audio)| {
                project
                    .assets
                    .iter()
                    .find(|a| a.id == audio && a.kind == Kind::Audio)
                    .ok_or("Dialogue alternate is not an imported audio asset")
            })
            .transpose()?;
        if shots.is_empty() {
            return Err("No shots selected".into());
        }
        let timeline = sequence::Timeline::new(&shots, &project.assets);
        let mut clips = Vec::new();
        let locators = scene_locator::cues(project, &timeline);
        for (clip, locator) in timeline.clips.into_iter().zip(locators) {
            if clip.black_gap {
                if alternate.is_some() {
                    return Err("Dialogue auditions require a selected video take".into());
                }
                clips.push(
                    json!({"shot_id": clip.shot_id, "title":clip.title, "kind":"BlackGap",
                    "source_start":0., "duration":clip.timeline_duration()}),
                );
                continue;
            }
            let media = clip
                .video
                .or(clip.anchor)
                .ok_or_else(|| format!("{} has no rendered output", clip.title))?;
            if alternate.is_some() && media.kind != Kind::Video {
                return Err("Dialogue auditions require a selected video take".into());
            }
            clips.push(json!({"shot_id":clip.shot_id,"title":clip.title,"path":media.path,"kind":media.kind,"source_start":clip.source_start,"duration":clip.duration,
                "local_export": media.origin == "storycraft:timeline-export",
                "dialogue_path": alternate.map(|a| &a.path),
                "scene_locator": if audition.is_none() { locator } else { None }}));
        }
        let export_id = id();
        let output = self
            .root
            .join("exports")
            .join(&export_id)
            .join("trailer.mp4");
        let spec = json!({"root":self.root,"output":output,"fps":24,"width":params["width"].as_u64().unwrap_or(1280),"height":params["height"].as_u64().unwrap_or(704),"clips":clips,"assembly_module":crate::platform::resource("vendor/creative-skills/storyboard/lib/assemble.py")});
        let record = ExportRecord {
            id: export_id.clone(),
            operation_id: operation.into(),
            params: params.clone(),
            project: project_id.into(),
            status: "exporting".into(),
            result: None,
            error: None,
        };
        self.control_generations.exports.push(record.clone());
        if let Err(error) = self.control_generations.save(&self.root) {
            self.control_generations.exports.pop();
            return Err(error);
        }
        let tx = self.tx.clone();
        self.runtime.spawn(async move {
            let result = async {
                use std::process::Stdio;
                use tokio::io::AsyncWriteExt;
                let mut child =
                    tokio::process::Command::new(if cfg!(windows) { "python" } else { "python3" })
                        .arg(crate::platform::resource("scripts/storycraft-export.py"))
                        .stdin(Stdio::piped())
                        .stdout(Stdio::piped())
                        .stderr(Stdio::null())
                        .kill_on_drop(true)
                        .spawn()
                        .map_err(|e| e.to_string())?;
                child
                    .stdin
                    .take()
                    .ok_or("Export input unavailable")?
                    .write_all(&serde_json::to_vec(&spec).map_err(|e| e.to_string())?)
                    .await
                    .map_err(|e| e.to_string())?;
                let output =
                    tokio::time::timeout(Duration::from_secs(900), child.wait_with_output())
                        .await
                        .map_err(|_| "Export timed out; output files are retained".to_string())?
                        .map_err(|e| e.to_string())?;
                let value: Value =
                    serde_json::from_slice(&output.stdout).map_err(|e| e.to_string())?;
                if value["ok"] != true {
                    return Err(value["error"]
                        .as_str()
                        .unwrap_or("Export failed")
                        .to_owned());
                }
                Ok(value)
            }
            .await;
            let _ = tx.send(Event::ControlExported(export_id, result));
        });
        serde_json::to_value(record).map_err(|e| e.to_string())
    }
    pub(super) fn control_exported(&mut self, export_id: String, result: Result<Value, String>) {
        let Some(index) = self
            .control_generations
            .exports
            .iter()
            .position(|r| r.id == export_id)
        else {
            return;
        };
        let project_id = self.control_generations.exports[index].project.clone();
        match result {
            Ok(mut value) => {
                if let Some(project) = self.w.projects.iter_mut().find(|p| p.id == project_id) {
                    let asset = Asset {
                        id: id(),
                        name: format!("{} / assembled trailer", project.name),
                        path: value["output"].as_str().unwrap_or_default().into(),
                        kind: Kind::Video,
                        session: "Storycraft exports".into(),
                        origin: "storycraft:timeline-export".into(),
                        ..Default::default()
                    };
                    value["asset_id"] = json!(asset.id);
                    project.assets.push(asset);
                    if self.save() {
                        let record = &mut self.control_generations.exports[index];
                        record.status = "completed".into();
                        record.result = Some(value);
                    } else {
                        let record = &mut self.control_generations.exports[index];
                        record.status = "failed".into();
                        record.error = Some(self.notice.clone());
                    }
                }
            }
            Err(error) => {
                let record = &mut self.control_generations.exports[index];
                record.status = "failed".into();
                record.error = Some(error);
            }
        }
        let _ = self.control_generations.save(&self.root);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camera_override_changes_only_the_frozen_video_request() {
        let mut project = Project::new("Camera");
        project.shots.push(Shot {
            id: "shot".into(),
            description: "Wait.".into(),
            anchor_prompt: "Deck.".into(),
            camera: "Wide shot.".into(),
            ..Default::default()
        });
        let mut params = json!({"shot_id":"shot","kind":"Video"});
        let prepare = |params: &Value| {
            build_prepared(&project, Backend::BflStudio, bfl::BASE, params, "frozen")
        };
        let saved = prepare(&params).unwrap();
        assert!(saved.request.prompt.contains("Camera: Wide shot."));
        params["camera"] = json!("Push in.");
        let changed = prepare(&params).unwrap();
        assert_eq!(changed.inputs.camera, "Push in.");
        assert!(changed.request.prompt.contains("Camera: Push in."));
        assert_eq!(changed.request.prompt.matches("Camera:").count(), 1);
        params["camera"] = json!("");
        assert_eq!(prepare(&params).unwrap().request.prompt, "Wait.");
        for invalid in [json!(null), json!(5), json!("x".repeat(501))] {
            params["camera"] = invalid;
            assert!(prepare(&params).is_err());
        }
        params["camera"] = json!("Push in.");
        params["kind"] = json!("Image");
        assert!(prepare(&params).is_err());
        assert_eq!(project.shots[0].camera, "Wide shot.");
        assert_eq!(saved.inputs.camera, "Wide shot.");
    }

    #[test]
    fn completed_studio_output_can_release_only_its_local_reservation_with_an_explicit_reason() {
        let mut workspace = Workspace::default();
        let project = workspace.projects[0].id.clone();
        workspace.projects[0].jobs.push(Job {
            id: "historical-provider-request".into(),
            submission_id: "historical-preparation".into(),
            backend: Backend::BflStudio,
            status: "completed".into(),
            downloaded: false,
            detail: "Retained historical receipt".into(),
            ..Default::default()
        });
        let params = json!({"project_id":project,"preparation_id":"historical-preparation","confirm":true,"reason":"Keep this historical receipt and release the local target while recovering its output."});
        let result = detach_unknown(&mut workspace, &params).unwrap();
        let job = &workspace.projects[0].jobs[0];
        assert!(!job.reserves_target());
        assert_eq!(job.status, "completed");
        assert_eq!(job.detail, "Retained historical receipt");
        assert_eq!(result["provider_cancelled"], false);
        assert!(workspace.projects[0].assets.is_empty());
    }

    #[test]
    fn legacy_transport_batches_do_not_restart_when_mcp_source_is_opened() {
        let directory = tempfile::tempdir().unwrap();
        let project = Project::new("Legacy pending work");
        let prepared = PreparedGeneration {
            project: project.id.clone(),
            backend: Backend::BflStudio,
            base: bfl::BASE.into(),
            session: "Session 1".into(),
            node: None,
            shot: None,
            request: api::Request::default(),
            inputs: inputs::CompiledInputs::default(),
        };
        let legacy = json!({"preparations":[{"id":"ready","operation_id":"prepare","params":{},"project":project.id,"status":"ready","error":null,"prepared":prepared,"auto_submit":true}],"batches":[{"id":"batch","operation_id":"render","params":{},"project":project.id,"status":"running","tasks":[],"error":null}],"exports":[]});
        std::fs::write(
            directory.path().join("control-generations.json"),
            serde_json::to_vec(&legacy).unwrap(),
        )
        .unwrap();
        let state = GenerationState::load(directory.path());
        assert!(!state.preparations[0].auto_submit);
        assert_eq!(state.preparations[0].status, "ready");
        assert_eq!(state.batches[0].status, "paused");
        assert!(state.batches[0].error.as_ref().unwrap().contains("MCP"));
    }

    #[test]
    fn releasing_an_unknown_reservation_preserves_ambiguity_and_requires_confirmation() {
        let mut workspace = Workspace::default();
        let project_id = workspace.projects[0].id.clone();
        workspace.projects[0].jobs.push(Job {
            id: "remote-or-submission".into(),
            submission_id: "unresolved".into(),
            status: "submission_unknown".into(),
            ..Default::default()
        });
        let mut params = json!({"project_id":project_id,"preparation_id":"unresolved","reason":"GET reconciliation found no indexed request; deliberate alternative take.","confirm":false});
        assert!(workspace.projects[0].jobs[0].reserves_target());
        assert!(detach_unknown(&mut workspace, &params).is_err());
        assert!(workspace.projects[0].jobs[0].detached_reason.is_none());
        params["confirm"] = json!(true);
        let result = detach_unknown(&mut workspace, &params).unwrap();
        assert_eq!(result["provider_cancelled"], false);
        let job = &workspace.projects[0].jobs[0];
        assert_eq!(job.status, "submission_unknown");
        assert!(!job.reserves_target());
        assert_eq!(job.submission_id, "unresolved");
        assert!(detach_unknown(&mut workspace, &params).is_err());
    }

    #[test]
    fn discarded_scene_preparation_blocks_and_can_be_resumed_without_a_post() {
        let directory = tempfile::tempdir().unwrap();
        let store = store::Store::open(&directory.path().join("workspace.sqlite")).unwrap();
        let workspace = Workspace::default();
        let project = workspace.projects[0].id.clone();
        let mut app = App::with_context(
            &egui::Context::default(),
            directory.path().into(),
            store,
            workspace,
        );
        app.control_generations.preparations.push(Preparation {
            id: "unsubmitted".into(),
            operation_id: "prepare".into(),
            params: json!({}),
            project: project.clone(),
            status: "discarded".into(),
            error: None,
            prepared: None,
            auto_submit: false,
        });
        app.control_generations.batches.push(RenderBatch {
            id: "batch".into(),
            operation_id: "render".into(),
            params: json!({}),
            project,
            status: "running".into(),
            tasks: vec![RenderTask {
                shot: "shot".into(),
                kind: Kind::Image,
                preparation: Some("unsubmitted".into()),
                attempt: 0,
            }],
            error: None,
        });
        app.control_tick();
        assert_eq!(app.control_generations.batches[0].status, "blocked");
        app.control_generation("scene.resume", json!({"render_id":"batch","confirm":true}))
            .unwrap();
        let batch = &app.control_generations.batches[0];
        assert_eq!(batch.status, "running");
        assert_eq!(batch.tasks[0].attempt, 1);
        assert!(batch.tasks[0].preparation.is_none());
        assert!(app.w.projects[0].jobs.is_empty());
    }

    #[test]
    fn character_sheet_preparation_uses_one_selected_source_and_keeps_options() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("source.png");
        std::fs::write(&path, b"reviewed source").unwrap();
        let mut project = Project::new("Character sheet");
        project.assets.push(Asset {
            id: "source".into(),
            kind: Kind::Image,
            path: path.to_string_lossy().into(),
            ..Default::default()
        });
        let concept = project.add_concept(ConceptKind::Character);
        let node = project
            .add_design_node(&concept, DesignRole::Generator, "Sheet")
            .unwrap();
        let prepared = build_prepared(&project, Backend::BflStudio, bfl::BASE,
            &json!({"node_id":node,"kind":"Image","source_asset_id":"source","character_sheet":{"preset":"ref4","mode":"quality","faceBox":[0.2,0.1,0.6,0.4],"instruction":"Keep the same costume."}}), "sheet-submission").unwrap();
        assert_eq!(prepared.request.model, "character-sheet-v1");
        assert_eq!(prepared.inputs.references.len(), 1);
        assert_eq!(prepared.inputs.references[0].asset_id, "source");
        assert!(prepared.inputs.references[0].concept_id.is_none());
        assert_eq!(
            serde_json::to_value(&prepared.request).unwrap()["character_sheet"]["preset"],
            "ref4"
        );
        assert_eq!(prepared.request.prompt, "Keep the same costume.");
    }

    #[test]
    fn character_sheet_invalid_sources_and_options_fail_before_preparation() {
        let mut project = Project::new("Invalid sheet");
        let concept = project.add_concept(ConceptKind::Character);
        let node = project
            .add_design_node(&concept, DesignRole::Generator, "Sheet")
            .unwrap();
        project
            .nodes
            .iter_mut()
            .find(|n| n.id == node)
            .unwrap()
            .prompt = "A character.".into();
        for options in [
            json!({}),
            json!({"preset":"unknown"}),
            json!({"preset":"ref4","headless":true}),
            json!({"faceBox":[0.5,0.1,0.2,0.8]}),
            json!({"source":"https://unreviewed.example/image"}),
        ] {
            assert!(build_prepared(&project, Backend::BflStudio, bfl::BASE,
                &json!({"node_id":node,"kind":"Image","source_asset_id":"missing","character_sheet":options}), "sheet-submission").is_err());
        }
    }

    #[test]
    fn character_sheet_workflow_has_a_real_sheet_stage_after_composed_character() {
        let mut project = Project::new("Real workflow");
        let concept = project.add_concept(ConceptKind::Character);
        project
            .create_concept_graph(&concept, ConceptWorkflow::CharacterSheet)
            .unwrap();
        let sheet_id = &project
            .edges
            .iter()
            .find(|(_, to)| to == &concept)
            .unwrap()
            .0;
        let sheet = project.nodes.iter().find(|n| &n.id == sheet_id).unwrap();
        assert_eq!(
            serde_json::to_value(sheet).unwrap()["generator_task"],
            "CharacterSheet"
        );
        let upstream = project.upstream_reference_nodes(sheet_id).unwrap();
        assert_eq!(upstream.len(), 1);
        assert_eq!(upstream[0].title, "Composed character");
        assert_eq!(
            project
                .upstream_reference_nodes(&upstream[0].id)
                .unwrap()
                .len(),
            3
        );
    }

    #[test]
    fn character_sheet_connected_source_freezes_and_publishes_through_existing_output_path() {
        let directory = tempfile::tempdir().unwrap();
        std::fs::create_dir(directory.path().join("assets")).unwrap();
        let source_path = directory.path().join("assets/source.png");
        std::fs::write(&source_path, b"reviewed source").unwrap();
        let mut project = Project::new("Sheet lifecycle");
        project.assets.push(Asset {
            id: "source".into(),
            path: source_path.to_string_lossy().into(),
            kind: Kind::Image,
            ..Default::default()
        });
        let concept = project.add_concept(ConceptKind::Character);
        project
            .create_concept_graph(&concept, ConceptWorkflow::CharacterSheet)
            .unwrap();
        let sheet = project
            .edges
            .iter()
            .find(|(_, to)| to == &concept)
            .unwrap()
            .0
            .clone();
        let composed = project.upstream_reference_nodes(&sheet).unwrap()[0]
            .id
            .clone();
        project
            .register_generator_output(&composed, "source")
            .unwrap();
        let mut prepared = build_prepared(
            &project,
            Backend::BflStudio,
            bfl::BASE,
            &json!({"node_id":sheet,"kind":"Image"}),
            "submission",
        )
        .unwrap();
        inputs::freeze_files(directory.path(), &mut prepared.inputs).unwrap();
        assert_eq!(prepared.inputs.references.len(), 1);
        assert_eq!(
            prepared.inputs.references[0].sha256.as_ref().unwrap().len(),
            64
        );
        let job = Job {
            id: "sheet-job".into(),
            node: Some(sheet.clone()),
            model: crate::character_sheet::MODEL.into(),
            kind: Kind::Image,
            character_sheet: prepared.request.character_sheet.clone(),
            input_snapshot: Some(prepared.inputs),
            ..Default::default()
        };
        project.jobs.push(job.clone());
        let output =
            project.accept_output(&job, "/downloaded/sheet.png", Some("remote-sheet".into()));
        assert_eq!(
            project
                .nodes
                .iter()
                .find(|n| n.id == sheet)
                .unwrap()
                .selected_image_id(),
            Some(output.as_str())
        );
        assert_eq!(
            project
                .selected_concept_variant(&concept, None)
                .unwrap()
                .unwrap()
                .id,
            output
        );
        assert_eq!(
            project
                .nodes
                .iter()
                .find(|n| n.id == composed)
                .unwrap()
                .selected_image_id(),
            Some("source")
        );
        assert_eq!(
            project.accept_output(&job, "/downloaded/sheet.png", Some("remote-sheet".into())),
            output
        );
    }

    #[test]
    fn character_sheet_options_reject_invalid_fields_with_a_real_source() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("source.png");
        std::fs::write(&path, b"source").unwrap();
        let mut project = Project::new("Validation");
        project.assets.push(Asset {
            id: "source".into(),
            kind: Kind::Image,
            path: path.to_string_lossy().into(),
            ..Default::default()
        });
        let concept = project.add_concept(ConceptKind::Character);
        let node = project
            .add_design_node(&concept, DesignRole::Generator, "Sheet")
            .unwrap();
        for options in [
            json!({"preset":"unknown"}),
            json!({"preset":"ref4","headless":true}),
            json!({"faceBox":[0.5,0.1,0.2,0.8]}),
            json!({"mode":"unknown"}),
            json!({"instruction":"x".repeat(501)}),
            json!({"source":"asset:invented"}),
        ] {
            assert!(build_prepared(&project,Backend::BflStudio,bfl::BASE,&json!({"node_id":node,"kind":"Image","source_asset_id":"source","character_sheet":options}),"submission").is_err());
        }
        assert!(build_prepared(
            &project,
            Backend::Easel,
            "http://localhost",
            &json!({"node_id":node,"kind":"Image","source_asset_id":"source","character_sheet":{}}),
            "submission"
        )
        .is_err());
    }

    #[test]
    fn character_sheet_node_options_persist_and_explicit_fields_override_them() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("source.png");
        std::fs::write(&path, b"source").unwrap();
        let mut project = Project::new("Saved sheet options");
        project.assets.push(Asset {
            id: "source".into(),
            kind: Kind::Image,
            path: path.to_string_lossy().into(),
            ..Default::default()
        });
        let concept = project.add_concept(ConceptKind::Character);
        let id = project
            .add_design_node(&concept, DesignRole::Generator, "Sheet")
            .unwrap();
        let node = project.nodes.iter_mut().find(|n| n.id == id).unwrap();
        node.generator_task = Some(GeneratorTask::CharacterSheet);
        let mut value = serde_json::to_value(&*node).unwrap();
        value["character_sheet_options"] =
            json!({"preset":"ref4","mode":"quality","instruction":"Saved costume direction."});
        *node = serde_json::from_value(value).unwrap();
        let prepared=build_prepared(&project,Backend::BflStudio,bfl::BASE,&json!({"node_id":id,"kind":"Image","source_asset_id":"source","character_sheet":{"preset":"hero"}}),"submission").unwrap();
        let options = serde_json::to_value(prepared.request.character_sheet).unwrap();
        assert_eq!(options["preset"], "hero");
        assert_eq!(options["mode"], "quality");
        assert_eq!(options["instruction"], "Saved costume direction.");
        assert_eq!(
            serde_json::to_value(project.nodes.iter().find(|n| n.id == id).unwrap()).unwrap()
                ["character_sheet_options"]["preset"],
            "ref4"
        );
    }

    #[test]
    fn shot_image_prepare_uses_flux31_and_preserves_authored_source() {
        let mut project = Project::new("Trailer v2");
        project.shots.push(Shot {
            id: "shot".into(),
            description: "The sailor steps aboard.".into(),
            anchor_prompt: "A sailor beside a wooden rail.".into(),
            ..Default::default()
        });
        let before = serde_json::to_value(&project).unwrap();
        let prepared = build_prepared(
            &project,
            Backend::BflStudio,
            bfl::BASE,
            &json!({"shot_id":"shot","kind":"Image"}),
            "submission",
        )
        .unwrap();
        assert_eq!(prepared.request.model, "flux-3-1-image");
        assert_eq!(prepared.request.prompt, "A sailor beside a wooden rail.");
        assert_eq!(serde_json::to_value(project).unwrap(), before);
    }

    #[test]
    fn generation_cannot_target_two_objects_or_empty_prompts() {
        let project = Project::new("Empty");
        for params in [
            json!({"shot_id":"a","node_id":"b","kind":"Image"}),
            json!({"kind":"Image","prompt":"Unowned request"}),
        ] {
            assert!(
                build_prepared(&project, Backend::BflStudio, bfl::BASE, &params, "id").is_err()
            );
        }
    }

    #[test]
    fn interrupted_preparation_never_becomes_an_automatic_resubmission() {
        let directory = tempfile::tempdir().unwrap();
        let state = GenerationState {
            preparations: vec![Preparation {
                id: "submission".into(),
                operation_id: "once".into(),
                params: json!({}),
                project: "project".into(),
                status: "preparing".into(),
                error: None,
                prepared: None,
                auto_submit: true,
            }],
            ..Default::default()
        };
        state.save(directory.path()).unwrap();
        let recovered = GenerationState::load(directory.path());
        assert_eq!(recovered.preparations[0].status, "failed");
        assert!(recovered.preparations[0].prepared.is_none());
        std::fs::write(directory.path().join("control-generations.json"), "corrupt").unwrap();
        let invalid = GenerationState::load(directory.path());
        assert!(invalid.error.is_some());
        assert!(invalid.save(directory.path()).is_err());
    }

    #[test]
    fn exact_first_frame_requires_the_shots_real_anchor() {
        let mut project = Project::new("Pinned");
        project.shots.push(Shot {
            id: "shot".into(),
            description: "The captain steps forward.".into(),
            use_anchor: true,
            generation: Generation {
                model: "flux-3-video".into(),
                ..Default::default()
            },
            ..Default::default()
        });
        let result = build_prepared(
            &project,
            Backend::BflStudio,
            bfl::BASE,
            &json!({"shot_id":"shot","kind":"Video"}),
            "submission",
        );
        assert!(result.err().unwrap().contains("anchor image"));
    }

    #[test]
    fn timed_keyframes_require_a_pinned_start_and_reviewed_images() {
        let mut project = Project::new("Timed frames");
        project.shots.push(Shot {
            id: "shot".into(),
            description: "The girl looks up, then Klaus answers.".into(),
            ..Default::default()
        });
        let result = build_prepared(
            &project,
            Backend::BflStudio,
            bfl::BASE,
            &json!({"shot_id":"shot","kind":"Video","model":"flux-3-video","seconds":19,
                "timed_keyframes":[{"seconds":1.5,"asset_id":"missing"}]}),
            "submission",
        );
        assert!(
            result.is_err(),
            "timed inputs must never be silently ignored"
        );
    }

    #[test]
    fn timed_keyframe_order_and_model_are_validated_before_freezing() {
        let dir = tempfile::tempdir().unwrap();
        let image = dir.path().join("image.png");
        std::fs::write(&image, b"reviewed image bytes").unwrap();
        let mut project = Project::new("Timed frames");
        project.assets.push(Asset {
            id: "image".into(),
            path: image.to_string_lossy().into(),
            kind: Kind::Image,
            ..Default::default()
        });
        project.shots.push(Shot {
            id: "shot".into(),
            description: "A listener looks up.".into(),
            anchor_asset: Some("image".into()),
            use_anchor: true,
            ..Default::default()
        });
        let mut params = json!({"shot_id":"shot","kind":"Video","model":"flux-3-video","seconds":19,
            "timed_keyframes":[{"seconds":1.5,"asset_id":"image"},{"seconds":3.0,"asset_id":"image"}]});
        let built = build_prepared(&project, Backend::BflStudio, bfl::BASE, &params, "id").unwrap();
        assert_eq!(built.inputs.first_frame.as_ref().unwrap().asset_id, "image");
        assert_eq!(built.request.timed_keyframes.len(), 2);
        assert_eq!(built.request.timed_keyframes[0].seconds, 1.5);
        assert_eq!(built.request.timed_keyframes[1].image.asset_id, "image");
        for times in [vec![0.], vec![-1.], vec![20.], vec![3., 1.5], vec![2., 2.]] {
            params["timed_keyframes"] = json!(times
                .iter()
                .map(|time| json!({"seconds":time,"asset_id":"image"}))
                .collect::<Vec<_>>());
            assert!(
                build_prepared(&project, Backend::BflStudio, bfl::BASE, &params, "id").is_err()
            );
        }
        params["timed_keyframes"] = json!([{"seconds":1.5,"asset_id":"image"}]);
        params["model"] = json!("flux-3-omni");
        assert!(build_prepared(&project, Backend::BflStudio, bfl::BASE, &params, "id").is_err());
    }

    #[test]
    fn two_frozen_requests_cannot_submit_paid_jobs_to_the_same_active_target() {
        let directory = tempfile::tempdir().unwrap();
        let store = store::Store::open(&directory.path().join("workspace.sqlite")).unwrap();
        let mut workspace = Workspace {
            backend: Backend::Easel,
            easel: "http://127.0.0.1:9".into(),
            ..Default::default()
        };
        workspace.projects[0].shots.push(Shot {
            id: "shot".into(),
            anchor_prompt: "A captain at the rail.".into(),
            ..Default::default()
        });
        let request = build_prepared(
            &workspace.projects[0],
            Backend::Easel,
            &workspace.easel,
            &json!({"shot_id":"shot","kind":"Image"}),
            "second",
        )
        .unwrap();
        workspace.projects[0].jobs.push(Job {
            id: "first".into(),
            submission_id: "first".into(),
            shot: Some("shot".into()),
            kind: Kind::Image,
            status: "queued".into(),
            ..Default::default()
        });
        let mut app = App::with_context(
            &egui::Context::default(),
            directory.path().into(),
            store,
            workspace,
        );
        assert!(app.submit_prepared(request).is_err());
        assert_eq!(app.w.projects[0].jobs.len(), 1);
    }

    #[test]
    fn ready_preparation_reserves_target_with_default_or_explicit_image_kind() {
        let directory = tempfile::tempdir().unwrap();
        let store = store::Store::open(&directory.path().join("workspace.sqlite")).unwrap();
        let mut workspace = Workspace {
            backend: Backend::Easel,
            easel: "http://127.0.0.1:9".into(),
            ..Default::default()
        };
        workspace.projects[0].shots.push(Shot {
            id: "shot".into(),
            anchor_prompt: "A captain.".into(),
            ..Default::default()
        });
        let project = workspace.projects[0].id.clone();
        let mut app = App::with_context(
            &egui::Context::default(),
            directory.path().into(),
            store,
            workspace,
        );
        app.control_generations.preparations.push(Preparation {
            id: "one".into(),
            operation_id: "one".into(),
            params: json!({"shot_id":"shot"}),
            project: project.clone(),
            status: "ready".into(),
            error: None,
            prepared: None,
            auto_submit: false,
        });
        let result = app.control_generation(
            "generation.prepare",
            json!({"operation_id":"two","project_id":project,"shot_id":"shot","kind":"Image"}),
        );
        assert!(result.err().unwrap().contains("active preparation"));
        assert_eq!(app.control_generations.preparations.len(), 1);
    }
}
