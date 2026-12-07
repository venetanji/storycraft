use crate::{api, model::*, studio_mcp};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct McpJob {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub desktop: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_at_submit: Option<Vec<Option<String>>>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub legacy_import_only: bool,
    pub request: api::Request,
    pub bindings: Vec<studio_mcp::MediaBinding>,
    pub call: Option<Value>,
    pub receipt: Option<studio_mcp::Receipt>,
    #[serde(default)]
    pub imports: Vec<ImportRecord>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct ImportRecord {
    pub operation_id: String,
    pub params: Value,
    pub status: String,
    pub asset_id: Option<String>,
    pub error: Option<String>,
}

fn text<'a>(params: &'a Value, key: &str) -> Result<&'a str, String> {
    params[key]
        .as_str()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("{key} is required"))
}

fn fields(params: &Value, allowed: &[&str]) -> Result<(), String> {
    if params
        .as_object()
        .is_none_or(|object| object.keys().any(|key| !allowed.contains(&key.as_str())))
    {
        return Err("Unsupported MCP control field; supply only the documented IDs, hashes and local media metadata".into());
    }
    Ok(())
}

fn job_mut<'a>(workspace: &'a mut Workspace, params: &Value) -> Result<&'a mut Job, String> {
    let project = text(params, "project_id")?;
    let token = text(params, "preparation_id")?;
    workspace
        .projects
        .iter_mut()
        .find(|p| p.id == project)
        .and_then(|p| p.jobs.iter_mut().find(|j| j.submission_id == token))
        .filter(|job| job.backend == Backend::BflStudio && job.mcp.is_some())
        .ok_or_else(|| "MCP generation not found; legacy receipts are preserved separately".into())
}

pub(super) fn selection(project: &Project, shot: Option<&str>, node: Option<&str>, kind: &Kind) -> Vec<Option<String>> {
    let mut values = Vec::new();
    if let Some(s) = shot.and_then(|id| project.shots.iter().find(|s| s.id == id)) {
        let selected = if *kind == Kind::Video { &s.video_asset } else { &s.anchor_asset };
        values.push(selected.clone().or_else(|| s.asset.as_ref().and_then(|id| project.assets.iter().find(|a| a.id==*id && a.kind==*kind).map(|a| a.id.clone()))));
    }
    if let Some(n) = node.and_then(|id| project.nodes.iter().find(|n| n.id == id)) {
        values.push(n.selected_variant.clone().or_else(|| n.asset.clone()));
        if let Some(scope)=n.graph_scope.as_ref().and_then(|id|project.nodes.iter().find(|x| &x.id==id)) {
            values.push(scope.selected_variant.clone().or_else(||scope.asset.clone()));
        }
    }
    values
}

fn view(job: &Job) -> Value {
    json!({"preparation_id":job.submission_id,"status":job.status,"downloaded":job.downloaded,"mcp":job.mcp})
}

fn bind(workspace: &mut Workspace, params: &Value) -> Result<Value, String> {
    fields(
        params,
        &["operation_id", "project_id", "preparation_id", "bindings"],
    )?;
    let bindings: Vec<studio_mcp::MediaBinding> =
        serde_json::from_value(params["bindings"].clone())
            .map_err(|_| "bindings must contain frozen reference hashes and Studio Library IDs")?;
    let project = workspace
        .projects
        .iter()
        .find(|p| Some(p.id.as_str()) == params["project_id"].as_str())
        .ok_or("Project not found")?;
    if let Some(job) = project
        .jobs
        .iter()
        .find(|j| Some(j.submission_id.as_str()) == params["preparation_id"].as_str())
    {
        if job.mcp.as_ref().is_some_and(|mcp| mcp.legacy_import_only) {
            return Err(
                "This historical receipt is import-only; it cannot create a new provider call"
                    .into(),
            );
        }
        if job
            .shot
            .as_ref()
            .is_some_and(|id| !project.shots.iter().any(|s| &s.id == id))
            || job
                .node
                .as_ref()
                .is_some_and(|id| !project.nodes.iter().any(|n| &n.id == id))
        {
            return Err("The original generation target was removed; prepare a new request".into());
        }
        if let Some(inputs) = &job.input_snapshot {
            crate::inputs::validate_boundary(project, job.shot.as_deref(), inputs)?;
        }
    }
    let job = job_mut(workspace, params)?;
    let mcp = job.mcp.as_mut().unwrap();
    if mcp.call.is_none() && job.status != "awaiting_agent" {
        return Err("This request is no longer waiting for an MCP agent".into());
    }
    let call = studio_mcp::build_request(&mcp.request, &bindings)?;
    if mcp.call.as_ref().is_some_and(|existing| existing != &call) {
        return Err(
            "The provider call is already frozen. Recover its operationId instead of rebinding it."
                .into(),
        );
    }
    let references = mcp.request.media_refs.clone();
    mcp.bindings = bindings.clone();
    mcp.call = Some(call.clone());
    let token = job.submission_id.clone();
    let project = workspace
        .projects
        .iter_mut()
        .find(|p| Some(p.id.as_str()) == params["project_id"].as_str())
        .unwrap();
    for reference in references {
        if let Some(node) = reference
            .concept_id
            .as_ref()
            .and_then(|id| project.nodes.iter_mut().find(|n| &n.id == id))
        {
            let binding = bindings
                .iter()
                .find(|b| b.asset_id == reference.asset_id)
                .unwrap();
            node.bfl_library.retain(|old| {
                old.status != "mcp_bound" || old.variant_asset_id != reference.asset_id
            });
            node.bfl_library.push(crate::bfl::LibraryBinding {
                status: "mcp_bound".into(),
                concept_id: node.id.clone(),
                variant_asset_id: reference.asset_id,
                sha256: binding.sha256.clone(),
                asset_id: Some(binding.remote_asset_id.clone()),
                handle: Some(reference.name),
                ..Default::default()
            });
        }
    }
    Ok(json!({"preparation_id":token,"call":call,"endpoint":studio_mcp::ENDPOINT}))
}

#[cfg(test)]
#[path = "control_mcp_tests.rs"]
mod integration_tests;

fn receipt(workspace: &mut Workspace, params: &Value) -> Result<Value, String> {
    fields(
        params,
        &[
            "operation_id",
            "project_id",
            "preparation_id",
            "provider_operation_id",
            "request_id",
            "state",
            "output_ids",
        ],
    )?;
    let mut incoming = studio_mcp::parse_receipt(params)?;
    let job = job_mut(workspace, params)?;
    if text(params, "provider_operation_id")? != job.submission_id {
        return Err("Provider operationId does not match the frozen preparation".into());
    }
    let mcp = job.mcp.as_mut().unwrap();
    if mcp.call.is_none() {
        return Err("Bind all frozen references before recording a provider receipt".into());
    }
    if let Some(previous) = &mcp.receipt {
        if previous.request_id.is_some()
            && incoming.request_id.is_some()
            && previous.request_id != incoming.request_id
        {
            return Err("Provider request identity cannot change".into());
        }
        if incoming.request_id.is_none() {
            incoming.request_id = previous.request_id.clone();
        }
        if matches!(
            previous.state.as_str(),
            "completed" | "failed" | "cancelled"
        ) && (previous.state != incoming.state || previous.output_ids != incoming.output_ids)
        {
            return Err("A terminal provider receipt cannot change its state or outputs".into());
        }
        if previous.state == "running" && incoming.state == "queued" {
            return Err("A running generation cannot return to the queue".into());
        }
    }
    job.status = incoming.state.clone();
    job.detail=serde_json::to_string(&json!({"provider":"bfl-studio-mcp","operation_id":job.submission_id,"request_id":incoming.request_id,"status":incoming.state,"provider_status":params["state"],"outputs":incoming.output_ids.iter().map(|id|json!({"id":id,"kind":if job.kind==Kind::Image{"image"}else{"video"}})).collect::<Vec<_>>()})).map_err(|e|e.to_string())?;
    mcp.receipt = Some(incoming);
    Ok(view(job))
}

fn start_import(workspace: &mut Workspace, params: &Value) -> Result<Value, String> {
    fields(
        params,
        &[
            "operation_id",
            "project_id",
            "preparation_id",
            "remote_asset_id",
            "path",
            "sha256",
            "bytes",
        ],
    )?;
    let operation = text(params, "operation_id")?;
    let path = text(params, "path")?;
    let digest = text(params, "sha256")?;
    if path.contains("://") || !std::path::Path::new(path).is_absolute() {
        return Err("Import a canonical local project-media file, never a remote URL".into());
    }
    if digest.len() != 64
        || !digest
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err("A lowercase file SHA-256 is required".into());
    }
    if !params["bytes"]
        .as_u64()
        .is_some_and(|bytes| bytes > 0 && bytes <= 512 * 1024 * 1024)
    {
        return Err("Output bytes must be between one and 512 MiB".into());
    }
    let remote = text(params, "remote_asset_id")?;
    let job = job_mut(workspace, params)?;
    let mcp = job.mcp.as_mut().unwrap();
    let receipt = mcp
        .receipt
        .as_ref()
        .filter(|r| r.state == "completed")
        .ok_or("A completed Studio MCP receipt is required before importing output")?;
    if !receipt.output_ids.iter().any(|id| id == remote) {
        return Err("The output ID is not in this generation's completed receipt".into());
    }
    if let Some(existing) = mcp.imports.iter().find(|r| r.operation_id == operation) {
        if existing.params != *params {
            return Err("Import operation was already used with different inputs".into());
        }
        return Ok(
            json!({"operation_id":operation,"status":existing.status,"asset_id":existing.asset_id,"error":existing.error}),
        );
    }
    if mcp
        .imports
        .iter()
        .any(|record| record.status != "failed" || record.asset_id.is_some())
    {
        return Err("An output import is active or complete. Reconcile its same operation_id before importing another take.".into());
    }
    mcp.imports.push(ImportRecord {
        operation_id: operation.into(),
        params: params.clone(),
        status: "importing".into(),
        asset_id: None,
        error: None,
    });
    Ok(json!({"operation_id":operation,"status":"importing"}))
}

fn import_status(workspace: &Workspace, operation: &str) -> Result<Value, String> {
    workspace.projects.iter().find_map(|project|project.jobs.iter().find_map(|job|job.mcp.as_ref()?.imports.iter().find(|r|r.operation_id==operation).map(|r|json!({"operation_id":operation,"project_id":project.id,"preparation_id":job.submission_id,"status":r.status,"asset_id":r.asset_id,"error":r.error,"sha256":r.params["sha256"],"bytes":r.params["bytes"],"remote_asset_id":r.params["remote_asset_id"]})))).ok_or_else(||"MCP output import not found".into())
}

fn cancel_queued(workspace: &mut Workspace, params: &Value) -> Result<Value, String> {
    fields(
        params,
        &["operation_id", "project_id", "preparation_id", "confirm"],
    )?;
    if params["confirm"] != true {
        return Err("confirm:true is required to cancel queued work".into());
    }
    let job = job_mut(workspace, params)?;
    if job.mcp.as_ref().unwrap().call.is_some()
        || !matches!(job.status.as_str(), "awaiting_agent" | "cancelled")
    {
        return Err("The provider call is already frozen. Recover its receipt; local cancellation cannot cancel remote work.".into());
    }
    job.status = "cancelled".into();
    Ok(view(job))
}

fn adopt_legacy(workspace: &mut Workspace, params: &Value) -> Result<Value, String> {
    fields(
        params,
        &[
            "operation_id",
            "project_id",
            "preparation_id",
            "request_id",
            "output_ids",
            "confirm",
        ],
    )?;
    if params["confirm"] != true {
        return Err("confirm:true is required to adopt a historical receipt".into());
    }
    let token = text(params, "preparation_id")?;
    if uuid::Uuid::parse_str(token).is_err() {
        return Err("The historical preparation UUID is required".into());
    }
    let incoming = studio_mcp::parse_receipt(
        &json!({"request_id":params["request_id"],"state":"completed","output_ids":params["output_ids"]}),
    )?;
    let project = text(params, "project_id")?;
    let job = workspace
        .projects
        .iter_mut()
        .find(|p| p.id == project)
        .and_then(|p| p.jobs.iter_mut().find(|j| j.submission_id == token))
        .ok_or("Historical generation not found")?;
    if job.backend != Backend::BflStudio
        || job.base != crate::bfl::BASE
        || job.status != "completed"
        || !matches!(job.kind, Kind::Image | Kind::Video)
    {
        return Err(
            "Only a completed Studio image/video receipt can be adopted for local import".into(),
        );
    }
    let request = uuid::Uuid::parse_str(&job.id)
        .map_err(|_| "The saved provider request UUID is invalid")?
        .to_string();
    if incoming.request_id.as_deref() != Some(request.as_str()) {
        return Err("The provider request UUID differs from the historical receipt".into());
    }
    if let Some(existing) = &job.mcp {
        if existing.legacy_import_only
            && serde_json::to_value(&existing.receipt).ok()
                == serde_json::to_value(Some(&incoming)).ok()
        {
            return Ok(view(job));
        }
        return Err(
            "This generation already has a provider handoff; recover its existing receipt".into(),
        );
    }
    if job.downloaded {
        return Err("The historical output is already attached".into());
    }
    if let Ok(detail) = serde_json::from_str::<Value>(&job.detail) {
        if let Some(outputs) = detail["outputs"].as_array() {
            let kind = if job.kind == Kind::Image {
                "image"
            } else {
                "video"
            };
            let mut known: Vec<_> = outputs
                .iter()
                .filter(|output| output["kind"] == kind)
                .filter_map(|output| output["id"].as_str())
                .filter_map(|value| uuid::Uuid::parse_str(value).ok())
                .map(|value| value.to_string())
                .collect();
            if !known.is_empty() {
                let mut supplied = incoming.output_ids.clone();
                known.sort();
                supplied.sort();
                if known != supplied {
                    return Err("Output UUIDs differ from the saved historical receipt".into());
                }
            }
        }
    }
    let inputs = job.input_snapshot.clone().unwrap_or_default();
    let request = api::Request {
        kind: job.kind.clone(),
        model: job.model.clone(),
        prompt: job.prompt.clone(),
        submission_id: job.submission_id.clone(),
        media_refs: inputs.references,
        first_frame: inputs.first_frame,
        timed_keyframes: inputs.timed_keyframes,
        ..Default::default()
    };
    job.mcp = Some(Box::new(McpJob {
        legacy_import_only: true,
        request,
        receipt: Some(incoming),
        ..Default::default()
    }));
    Ok(view(job))
}

fn finish_import(
    workspace: &mut Workspace,
    project: &str,
    token: &str,
    operation: &str,
    result: Result<crate::mcp_media::ImportedMedia, String>,
) -> Result<Value, String> {
    let project = workspace
        .projects
        .iter_mut()
        .find(|p| p.id == project)
        .ok_or("Target project was removed; verified local output is preserved")?;
    let index = project
        .jobs
        .iter()
        .position(|j| j.submission_id == token && j.mcp.is_some())
        .ok_or("MCP generation was removed")?;
    let job = project.jobs[index].clone();
    let record = job
        .mcp
        .as_ref()
        .unwrap()
        .imports
        .iter()
        .find(|r| r.operation_id == operation)
        .ok_or("MCP import operation was removed")?;
    if record.status == "completed" {
        return Ok(
            json!({"operation_id":operation,"status":"completed","asset_id":record.asset_id}),
        );
    }
    let (asset_id, error) = match result {
        Ok(media) => {
            if media.kind != job.kind
                || Some(media.sha256.as_str()) != record.params["sha256"].as_str()
                || Some(media.bytes) != record.params["bytes"].as_u64()
            {
                return Err("Verified output does not match the frozen import".into());
            }
            let asset = project.accept_output(
                &job,
                &media.path.to_string_lossy(),
                Some(text(&record.params, "remote_asset_id")?.into()),
            );
            if let Some(saved) = project.assets.iter_mut().find(|a| a.id == asset) {
                saved.video_info = media.video_info;
                saved.sha256 = Some(media.sha256);
                saved.bytes = Some(media.bytes);
                saved.generation_operation_id = Some(token.into());
            }
            (Some(asset), None)
        }
        Err(error) => (None, Some(error)),
    };
    let saved = &mut project.jobs[index];
    saved.download_error = error.clone().unwrap_or_default();
    let record = saved
        .mcp
        .as_mut()
        .unwrap()
        .imports
        .iter_mut()
        .find(|r| r.operation_id == operation)
        .unwrap();
    record.status = if error.is_some() {
        "failed"
    } else {
        "completed"
    }
    .into();
    record.asset_id = asset_id.clone();
    record.error = error.clone();
    Ok(json!({"operation_id":operation,"status":record.status,"asset_id":asset_id,"error":error}))
}

impl crate::App {
    pub(super) fn control_mcp(&mut self, method: &str, params: Value) -> Result<Value, String> {
        match method {
            "provider.status" => Ok(
                json!({"backend":self.w.backend,"endpoint":if self.w.backend==Backend::BflStudio {studio_mcp::ENDPOINT}else{&self.w.easel},"agent_required":self.w.backend==Backend::BflStudio,"native_catalog_connection":self.chat.studio_catalog_status(),"catalogue":"saved snapshot; use the connected Studio MCP for live authentication and model checks"}),
            ),
            "provider.select" => {
                fields(&params, &["operation_id", "backend"])?;
                let backend: Backend = serde_json::from_value(params["backend"].clone())
                    .map_err(|_| "Select BflStudio or Easel")?;
                let previous = self.w.backend;
                let result = self.control_apply_mutation(method, &params, |workspace| {
                    workspace.backend = backend;
                    Ok(json!({"backend":backend,"agent_required":backend==Backend::BflStudio}))
                })?;
                if self.w.backend != previous {
                    self.models.clear();
                    self.model = self.w.backend.default_model(&self.kind).into();
                    self.prepared = None;
                    self.confirm = false;
                    self.reference = None;
                    self.anchor_asset_id = None;
                }
                Ok(result)
            }
            "generation.mcp_pending" => Ok(
                json!({"endpoint":studio_mcp::ENDPOINT,"agent_required":true,"jobs":self.w.projects.iter().filter(|p|params["project_id"].as_str().is_none_or(|id|id==p.id)).flat_map(|p|p.jobs.iter().filter(|j|j.mcp.as_ref().is_some_and(|m| !m.desktop)&&(j.reserves_target()||j.ready_for_studio_import())).map(|j|json!({"project_id":p.id,"shot_id":j.shot,"node_id":j.node,"generation":view(j)}))).collect::<Vec<_>>()}),
            ),
            "generation.mcp_bind" => {
                self.control_apply_mutation(method, &params, |workspace| bind(workspace, &params))
            }
            "generation.mcp_receipt" => self
                .control_apply_mutation(method, &params, |workspace| receipt(workspace, &params)),
            "generation.mcp_cancel" => self.control_apply_mutation(method, &params, |workspace| {
                cancel_queued(workspace, &params)
            }),
            "generation.mcp_adopt" => self.control_apply_mutation(method, &params, |workspace| {
                adopt_legacy(workspace, &params)
            }),
            "generation.mcp_import_status" => {
                import_status(&self.w, text(&params, "operation_id")?)
            }
            "generation.mcp_import" => {
                self.control_apply_mutation(method, &params, |workspace| {
                    start_import(workspace, &params)
                })?;
                let operation = text(&params, "operation_id")?.to_owned();
                let current = import_status(&self.w, &operation)?;
                if current["status"] == "completed" {
                    return Ok(current);
                }
                if current["status"] == "failed" {
                    let job = job_mut(&mut self.w, &params)?;
                    if job
                        .mcp
                        .as_ref()
                        .unwrap()
                        .imports
                        .iter()
                        .any(|record| record.operation_id != operation && record.status != "failed")
                    {
                        return Err("This failed attempt was superseded by another import. Inspect its saved status instead of replaying it.".into());
                    }
                }
                let marker = format!("mcp-import:{operation}");
                if self.busy.insert(marker.clone()) {
                    let project = text(&params, "project_id")?.to_owned();
                    let token = text(&params, "preparation_id")?.to_owned();
                    let kind = self
                        .w
                        .projects
                        .iter()
                        .find(|p| p.id == project)
                        .and_then(|p| p.jobs.iter().find(|j| j.submission_id == token))
                        .ok_or("MCP generation not found")?
                        .kind
                        .clone();
                    if current["status"] == "failed" {
                        let old = self.w.clone();
                        let record = job_mut(&mut self.w, &params)?
                            .mcp
                            .as_mut()
                            .unwrap()
                            .imports
                            .iter_mut()
                            .find(|r| r.operation_id == operation)
                            .unwrap();
                        record.status = "importing".into();
                        record.error = None;
                        if !self.save() {
                            self.w = old;
                            self.busy.remove(&marker);
                            return Err(self.notice.clone());
                        }
                    }
                    let root = self.root.clone();
                    let source = std::path::PathBuf::from(text(&params, "path")?);
                    let sha = text(&params, "sha256")?.to_owned();
                    let bytes = params["bytes"].as_u64().ok_or("Output size missing")?;
                    let tx = self.tx.clone();
                    let key = token.clone();
                    let event_operation = operation.clone();
                    self.runtime.spawn(async move {
                        let result = tokio::task::spawn_blocking(move || {
                            crate::mcp_media::import_output(
                                &root, &source, &sha, bytes, &kind, &key,
                            )
                        })
                        .await
                        .map_err(|_| "MCP output import worker stopped".to_owned())
                        .and_then(|r| r);
                        let _ = tx.send(crate::Event::McpImported {
                            project,
                            preparation: token,
                            operation: event_operation,
                            result,
                        });
                    });
                }
                import_status(&self.w, &operation)
            }
            _ => Err("Unknown Studio MCP operation".into()),
        }
    }

    pub(super) fn control_mcp_imported(
        &mut self,
        project: &str,
        token: &str,
        operation: &str,
        result: Result<crate::mcp_media::ImportedMedia, String>,
    ) {
        self.busy.remove(&format!("mcp-import:{operation}"));
        let before = self.w.clone();
        match finish_import(&mut self.w, project, token, operation, result) {
            Ok(value) => {
                if !self.save() {
                    self.w = before;
                    return;
                }
                self.notice = if value["status"] == "completed" {
                    "Studio MCP output verified and attached to its original target.".into()
                } else {
                    format!(
                        "MCP output import failed: {}. Reconcile the same import operation.",
                        value["error"].as_str().unwrap_or("local validation failed")
                    )
                };
            }
            Err(error) => {
                self.w = before;
                self.notice = error;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn workspace() -> (Workspace, String, String) {
        let mut workspace = Workspace::default();
        let project = workspace.projects[0].id.clone();
        let token = id();
        let request = api::Request {
            submission_id: token.clone(),
            kind: Kind::Image,
            model: "flux-3-1-image".into(),
            prompt: "An anchor frame.".into(),
            aspect_ratio: "16:9".into(),
            resolution: "2k".into(),
            seconds: 5,
            ..Default::default()
        };
        workspace.projects[0].jobs.push(Job {
            id: token.clone(),
            submission_id: token.clone(),
            backend: Backend::BflStudio,
            status: "awaiting_agent".into(),
            mcp: Some(Box::new(McpJob {
                request,
                ..Default::default()
            })),
            ..Default::default()
        });
        (workspace, project, token)
    }

    #[test]
    fn binding_freezes_the_exact_paid_call_and_replays_without_mutation() {
        let (mut workspace, project, token) = workspace();
        let params = json!({"project_id":project,"preparation_id":token,"bindings":[]});
        let first = bind(&mut workspace, &params).unwrap();
        assert_eq!(first["call"]["operationId"], token);
        assert_eq!(first["call"]["waitSeconds"], 0);
        assert_eq!(workspace.projects[0].jobs[0].status, "awaiting_agent");
        let before = serde_json::to_value(&workspace).unwrap();
        assert_eq!(bind(&mut workspace, &params).unwrap(), first);
        assert_eq!(serde_json::to_value(&workspace).unwrap(), before);
    }

    #[test]
    fn receipt_retains_request_identity_and_cannot_erase_completed_outputs() {
        let (mut workspace, project, token) = workspace();
        bind(
            &mut workspace,
            &json!({"project_id":project,"preparation_id":token,"bindings":[]}),
        )
        .unwrap();
        let request = id();
        let output = id();
        let params = json!({"project_id":project,"preparation_id":token,"provider_operation_id":token,"request_id":request,"state":"ready","output_ids":[output]});
        receipt(&mut workspace, &params).unwrap();
        assert_eq!(workspace.projects[0].jobs[0].status, "completed");
        assert!(!workspace.projects[0].jobs[0].downloaded);
        assert!(workspace.projects[0].jobs[0].ready_for_studio_import());
        assert!(!workspace.projects[0].jobs[0].reserves_target());
        let before = serde_json::to_value(&workspace).unwrap();
        receipt(&mut workspace, &params).unwrap();
        assert_eq!(serde_json::to_value(&workspace).unwrap(), before);
        for changed in [
            json!({"request_id":id(),"state":"ready","output_ids":[output]}),
            json!({"request_id":request,"state":"running","output_ids":[]}),
            json!({"request_id":request,"state":"ready","output_ids":[id()]}),
        ] {
            let mut invalid = params.clone();
            for (key, value) in changed.as_object().unwrap() {
                invalid[key] = value.clone();
            }
            assert!(receipt(&mut workspace, &invalid).is_err());
            assert_eq!(serde_json::to_value(&workspace).unwrap(), before);
        }
    }

    #[test]
    fn unknown_acceptance_preserves_the_call_and_can_recover_without_repurchase() {
        let (mut workspace, project, token) = workspace();
        bind(
            &mut workspace,
            &json!({"project_id":project,"preparation_id":token,"bindings":[]}),
        )
        .unwrap();
        receipt(&mut workspace,&json!({"project_id":project,"preparation_id":token,"provider_operation_id":token,"state":"submission_unknown","output_ids":[]})).unwrap();
        assert!(workspace.projects[0].jobs[0].reserves_target());
        assert!(workspace.projects[0].jobs[0]
            .mcp
            .as_ref()
            .unwrap()
            .call
            .is_some());
        receipt(&mut workspace,&json!({"project_id":project,"preparation_id":token,"provider_operation_id":token,"request_id":id(),"state":"running","output_ids":[]})).unwrap();
        assert_eq!(workspace.projects[0].jobs[0].status, "running");
    }

    #[test]
    fn an_unclaimed_queue_entry_can_be_cancelled_but_a_frozen_provider_call_cannot() {
        let (mut workspace, project, token) = workspace();
        let params = json!({"project_id":project,"preparation_id":token,"confirm":true});
        cancel_queued(&mut workspace, &params).unwrap();
        assert_eq!(workspace.projects[0].jobs[0].status, "cancelled");
        assert!(!workspace.projects[0].jobs[0].reserves_target());
        assert!(bind(
            &mut workspace,
            &json!({"project_id":project,"preparation_id":token,"bindings":[]})
        )
        .is_err());
        cancel_queued(&mut workspace, &params).unwrap();

        let (mut claimed, project, token) = self::workspace();
        bind(
            &mut claimed,
            &json!({"project_id":project,"preparation_id":token,"bindings":[]}),
        )
        .unwrap();
        assert!(cancel_queued(
            &mut claimed,
            &json!({"project_id":project,"preparation_id":token,"confirm":true})
        )
        .is_err());
        assert!(claimed.projects[0].jobs[0].reserves_target());
    }

    #[test]
    fn generic_control_cannot_persist_unadvertised_raw_tool_response_fields() {
        let (mut workspace, project, token) = workspace();
        let before = serde_json::to_value(&workspace).unwrap();
        assert!(bind(&mut workspace,&json!({"project_id":project,"preparation_id":token,"bindings":[],"raw_response":{"signed_url":"https://example.test/private"}})).is_err());
        assert_eq!(serde_json::to_value(&workspace).unwrap(), before);
    }
}
