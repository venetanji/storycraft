mod api;
mod bfl;
mod canvas;
mod character_sheet;
mod concept_import;
mod concepts;
mod continuity;
mod control;
mod control_boundary;
mod control_generation;
mod data_dir;
mod design_library;
mod generation_review;
mod inputs;
mod interface;
mod library_sync;
mod mentions;
mod model;
mod output;
mod preview;
mod project_io;
mod sequence;
mod store;
mod ui_channel;
use eframe::egui::{self, Color32, Pos2, Rect, RichText, Stroke, Vec2};
use model::*;
use std::{
    collections::HashSet,
    path::PathBuf,
    sync::mpsc,
    time::{Duration, Instant},
};
#[derive(Clone, Copy, PartialEq)]
enum Page {
    Canvas,
    Generate,
    Library,
    Storyboard,
    Sequencer,
    Settings,
    Prompts,
}
enum Event {
    Control(control::ControlCall),
    Models(Backend, Result<serde_json::Value, String>),
    Submitted(String, Box<Job>, Result<serde_json::Value, String>),
    Polled(String, String, Result<serde_json::Value, String>),
    Downloaded(String, Box<Job>, Result<PathBuf, String>),
    MediaProbed(String, String, Result<continuity::VideoInfo, String>),
    BoundaryPrepared {
        project: String,
        shot: String,
        previous: Box<Shot>,
        source: Box<Asset>,
        asset_id: String,
        result: Result<continuity::BoundaryResult, String>,
    },
    GenerationPrepared(String, Box<Result<PreparedGeneration, String>>),
    ControlPrepared(String, Box<Result<PreparedGeneration, String>>),
    ControlExported(String, Result<serde_json::Value, String>),
    ControlBoundary(String, Result<continuity::BoundaryResult, String>),
    LibrarySynced(String, String, Result<Vec<bfl::LibraryBinding>, String>),
}
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct PreparedGeneration {
    project: String,
    backend: Backend,
    base: String,
    session: String,
    node: Option<String>,
    shot: Option<String>,
    request: api::Request,
    inputs: inputs::CompiledInputs,
}
struct App {
    store: store::Store,
    w: Workspace,
    root: PathBuf,
    page: Page,
    ui: interface::UiState,
    design: design_library::DesignState,
    preview: preview::VideoPreview,
    selected: Option<String>,
    selected_shot: Option<String>,
    selected_scene: Option<String>,
    collection: String,
    prompt_category: String,
    generation_shot: Option<String>,
    generation_node: Option<String>,
    aspect_ratio: String,
    resolution: String,
    selected_edge: Option<(String, String)>,
    show_inspector: Option<bool>,
    show_outline: Option<bool>,
    asset_filter: Option<Kind>,
    pan: Vec2,
    zoom: f32,
    session: usize,
    kind: Kind,
    prompt: String,
    lyrics: String,
    model: String,
    size: String,
    seconds: u32,
    reference: Option<PathBuf>,
    token: String,
    notice: String,
    models: Vec<String>,
    runtime: tokio::runtime::Runtime,
    tx: ui_channel::Sender<Event>,
    rx: mpsc::Receiver<Event>,
    busy: HashSet<String>,
    auto_downloads: HashSet<String>,
    recovery_attempts: HashSet<String>,
    anchor_asset_id: Option<String>,
    last_poll: Instant,
    last_save: Instant,
    last_doc: String,
    undo: Vec<Project>,
    redo: Vec<Project>,
    confirm: bool,
    prepared: Option<PreparedGeneration>,
    preparing: Option<String>,
    generation_variants: std::collections::BTreeMap<String, String>,
    link_from: Option<String>,
    search: String,
    play: bool,
    playhead: f64,
    sequence_scope: String,
    sequence_seek: bool,
    last_frame: Instant,
    control_generations: control_generation::GenerationState,
    control_boundaries: control_boundary::BoundaryState,
    controller: Option<control::Controller>,
}
impl App {
    fn new(
        cc: &eframe::CreationContext<'_>,
        root: PathBuf,
        store: store::Store,
        w: Workspace,
    ) -> Self {
        Self::with_context(&cc.egui_ctx, root, store, w)
    }
    fn with_context(ctx: &egui::Context, root: PathBuf, store: store::Store, w: Workspace) -> Self {
        egui_extras::install_image_loaders(ctx);
        interface::install_style(ctx);
        let (tx, rx) = ui_channel::channel(ctx);
        let selected_shot = w
            .projects
            .get(w.active)
            .and_then(|p| p.shots.first())
            .map(|s| s.id.clone());
        let collection = w
            .projects
            .get(w.active)
            .and_then(|p| p.scenes.first())
            .map(|s| s.collection.clone())
            .unwrap_or_default();
        let model = w.backend.default_model(&Kind::Image).into();
        let control_generations = control_generation::GenerationState::load(&root);
        let control_boundaries = control_boundary::BoundaryState::load(&root);
        let mut app = Self {
            store,
            w,
            root,
            page: Page::Storyboard,
            ui: Default::default(),
            design: Default::default(),
            preview: Default::default(),
            selected: None,
            selected_shot,
            selected_scene: None,
            collection,
            prompt_category: "Locations".into(),
            generation_shot: None,
            generation_node: None,
            aspect_ratio: "16:9".into(),
            resolution: "2k".into(),
            selected_edge: None,
            show_inspector: None,
            show_outline: None,
            asset_filter: None,
            pan: Vec2::ZERO,
            zoom: 1.,
            session: 0,
            kind: Kind::Image,
            prompt: String::new(),
            lyrics: String::new(),
            model,
            size: "1024x1024".into(),
            seconds: 4,
            reference: None,
            token: std::env::var("EASEL_API_KEY").unwrap_or_default(),
            notice: "Local workspace ready. No generation runs without confirmation.".into(),
            models: vec![],
            runtime: tokio::runtime::Runtime::new().unwrap(),
            tx,
            rx,
            busy: HashSet::new(),
            auto_downloads: HashSet::new(),
            recovery_attempts: HashSet::new(),
            anchor_asset_id: None,
            last_poll: Instant::now(),
            last_save: Instant::now(),
            last_doc: String::new(),
            undo: vec![],
            redo: vec![],
            confirm: false,
            prepared: None,
            preparing: None,
            generation_variants: Default::default(),
            link_from: None,
            search: String::new(),
            play: false,
            playhead: 0.,
            sequence_scope: String::new(),
            sequence_seek: true,
            last_frame: Instant::now(),
            control_generations,
            control_boundaries,
            controller: None,
        };
        match control::Controller::start(&app.root, app.tx.clone()) {
            Ok(controller) => app.controller = Some(controller),
            Err(error) => app.notice = format!("MCP control unavailable: {error}"),
        }
        app
    }
    fn p(&self) -> &Project {
        &self.w.projects[self.w.active]
    }
    fn pm(&mut self) -> &mut Project {
        &mut self.w.projects[self.w.active]
    }
    fn ensure_scene(&mut self) -> String {
        if let Some(key) = &self.selected_scene {
            return key.clone();
        }
        if let Some(scene) = self
            .p()
            .scenes
            .iter()
            .find(|s| self.collection.is_empty() || s.collection == self.collection)
        {
            return scene.id.clone();
        }
        self.add_scene()
    }
    fn add_scene(&mut self) -> String {
        let scene = Scene {
            id: id(),
            title: format!("Scene {}", self.p().scenes.len() + 1),
            collection: if self.collection.is_empty() {
                "Storyboard".into()
            } else {
                self.collection.clone()
            },
            ..Default::default()
        };
        let key = scene.id.clone();
        self.collection = scene.collection.clone();
        self.pm().scenes.push(scene);
        self.selected_scene = Some(key.clone());
        self.selected_shot = None;
        key
    }
    fn visible_scenes(&self) -> Vec<Scene> {
        self.p()
            .scenes
            .iter()
            .filter(|s| self.collection.is_empty() || s.collection == self.collection)
            .cloned()
            .collect()
    }
    fn visible_shots(&self) -> Vec<Shot> {
        let scenes = self.visible_scenes();
        self.p()
            .shots
            .iter()
            .filter(|s| {
                scenes.iter().any(|scene| scene.id == s.scene)
                    && self
                        .selected_scene
                        .as_ref()
                        .is_none_or(|key| key == &s.scene)
            })
            .cloned()
            .collect()
    }
    fn open_scene_preview(&mut self, scene: &str) {
        self.selected_scene = Some(scene.to_string());
        self.page = Page::Sequencer;
        self.sequence_scope.clear();
        self.play = false;
        self.playhead = 0.;
        self.sequence_seek = true;
        self.preview.pause();
    }
    fn prepare_generation(
        &mut self,
        text: String,
        kind: Kind,
        generation: Generation,
        shot: Option<String>,
        node: Option<String>,
    ) {
        self.prompt = text;
        self.kind = kind;
        self.reference = None;
        self.anchor_asset_id = None;
        self.prepared = None;
        self.preparing = None;
        self.generation_variants.clear();
        self.model = if self.w.backend == Backend::BflStudio {
            generation.model
        } else {
            self.w.backend.default_model(&self.kind).into()
        };
        self.aspect_ratio = generation.aspect_ratio;
        self.resolution = generation.resolution;
        self.seconds = generation.seconds;
        self.generation_shot = shot;
        self.generation_node = node;
        self.page = Page::Generate;
        self.show_inspector = Some(true);
        self.notice =
            "Prompt prepared with no reference media attached. Generate submits only after review."
                .into();
    }
    fn stage_shot_generation(&mut self, index: usize, kind: Kind) {
        let shot = self.p().shots[index].clone();
        let anchor = self
            .p()
            .assets
            .iter()
            .find(|a| Some(&a.id) == shot.anchor_asset.as_ref())
            .cloned();
        let generation = if kind == Kind::Image {
            Generation {
                model: self.w.backend.default_model(&Kind::Image).into(),
                aspect_ratio: shot.generation.aspect_ratio.clone(),
                resolution: "2k".into(),
                ..Default::default()
            }
        } else {
            let mut generation = shot.generation.clone();
            if generation.model == "flux-3-1-image" {
                generation.model = self.w.backend.default_model(&Kind::Video).into();
                generation.resolution = "hd".into();
            }
            generation
        };
        self.prepare_generation(
            if kind == Kind::Image {
                shot.anchor_prompt
            } else {
                shot.description
            },
            kind.clone(),
            generation,
            Some(shot.id),
            None,
        );
        if kind == Kind::Video && shot.use_anchor {
            if let Some(anchor) = anchor {
                if self.w.backend == Backend::Easel {
                    self.reference = Some(PathBuf::from(anchor.path));
                }
            }
        }
        self.page = Page::Storyboard;
        self.review_generation();
    }
    fn import_project(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("Storycraft project", &["json"])
            .pick_file()
        {
            let result = (|| -> anyhow::Result<()> {
                let project = project_io::decode(&std::fs::read_to_string(path)?)?;
                project_io::import(&mut self.w, project)?;
                Ok(())
            })();
            match result {
                Ok(()) => {
                    self.reset_selection();
                    self.notice = "Imported project JSON".into();
                    self.save();
                }
                Err(e) => self.notice = e.to_string(),
            }
        }
    }
    fn export_project(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .set_file_name("project.storycraft.json")
            .save_file()
        {
            self.notice = match project_io::encode(self.p())
                .and_then(|text| Ok(std::fs::write(path, text)?))
            {
                Ok(()) => "Exported project JSON".into(),
                Err(e) => e.to_string(),
            };
        }
    }
    fn reset_selection(&mut self) {
        self.design = Default::default();
        self.selected = None;
        self.selected_edge = None;
        self.link_from = None;
        self.selected_scene = None;
        self.selected_shot = self.p().shots.first().map(|s| s.id.clone());
        self.collection = self
            .p()
            .scenes
            .first()
            .map(|s| s.collection.clone())
            .unwrap_or_default();
        self.generation_shot = None;
        self.generation_node = None;
        self.reference = None;
        self.anchor_asset_id = None;
        self.prepared = None;
        self.confirm = false;
        self.preparing = None;
        self.generation_variants.clear();
        self.prompt.clear();
        self.session = 0;
        self.undo.clear();
        self.redo.clear();
    }
    fn discover_models(&mut self) {
        let backend = self.w.backend;
        let base = if backend == Backend::BflStudio {
            bfl::BASE
        } else {
            &self.w.easel
        };
        if let Some(api) = self.api(base, backend) {
            self.notice = format!("Checking {} connection...", backend.label());
            let tx = self.tx.clone();
            self.runtime.spawn(async move {
                let _ = tx.send(Event::Models(
                    backend,
                    api.models().await.map_err(|e| e.to_string()),
                ));
            });
        }
    }
    fn add_shot(&mut self) {
        let n = self.p().shots.len() + 1;
        let scene = self.ensure_scene();
        let shot = Shot {
            id: id(),
            scene,
            title: format!("Shot {n:02}"),
            description: String::new(),
            duration: 4.,
            asset: None,
            ..Default::default()
        };
        self.selected_shot = Some(shot.id.clone());
        self.pm().shots.push(shot);
        self.save();
    }
    fn import_script(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("Text script", &["txt"])
            .pick_file()
        {
            match std::fs::read_to_string(path) {
                Ok(text) => {
                    let before = self.p().shots.len();
                    let scene = self.ensure_scene();
                    for paragraph in text.split("\n\n").filter(|s| !s.trim().is_empty()) {
                        let shot = Shot {
                            id: id(),
                            scene: scene.clone(),
                            title: format!("Shot {:02}", self.p().shots.len() + 1),
                            description: paragraph.trim().into(),
                            duration: 4.,
                            asset: None,
                            ..Default::default()
                        };
                        self.selected_shot = Some(shot.id.clone());
                        self.pm().shots.push(shot);
                    }
                    self.notice = format!(
                        "Imported {} shots from script paragraphs",
                        self.p().shots.len() - before
                    );
                    self.save();
                }
                Err(e) => self.notice = e.to_string(),
            }
        }
    }
    fn checkpoint(&mut self) {
        self.undo.push(self.p().clone());
        if self.undo.len() > 50 {
            self.undo.remove(0);
        }
        self.redo.clear();
    }
    fn save(&mut self) -> bool {
        match self.store.save(&self.w) {
            Ok(()) => {
                self.last_doc = serde_json::to_string(&self.w).unwrap_or_default();
                true
            }
            Err(e) => {
                self.notice = format!("SAVE FAILED: {e}");
                false
            }
        }
    }
    fn api(&self, base: &str, backend: Backend) -> Option<bfl::Client> {
        if backend == Backend::BflStudio {
            return (base == bfl::BASE).then(|| {
                bfl::Client::Studio(bfl::Bfl {
                    root: self.root.clone(),
                })
            });
        }
        // A newly entered credential must not be sent to a historical job origin.
        if base.trim_end_matches('/') != self.w.easel.trim_end_matches('/') {
            return None;
        }
        api::Api::new(base, &self.token)
            .ok()
            .map(bfl::Client::Easel)
    }
    fn import(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter(
                "Media",
                &[
                    "png", "jpg", "jpeg", "webp", "mp4", "mov", "wav", "mp3", "flac",
                ],
            )
            .pick_file()
        {
            let ext = path
                .extension()
                .and_then(|x| x.to_str())
                .unwrap_or("")
                .to_lowercase();
            let kind = match ext.as_str() {
                "mp4" | "mov" => Kind::Video,
                "wav" | "mp3" | "flac" => Kind::Audio,
                _ => Kind::Image,
            };
            let key = id();
            let target = self.root.join("assets").join(format!("{key}.{ext}"));
            match std::fs::copy(&path, &target) {
                Ok(_) => {
                    let session =
                        self.p().sessions[self.session.min(self.p().sessions.len() - 1)].clone();
                    self.pm().assets.push(Asset {
                        id: key,
                        name: path
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into(),
                        path: target.to_string_lossy().into(),
                        kind,
                        session,
                        ..Default::default()
                    });
                    self.save();
                }
                Err(e) => self.notice = e.to_string(),
            }
        }
    }
    fn review_generation(&mut self) {
        if self.generation_node.as_ref().is_some_and(|id| {
            self.p().nodes.iter().any(|node| {
                &node.id == id && node.generator_task == Some(GeneratorTask::CharacterSheet)
            })
        }) {
            let params = serde_json::json!({"node_id":self.generation_node,"kind":"Image"});
            let token = id();
            let prepared = match control_generation::build_prepared(
                self.p(),
                self.w.backend,
                bfl::BASE,
                &params,
                &token,
            ) {
                Ok(value) => value,
                Err(error) => {
                    self.notice = error;
                    return;
                }
            };
            self.preparing = Some(token.clone());
            self.prepared = None;
            self.confirm = false;
            self.notice = "Checking the Character Sheet source and exact tool request...".into();
            let tx = self.tx.clone();
            let root = self.root.clone();
            self.runtime.spawn(async move {
                let result = control_generation::freeze(prepared, root).await;
                let _ = tx.send(Event::GenerationPrepared(token, Box::new(result)));
            });
            return;
        }
        let inputs = match inputs::compile_with_variants(
            self.p(),
            self.generation_shot.as_deref(),
            self.generation_node.as_deref(),
            &self.kind,
            &self.model,
            &self.prompt,
            &self.generation_variants,
        ) {
            Ok(value) => value,
            Err(error) => {
                self.notice = error;
                self.confirm = false;
                return;
            }
        };
        if self.w.backend == Backend::Easel
            && (inputs.references.len() > 1 || inputs.first_frame.is_some())
        {
            self.notice="This Easel connection has one image-reference slot. Use BFL Studio for these inputs.".into();
            return;
        }
        let max_refs = if self.kind == Kind::Image { 10 } else { 8 };
        if inputs.references.len() + usize::from(self.anchor_asset_id.is_some()) > max_refs {
            self.notice=format!("This model accepts at most {max_refs} reference images. Remove a linked image before review.");
            return;
        }
        let base = if self.w.backend == Backend::BflStudio {
            bfl::BASE.to_string()
        } else {
            self.w.easel.clone()
        };
        let mut prepared = PreparedGeneration {
            project: self.p().id.clone(),
            backend: self.w.backend,
            base,
            session: self.p().sessions[self.session.min(self.p().sessions.len() - 1)].clone(),
            node: self.generation_node.clone(),
            shot: self.generation_shot.clone(),
            request: api::Request {
                kind: self.kind.clone(),
                model: self.model.clone(),
                prompt: inputs.effective_prompt.clone(),
                size: self.size.clone(),
                seconds: self.seconds,
                lyrics: self.lyrics.clone(),
                reference: self.reference.clone(),
                submission_id: id(),
                aspect_ratio: self.aspect_ratio.clone(),
                resolution: self.resolution.clone(),
                anchor_asset_id: self.anchor_asset_id.clone(),
                media_refs: inputs.references.clone(),
                first_frame: inputs.first_frame.clone(),
                timed_keyframes: inputs.timed_keyframes.clone(),
                library_bindings: Vec::new(),
                character_sheet: None,
                pricing_revision: None,
                studio_envelope: None,
                studio_identity: None,
            },
            inputs,
        };
        let token = prepared.request.submission_id.clone();
        self.preparing = Some(token.clone());
        self.prepared = None;
        self.confirm = false;
        self.notice = "Checking the selected reference images...".into();
        let tx = self.tx.clone();
        let root = self.root.clone();
        let sync_root = root.clone();
        self.runtime.spawn(async move {
            let result = tokio::task::spawn_blocking(move || {
                inputs::freeze_files(&root, &mut prepared.inputs)?;
                prepared.request.media_refs = prepared.inputs.references.clone();
                prepared.request.first_frame = prepared.inputs.first_frame.clone();
                prepared.request.timed_keyframes = prepared.inputs.timed_keyframes.clone();
                Ok(prepared)
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|value| value);
            let result = match result {
                Ok(mut prepared) => {
                    if prepared.backend == Backend::BflStudio
                        && (!prepared.inputs.references.is_empty()
                            || prepared.inputs.first_frame.is_some())
                    {
                        match (bfl::Bfl { root: sync_root })
                            .sync_library(&prepared.inputs)
                            .await
                        {
                            Ok(bindings) => {
                                prepared.request.library_bindings = bindings.clone();
                                prepared.inputs.library_bindings = bindings;
                                Ok(prepared)
                            }
                            Err(error) => Err(format!("BFL library sync: {error}")),
                        }
                    } else {
                        Ok(prepared)
                    }
                }
                Err(error) => Err(error),
            };
            let _ = tx.send(Event::GenerationPrepared(token, Box::new(result)));
        });
    }
    fn submit(&mut self) {
        let Some(prepared) = self.prepared.take() else {
            self.notice = "Review the generation inputs again before submitting.".into();
            return;
        };
        if let Err(error) = self.submit_prepared(prepared) {
            self.notice = error;
        }
    }
    fn submit_prepared(&mut self, prepared: PreparedGeneration) -> Result<String, String> {
        if prepared.backend != self.w.backend
            || (prepared.backend == Backend::Easel && prepared.base != self.w.easel)
        {
            return Err("The connection changed. Review the request again.".into());
        }
        let project_index = self
            .w
            .projects
            .iter()
            .position(|p| p.id == prepared.project)
            .ok_or("Target project was removed")?;
        let document = &self.w.projects[project_index];
        inputs::validate_boundary(document, prepared.shot.as_deref(), &prepared.inputs)?;
        if document
            .jobs
            .iter()
            .any(|job| job.submission_id == prepared.request.submission_id)
        {
            return Ok(prepared.request.submission_id);
        }
        if document.jobs.iter().any(|job| {
            job.shot == prepared.shot
                && job.node == prepared.node
                && job.kind == prepared.request.kind
                && job.reserves_target()
        }) {
            return Err("The target already has a running or unconfirmed generation. Recover or download it before submitting another take.".into());
        }
        if prepared
            .shot
            .as_ref()
            .is_some_and(|id| !document.shots.iter().any(|s| &s.id == id))
            || prepared
                .node
                .as_ref()
                .is_some_and(|id| !document.nodes.iter().any(|n| &n.id == id))
        {
            return Err("The target shot or concept was removed. Review a new request.".into());
        }
        let base = if self.w.backend == Backend::BflStudio {
            bfl::BASE.to_string()
        } else {
            self.w.easel.clone()
        };
        let Some(api) = self.api(&base, self.w.backend) else {
            return Err("Invalid generation connection".into());
        };
        if prepared.request.kind == Kind::Audio {
            return Err("Suno generation is not connected yet.".into());
        }
        let project = prepared.project.clone();
        let submission_id = prepared.request.submission_id.clone();
        let job = Job {
            id: submission_id.clone(),
            kind: prepared.request.kind.clone(),
            status: "submitting".into(),
            prompt: prepared.request.prompt.clone(),
            session: prepared.session,
            node: prepared.node,
            downloaded: false,
            detail: String::new(),
            base,
            backend: self.w.backend,
            submission_id: submission_id.clone(),
            shot: prepared.shot,
            model: prepared.request.model.clone(),
            download_error: String::new(),
            anchor_asset_id: prepared.request.anchor_asset_id.clone(),
            input_snapshot: Some(prepared.inputs),
            detached_reason: None,
            character_sheet: prepared.request.character_sheet.clone(),
        };
        let r = prepared.request;
        self.w.projects[project_index].jobs.push(job.clone());
        if !self.save() {
            self.w.projects[project_index]
                .jobs
                .retain(|j| j.id != job.id);
            return Err(self.notice.clone());
        }
        self.busy.insert(job.id.clone());
        let tx = self.tx.clone();
        self.runtime.spawn(async move {
            let result = api.submit(r).await.map_err(|e| e.to_string());
            let _ = tx.send(Event::Submitted(project, Box::new(job), result));
        });
        Ok(submission_id)
    }
    fn probe_asset(&mut self, asset_id: &str) {
        let Some(asset) = self
            .p()
            .assets
            .iter()
            .find(|a| a.id == asset_id && a.kind == Kind::Video)
            .cloned()
        else {
            return;
        };
        let key = format!("probe:{asset_id}");
        if !self.busy.insert(key) {
            return;
        }
        let project = self.p().id.clone();
        let tx = self.tx.clone();
        self.runtime.spawn(async move {
            let id = asset.id.clone();
            let result = tokio::task::spawn_blocking(move || {
                continuity::probe(std::path::Path::new(&asset.path)).map_err(|e| e.to_string())
            })
            .await
            .unwrap_or_else(|e| Err(e.to_string()));
            let _ = tx.send(Event::MediaProbed(project, id, result));
        });
    }
    fn capture_previous_frame(&mut self, index: usize) {
        let target = self.p().shots[index].clone();
        let Some(previous) = self.p().shots[..index]
            .iter()
            .rev()
            .find(|s| s.scene == target.scene)
            .cloned()
        else {
            self.notice =
                "This is the first shot in its scene. Select an anchor image to pin its start."
                    .into();
            return;
        };
        let Some(source) = self
            .p()
            .assets
            .iter()
            .find(|a| Some(&a.id) == previous.video_asset.as_ref() && a.kind == Kind::Video)
            .cloned()
        else {
            self.notice="The previous shot needs a downloaded video before its outgoing frame can be captured.".into();
            return;
        };
        if !self.busy.insert(format!("boundary:{}", target.id)) {
            return;
        }
        let project = self.p().id.clone();
        let asset_id = id();
        let destination = self.root.join("assets").join(format!("{asset_id}.png"));
        let tx = self.tx.clone();
        self.runtime.spawn(async move {
            let previous_copy = previous.clone();
            let source_copy = source.clone();
            let result = tokio::task::spawn_blocking(move || {
                continuity::capture_boundary(&previous_copy, &source_copy, &destination)
                    .map_err(|e| e.to_string())
            })
            .await
            .unwrap_or_else(|e| Err(e.to_string()));
            let _ = tx.send(Event::BoundaryPrepared {
                project,
                shot: target.id,
                previous: Box::new(previous),
                source: Box::new(source),
                asset_id,
                result,
            });
        });
    }
    fn events(&mut self) {
        while let Ok(e) = self.rx.try_recv() {
            match e {
                Event::LibrarySynced(project, concept, result) => {
                    self.busy.remove(&format!("library:{project}:{concept}"));
                    match result {
                        Ok(bindings) => {
                            self.record_library_bindings(&project, &bindings);
                            self.notice=bindings.iter().find(|b|b.status!="synced").and_then(|b|b.message.clone()).unwrap_or_else(||"Selected concept image published to the BFL library. No generation submitted.".into());
                        }
                        Err(error) => self.notice = format!("BFL library sync: {error}"),
                    }
                }
                Event::Control(call) => self.handle_control_call(call),
                Event::ControlBoundary(operation, result) => {
                    self.control_boundary_finished(operation, result)
                }
                Event::ControlExported(token, result) => self.control_exported(token, result),
                Event::ControlPrepared(token, result) => {
                    self.control_prepared(token, *result);
                }
                Event::GenerationPrepared(token, result) => {
                    if self.preparing.as_deref() != Some(&token) {
                        continue;
                    }
                    self.preparing = None;
                    if let Ok(prepared) = result.as_ref() {
                        self.record_library_bindings(
                            &prepared.project,
                            &prepared.inputs.library_bindings,
                        );
                    }
                    match *result {
                        Ok(prepared) if prepared.inputs.library_bindings.iter().any(|binding|binding.status!="synced")=>{
                            self.notice=prepared.inputs.library_bindings.iter().find(|binding|binding.status!="synced").and_then(|binding|binding.message.clone()).unwrap_or_else(||"BFL library sync is not confirmed. Resolve it before generating.".into());
                        }
                        Ok(prepared) if prepared.project==self.p().id && prepared.backend==self.w.backend && prepared.shot==self.generation_shot && prepared.node==self.generation_node && prepared.inputs.authored_prompt==self.prompt => {
                            self.prepared=Some(prepared);self.confirm=true;
                            self.notice="Reference images checked. Review the frozen request before submitting.".into();
                        }
                        Ok(_)=>self.notice="The generation target or prompt changed while checking images. Review again.".into(),
                        Err(error)=>self.notice=error,
                    }
                }
                Event::MediaProbed(pid, key, result) => {
                    self.busy.remove(&format!("probe:{key}"));
                    match result {
                        Ok(info) => {
                            if let Some(asset) = self
                                .w
                                .projects
                                .iter_mut()
                                .find(|p| p.id == pid)
                                .and_then(|p| p.assets.iter_mut().find(|a| a.id == key))
                            {
                                asset.video_info = Some(info);
                                self.save();
                            }
                        }
                        Err(error) => self.notice = error,
                    }
                }
                Event::BoundaryPrepared {
                    project,
                    shot,
                    previous,
                    source,
                    asset_id,
                    result,
                } => {
                    self.busy.remove(&format!("boundary:{shot}"));
                    match result {
                        Ok(frame) => {
                            if let Some(p) = self.w.projects.iter_mut().find(|p| p.id == project) {
                                let still_current = p
                                    .shots
                                    .iter()
                                    .find(|s| s.id == previous.id)
                                    .is_some_and(|s| {
                                        s.video_asset.as_deref() == Some(&source.id)
                                            && continuity::outgoing_frame(
                                                s,
                                                &source.id,
                                                &frame.info,
                                            )
                                            .ok()
                                                == Some(frame.provenance.source_frame)
                                    });
                                if let Some(asset) = p.assets.iter_mut().find(|a| a.id == source.id)
                                {
                                    asset.video_info = Some(frame.info.clone());
                                }
                                p.assets.push(Asset {
                                    id: asset_id.clone(),
                                    name: format!(
                                        "{} / outgoing frame {}",
                                        previous.title, frame.provenance.source_frame
                                    ),
                                    path: frame.path.to_string_lossy().into(),
                                    kind: Kind::Image,
                                    session: source.session,
                                    backend: source.backend,
                                    origin: "storycraft:boundary-frame".into(),
                                    frame_provenance: Some(frame.provenance.clone()),
                                    ..Default::default()
                                });
                                if still_current {
                                    if let Some(target) = p.shots.iter_mut().find(|s| s.id == shot)
                                    {
                                        target.continuity = Some(continuity::BoundaryReference {
                                            previous_shot_id: previous.id,
                                            source_asset_id: source.id,
                                            image_asset_id: asset_id,
                                            source_frame: frame.provenance.source_frame,
                                            source_info: frame.info,
                                        });
                                        target.generation.model = "flux-3-video".into();
                                        target.generation.resolution = "hd".into();
                                        target.use_anchor = false;
                                    }
                                    self.notice="Outgoing frame captured. The next generation will pin it with FLUX 3. Review the continuation action before submitting.".into();
                                } else {
                                    self.notice="Frame saved in the library, but the previous take or cut changed. Capture again to bind the current boundary.".into();
                                }
                                self.save();
                            }
                        }
                        Err(error) => self.notice = error,
                    }
                }
                Event::Models(backend, r) => {
                    if backend != self.w.backend {
                        continue;
                    }
                    match r {
                        Ok(v) => {
                            self.models = v["data"]
                                .as_array()
                                .map(|a| {
                                    a.iter()
                                        .filter_map(|x| x["id"].as_str().map(str::to_string))
                                        .collect()
                                })
                                .unwrap_or_default();
                            self.notice =
                                format!("Connected: {} advertised models", self.models.len());
                        }
                        Err(e) => self.notice = e,
                    }
                }
                Event::Submitted(pid, original, r) => {
                    self.busy.remove(&original.id);
                    if let Some(p) = self.w.projects.iter_mut().find(|p| p.id == pid) {
                        if let Some(j) = p.jobs.iter_mut().find(|j| j.id == original.id) {
                            match r {
                                Ok(v) => {
                                    if let Some(remote) = v["id"].as_str() {
                                        if (j.backend == Backend::BflStudio
                                            && uuid::Uuid::parse_str(remote).is_ok())
                                            || (j.backend == Backend::Easel
                                                && api::Api::job_path(&j.kind, remote).is_ok())
                                        {
                                            j.id = remote.into();
                                            j.status =
                                                v["status"].as_str().unwrap_or("queued").into();
                                        } else {
                                            j.status = "submission_unknown".into();
                                        }
                                    } else {
                                        j.status = "submission_unknown".into();
                                    }
                                    j.detail = serde_json::to_string(&v).unwrap_or_default();
                                }
                                Err(e) => {
                                    j.status = "submission_unknown".into();
                                    j.detail = format!(
                                        "Not retried. Submission may have reached the provider: {e}"
                                    );
                                }
                            }
                        }
                    }
                    self.save();
                }
                Event::Polled(pid, key, r) => {
                    self.busy.remove(&key);
                    if let Some(p) = self.w.projects.iter_mut().find(|p| p.id == pid) {
                        if let Some(j) = p.jobs.iter_mut().find(|j| j.id == key) {
                            match r {
                                Ok(v) => {
                                    if j.backend == Backend::BflStudio {
                                        if let Some(remote) = v["id"]
                                            .as_str()
                                            .filter(|s| uuid::Uuid::parse_str(s).is_ok())
                                        {
                                            j.id = remote.into();
                                        }
                                    }
                                    j.status = v["status"].as_str().unwrap_or(&j.status).into();
                                    j.detail = serde_json::to_string_pretty(&v).unwrap_or_default();
                                }
                                Err(e) => {
                                    if e.starts_with("HTTP 410") {
                                        j.status = "expired".into();
                                    } else if e.starts_with("HTTP 404") {
                                        j.status = "not_found".into();
                                    }
                                    j.detail = e;
                                }
                            }
                        }
                    }
                    self.save();
                }
                Event::Downloaded(pid, job, r) => {
                    self.busy.remove(&format!("download:{}", job.id));
                    match r {
                        Ok(path) => {
                            let mut published = Vec::new();
                            if let Some(p) = self.w.projects.iter_mut().find(|p| p.id == pid) {
                                let remote = serde_json::from_str::<serde_json::Value>(&job.detail)
                                    .ok()
                                    .and_then(|v| {
                                        v["outputs"].as_array()?.iter().find(|a| {
                                            a["kind"].as_str()
                                                == Some(if job.kind == Kind::Image {
                                                    "image"
                                                } else {
                                                    "video"
                                                })
                                        })?["id"]
                                            .as_str()
                                            .map(str::to_string)
                                    });
                                let output = p.accept_output(&job, &path.to_string_lossy(), remote);
                                if job.backend == Backend::BflStudio && job.kind == Kind::Image {
                                    published = p
                                        .edges
                                        .iter()
                                        .filter(|(from, _)| Some(from) == job.node.as_ref())
                                        .filter_map(|(_, to)| {
                                            p.nodes
                                                .iter()
                                                .find(|node| {
                                                    &node.id == to
                                                        && node.concept_kind.is_some()
                                                        && node.selected_image_id()
                                                            == Some(output.as_str())
                                                })
                                                .map(|node| node.id.clone())
                                        })
                                        .collect();
                                }
                            }
                            self.notice = "Output saved in the local asset library".into();
                            for concept in published {
                                self.sync_concept_in_project(&pid, &concept);
                            }
                        }
                        Err(e) => {
                            if let Some(saved) = self
                                .w
                                .projects
                                .iter_mut()
                                .find(|p| p.id == pid)
                                .and_then(|p| p.jobs.iter_mut().find(|j| j.id == job.id))
                            {
                                saved.download_error = e.clone();
                            }
                            self.notice = format!("Download failed; use Retry download: {e}");
                        }
                    }
                    self.save();
                }
            }
        }
    }
    fn poll(&mut self) {
        if self.last_poll.elapsed() < Duration::from_secs(3) {
            return;
        }
        self.last_poll = Instant::now();
        let jobs: Vec<_> = self
            .w
            .projects
            .iter()
            .flat_map(|p| {
                p.jobs
                    .iter()
                    .filter(|j| !j.terminal() && j.status != "submitting")
                    .map(|j| (p.id.clone(), j.clone()))
            })
            .collect();
        for (pid, j) in jobs {
            if self.busy.contains(&j.id) {
                continue;
            }
            if let Some(api) = self.api(&j.base, j.backend) {
                self.busy.insert(j.id.clone());
                let tx = self.tx.clone();
                self.runtime.spawn(async move {
                    let result = api.poll(&j).await.map_err(|e| e.to_string());
                    let _ = tx.send(Event::Polled(pid, j.id, result));
                });
            }
        }
    }
    fn fetch(&mut self, j: Job) {
        self.fetch_for(self.p().id.clone(), j);
    }
    fn fetch_for(&mut self, pid: String, j: Job) {
        let marker = format!("download:{}", j.id);
        if self.busy.contains(&marker) {
            return;
        }
        if let Some(api) = self.api(&j.base, j.backend) {
            self.busy.insert(marker);
            if let Some(saved) = self
                .w
                .projects
                .iter_mut()
                .find(|p| p.id == pid)
                .and_then(|p| p.jobs.iter_mut().find(|saved| saved.id == j.id))
            {
                saved.download_error.clear();
            }
            let tx = self.tx.clone();
            self.notice = "Downloading generated output...".into();
            let dir = self.root.join("assets");
            self.runtime.spawn(async move {
                let r = api.download(&j, &dir).await.map_err(|e| e.to_string());
                let _ = tx.send(Event::Downloaded(pid, Box::new(j), r));
            });
        }
    }
    fn collect_outputs(&mut self) {
        let unknown: Vec<_> = self
            .w
            .projects
            .iter()
            .flat_map(|p| {
                p.jobs
                    .iter()
                    .filter(|j| j.backend == Backend::BflStudio && j.status == "submission_unknown")
                    .map(|j| (p.id.clone(), j.clone()))
            })
            .collect();
        for (pid, job) in unknown {
            if self.recovery_attempts.insert(job.id.clone()) && !self.busy.contains(&job.id) {
                if let Some(api) = self.api(&job.base, job.backend) {
                    self.busy.insert(job.id.clone());
                    let tx = self.tx.clone();
                    self.runtime.spawn(async move {
                        let result = api.poll(&job).await.map_err(|e| e.to_string());
                        let _ = tx.send(Event::Polled(pid, job.id, result));
                    });
                }
            }
        }
        let ready: Vec<_> = self
            .w
            .projects
            .iter()
            .flat_map(|p| {
                p.jobs
                    .iter()
                    .filter(|j| {
                        j.backend == Backend::BflStudio
                            && j.status == "completed"
                            && !j.downloaded
                            && j.download_error.is_empty()
                    })
                    .map(|j| (p.id.clone(), j.clone()))
            })
            .collect();
        for (pid, job) in ready {
            if self.auto_downloads.insert(job.id.clone()) {
                self.fetch_for(pid, job);
            }
        }
    }
    fn open_output(&mut self, path: &str) {
        if let Some(asset) = self
            .p()
            .assets
            .iter()
            .find(|a| a.path == path && a.kind == Kind::Video)
            .cloned()
        {
            if let Some(shot) = self
                .p()
                .shots
                .iter()
                .find(|s| s.video_asset.as_ref() == Some(&asset.id))
                .cloned()
            {
                self.selected_shot = Some(shot.id);
                self.selected_scene = None;
                self.collection = self
                    .p()
                    .scenes
                    .iter()
                    .find(|scene| scene.id == shot.scene)
                    .map(|scene| scene.collection.clone())
                    .unwrap_or_default();
                self.page = Page::Storyboard;
                self.ui.storyboard_view = interface::StoryboardView::Generations;
                self.ui.shot_media = interface::ShotMedia::Video;
                self.ui.output_filter = interface::OutputFilter::Videos;
                self.notice = "Video ready in the shot preview".into();
                return;
            }
        }
        match std::process::Command::new("xdg-open").arg(path).spawn() {
            Ok(_) => self.notice = "Opened generated output in your media viewer".into(),
            Err(e) => self.notice = format!("Could not open output: {e}"),
        }
    }
    fn video_preview(&mut self, ui: &mut egui::Ui, asset: &Asset, max_size: Vec2) {
        self.preview.show(ui, &asset.path, max_size);
    }
    fn preview(ui: &mut egui::Ui, a: &Asset, size: Vec2) {
        if let Some(path) = a.preview_path() {
            ui.add(
                egui::Image::from_uri(format!("file://{}", path.display())).fit_to_exact_size(size),
            );
        } else {
            let (r, _) = ui.allocate_exact_size(size, egui::Sense::hover());
            ui.painter()
                .rect_filled(r, 6., Color32::from_rgb(38, 43, 48));
            ui.painter().text(
                r.center(),
                egui::Align2::CENTER_CENTER,
                a.kind.label(),
                egui::FontId::proportional(18.),
                Color32::LIGHT_GRAY,
            );
        }
    }
    fn jobs(&mut self, ui: &mut egui::Ui) {
        self.job_list(ui, self.p().jobs.clone());
    }
    fn job_list(&mut self, ui: &mut egui::Ui, jobs: Vec<Job>) {
        for j in jobs.into_iter().rev() {
            ui.push_id(("job", &j.id), |ui| {
                ui.group(|ui| {
                    let downloading = self.busy.contains(&format!("download:{}", j.id));
                    let status = if downloading {
                        "Downloading output"
                    } else if !j.download_error.is_empty() {
                        "Download failed"
                    } else if j.downloaded {
                        "Ready"
                    } else {
                        &j.status
                    };
                    ui.horizontal_wrapped(|ui| {
                        if !j.terminal() || downloading {
                            ui.spinner();
                        }
                        ui.label(
                            RichText::new(format!("{} / {}", j.kind.label(), status)).strong(),
                        );
                        if j.status == "completed"
                            && !j.downloaded
                            && ui
                                .add_enabled(
                                    !downloading,
                                    egui::Button::new(if j.download_error.is_empty() {
                                        "Fetch output"
                                    } else {
                                        "Retry download"
                                    }),
                                )
                                .clicked()
                        {
                            self.fetch(j.clone());
                        }
                    });
                    if !j.download_error.is_empty() {
                        ui.add(egui::Label::new(&j.download_error).wrap());
                    }
                    if j.downloaded && self.page != Page::Storyboard {
                        if let Some(asset) = self
                            .p()
                            .assets
                            .iter()
                            .find(|a| {
                                a.path.contains(if j.submission_id.is_empty() {
                                    &j.id
                                } else {
                                    &j.submission_id
                                })
                            })
                            .cloned()
                        {
                            if ui
                                .button(if j.kind == Kind::Video {
                                    "Play video"
                                } else {
                                    "Open image"
                                })
                                .clicked()
                            {
                                self.open_output(&asset.path);
                            }
                        }
                    }
                    if j.backend == Backend::BflStudio
                        && j.status == "submission_unknown"
                        && ui.button("Recover submission (read-only)").clicked()
                    {
                        if let Some(api) = self.api(&j.base, j.backend) {
                            if self.busy.insert(j.id.clone()) {
                                let tx = self.tx.clone();
                                let pid = self.p().id.clone();
                                let job = j.clone();
                                self.runtime.spawn(async move {
                                    let result = api.poll(&job).await.map_err(|e| e.to_string());
                                    let _ = tx.send(Event::Polled(pid, job.id, result));
                                });
                            }
                        }
                    }
                    ui.collapsing("Request / receipt", |ui| {
                        ui.small(format!("{} / {} / {}", j.backend.label(), j.model, j.id));
                        ui.add(egui::Label::new(&j.prompt).wrap());
                        ui.add(egui::Label::new(&j.detail).wrap());
                    });
                });
            });
        }
    }
    fn sequencer(&mut self, ui: &mut egui::Ui, dt: f64) {
        ui.horizontal_wrapped(|ui| {
            ui.heading("Scene preview");
            if ui.button("Back to shots").clicked() {
                self.page = Page::Storyboard;
                self.play = false;
                self.preview.pause();
            }
        });
        ui.horizontal_wrapped(|ui| {
            self.collection_picker(ui);
            let scene_label = self
                .selected_scene
                .as_ref()
                .map(|key| self.p().scene_title(key))
                .unwrap_or("All scenes")
                .to_string();
            egui::ComboBox::from_id_salt("preview_scene")
                .width(ui.available_width().min(340.))
                .selected_text(scene_label)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.selected_scene, None, "All scenes");
                    for scene in self.visible_scenes() {
                        ui.selectable_value(&mut self.selected_scene, Some(scene.id), scene.title);
                    }
                });
        });
        let scope = format!(
            "{}/{}/{}",
            self.p().id,
            self.collection,
            self.selected_scene.as_deref().unwrap_or("")
        );
        if scope != self.sequence_scope {
            self.sequence_scope = scope;
            self.playhead = 0.;
            self.play = false;
            self.sequence_seek = true;
            self.preview.pause();
        }
        let cut = sequence::Timeline::new(&self.visible_shots(), &self.p().assets);
        if cut.clips.is_empty() {
            ui.label("No shots in this scene. Add a shot in Storyboard to preview it.");
            return;
        }
        self.playhead = self.playhead.clamp(0., cut.duration);
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(if self.play { "Pause" } else { "Play scene" })
                .clicked()
            {
                if self.playhead >= cut.duration {
                    self.playhead = 0.;
                    self.sequence_seek = true;
                }
                self.play = !self.play;
            }
            if ui.button("Rewind").clicked() {
                self.playhead = 0.;
                self.sequence_seek = true;
            }
            ui.label(format!("{:.1} / {:.1}s", self.playhead, cut.duration));
            let videos = cut.clips.iter().filter(|clip| clip.video.is_some()).count();
            ui.weak(format!("{} shots / {} with video", cut.clips.len(), videos));
        });
        if ui
            .scope(|ui| {
                ui.spacing_mut().slider_width = (ui.available_width() - 125.).max(100.);
                ui.add(
                    egui::Slider::new(&mut self.playhead, 0.0..=cut.duration)
                        .show_value(false)
                        .text("Scene position"),
                )
            })
            .inner
            .changed()
        {
            self.sequence_seek = true;
        }
        ui.separator();
        if let Some((clip, offset)) = cut.at(self.playhead) {
            let index = cut
                .clips
                .iter()
                .position(|item| item.shot_id == clip.shot_id)
                .unwrap_or(0);
            self.selected_shot = Some(clip.shot_id.clone());
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(&clip.title).strong())
                    .on_hover_text(&clip.description);
                ui.weak(format!("Shot {} / {}", index + 1, cut.clips.len()));
            });
            let max_size = Vec2::new(
                ui.available_width(),
                (ui.available_height() - 126.).max(100.),
            );
            if let Some(asset) = &clip.video {
                let seek = std::mem::take(&mut self.sequence_seek);
                let state = ui
                    .vertical_centered(|ui| {
                        self.preview.show_controlled(
                            ui,
                            &asset.path,
                            max_size,
                            preview::PlaybackControl {
                                segment: &clip.shot_id,
                                position: clip.source_start + offset,
                                playing: self.play,
                                seek,
                            },
                        )
                    })
                    .inner;
                if state.error.is_some() {
                    self.play = false;
                } else if !state.loading && !state.seeking && !seek {
                    self.playhead = cut.video_position(index, state.position, state.eof);
                    if self.playhead >= cut.duration {
                        self.play = false;
                        self.preview.pause();
                    }
                }
            } else {
                self.preview.pause();
                let width = max_size.x.min(max_size.y * 16. / 9.);
                ui.vertical_centered(|ui| {
                    if let Some(asset) = &clip.anchor {
                        Self::preview(ui, asset, Vec2::new(width, width * 9. / 16.));
                    } else {
                        let (rect, _) = ui.allocate_exact_size(
                            Vec2::new(width, width * 9. / 16.),
                            egui::Sense::hover(),
                        );
                        ui.painter().rect_filled(rect, 6., Color32::BLACK);
                        ui.painter().text(
                            rect.center(),
                            egui::Align2::CENTER_CENTER,
                            "No video or anchor generated",
                            egui::FontId::proportional(14.),
                            Color32::LIGHT_GRAY,
                        );
                    }
                });
                ui.weak(if clip.anchor.is_some(){"Video not generated. Showing the anchor for the planned shot duration."}else{"This shot stays in the scene at its planned duration. Generate a video in the shot inspector."});
                if self.play {
                    self.playhead = (self.playhead + dt.min(0.25)).min(clip.start + clip.duration);
                }
                if self.playhead >= cut.duration {
                    self.play = false;
                }
            }
        }
        ui.add_space(6.);
        egui::ScrollArea::horizontal()
            .id_salt("scene_cut")
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    for clip in &cut.clips {
                        let selected = self.playhead >= clip.start
                            && (self.playhead < clip.start + clip.duration
                                || self.playhead >= cut.duration
                                    && clip.start + clip.duration >= cut.duration);
                        let name: String = clip.title.chars().take(36).collect();
                        let button = egui::Button::new(format!(
                            "{}\n{:.1}s / {}",
                            name,
                            clip.duration,
                            if clip.video.is_some() {
                                "Video"
                            } else if clip.anchor.is_some() {
                                "Anchor"
                            } else {
                                "Not generated"
                            }
                        ))
                        .selected(selected);
                        if ui
                            .add_sized([(clip.duration as f32 * 8.).clamp(160., 260.), 54.], button)
                            .on_hover_text(&clip.title)
                            .clicked()
                        {
                            self.playhead = clip.start;
                            self.sequence_seek = true;
                        }
                    }
                });
            });
        if ui.button("Export edit decision list (JSON)...").clicked() {
            if let Some(path) = rfd::FileDialog::new()
                .set_file_name("storyboard.json")
                .save_file()
            {
                self.notice = match std::fs::write(
                    path,
                    serde_json::to_string_pretty(&self.visible_shots()).unwrap(),
                ) {
                    Ok(()) => "Exported shot order, timing and asset IDs".into(),
                    Err(e) => e.to_string(),
                };
            }
        }
    }
    fn settings(&mut self, ui: &mut egui::Ui) {
        ui.label("Project name");
        ui.add(egui::TextEdit::singleline(&mut self.pm().name).desired_width(f32::INFINITY));
        ui.label("Production notes");
        ui.add(
            egui::TextEdit::multiline(&mut self.pm().notes)
                .desired_rows(5)
                .desired_width(f32::INFINITY),
        );
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            if ui.button("Import project JSON").clicked() {
                self.import_project();
            }
            if ui.button("Export project JSON").clicked() {
                self.export_project();
            }
        });
        ui.separator();
        let previous = self.w.backend;
        ui.label("Generation backend");
        egui::ComboBox::from_id_salt("backend")
            .width(ui.available_width())
            .selected_text(self.w.backend.label())
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.w.backend, Backend::BflStudio, "BFL Studio");
                ui.selectable_value(&mut self.w.backend, Backend::Easel, "Easel");
            });
        if previous != self.w.backend {
            self.models.clear();
            self.model = self.w.backend.default_model(&self.kind).into();
            self.reference = None;
            self.anchor_asset_id = None;
        }
        if self.w.backend == Backend::BflStudio {
            ui.label("Uses your existing authenticated API Anything session on this machine.");
            ui.label(
                "Create anchor images and videos with FLUX 3.1; FLUX 3 Max also supports text-only video.",
            );
        } else {
            ui.label("Easel base URL");
            ui.text_edit_singleline(&mut self.w.easel);
            ui.label("Bearer token (memory only; optionally EASEL_API_KEY)");
            ui.add(
                egui::TextEdit::singleline(&mut self.token)
                    .password(true)
                    .desired_width(420.),
            );
        }
        if ui.button("Check connection / discover models").clicked() {
            self.discover_models();
        }
        ui.label("Audio default: Suno. Audio generation is not connected yet.");
        ui.label(format!("Local data: {}", self.root.display()));
        ui.small("Each job keeps its backend, submission ID and source shot. Unknown submissions can be recovered without resending.");
    }
}
impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.events();
        self.collect_outputs();
        self.poll();
        self.control_tick();
        let dt = self.last_frame.elapsed().as_secs_f64();
        self.last_frame = Instant::now();
        self.header(ctx);
        if !matches!(self.page, Page::Sequencer) {
            self.play = false;
        }
        if matches!(self.page, Page::Generate | Page::Storyboard)
            || (self.page == Page::Canvas
                && self.design.view != design_library::DesignView::Library)
        {
            self.inspector(ctx);
        }
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(Color32::from_rgb(16, 16, 16))
                    .inner_margin(egui::Margin::same(20)),
            )
            .show(ctx, |ui| {
                if self.ui.settings_open {
                    ui.disable();
                }
                if ctx.screen_rect().width() < 900.
                    && self.show_inspector == Some(true)
                    && matches!(self.page, Page::Canvas | Page::Generate | Page::Storyboard)
                {
                    return;
                }
                match self.page {
                    Page::Canvas => self.canvas(ui),
                    Page::Generate => self.library(ui, true),
                    Page::Library => self.library(ui, false),
                    Page::Storyboard => self.storyboard(ui),
                    Page::Sequencer => self.sequencer(ui, dt),
                    Page::Settings => {
                        egui::ScrollArea::vertical().show(ui, |ui| self.settings(ui));
                    }
                    Page::Prompts => self.prompt_library(ui),
                }
            });
        self.generation_review(ctx);
        self.settings_drawer(ctx);
        if self.last_save.elapsed() > Duration::from_secs(1) {
            let doc = serde_json::to_string(&self.w).unwrap_or_default();
            if doc != self.last_doc {
                self.save();
            }
            self.last_save = Instant::now();
        }
        self.preview.finish_frame();
        ctx.request_repaint_after(Duration::from_millis(if self.play { 30 } else { 250 }));
    }
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.save();
    }
}
fn main() -> anyhow::Result<()> {
    let preferred =
        directories::ProjectDirs::from("org", "local", "storycraft").expect("home directory");
    let legacy =
        directories::ProjectDirs::from("org", "local", "showcraft").expect("home directory");
    let root = data_dir::select_data_dir(
        std::env::var_os("STORYCRAFT_DATA_DIR"),
        std::env::var_os("SHOWCRAFT_DATA_DIR"),
        preferred.data_dir(),
        legacy.data_dir(),
    );
    let args: Vec<_> = std::env::args().skip(1).collect();
    if let Some(command) = args.first() {
        match command.as_str() {
            "--check-project" => {
                let path = args
                    .get(1)
                    .ok_or_else(|| anyhow::anyhow!("Expected project JSON path"))?;
                let p = project_io::decode(&std::fs::read_to_string(path)?)?;
                println!(
                    "{}: {} scenes, {} shots, {} prompts, {} assets, {} jobs",
                    p.name,
                    p.scenes.len(),
                    p.shots.len(),
                    p.prompts.len(),
                    p.assets.len(),
                    p.jobs.len()
                );
                return Ok(());
            }
            "--check-bfl" => {
                let runtime = tokio::runtime::Runtime::new()?;
                let value = runtime.block_on(bfl::Bfl { root }.models())?;
                println!("{}", serde_json::to_string(&value)?);
                return Ok(());
            }
            "--import-project" | "--prepare-saved-concepts" => {}
            _ => anyhow::bail!("Unknown argument: {command}"),
        }
    }
    std::fs::create_dir_all(root.join("assets"))?;
    use std::os::unix::fs::OpenOptionsExt;
    let document_owner = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(root.join("workspace-owner.lock"))?;
    document_owner.try_lock().map_err(|_|anyhow::anyhow!("This Storycraft workspace already has a document owner. Connect through its MCP socket."))?;
    let store = store::Store::open(&root.join("workspace.sqlite"))?;
    let mut w = store.load()?;
    if w.projects.is_empty() {
        w = Workspace::default();
    }
    w.active = w.active.min(w.projects.len() - 1);
    for p in &mut w.projects {
        p.normalize_scenes();
        p.normalize_shot_outputs();
        if p.sessions.is_empty() {
            p.sessions.push("Session 1".into());
        }
        for j in &mut p.jobs {
            if j.status == "submitting" {
                j.status = "submission_unknown".into();
                j.detail = "Application exited before receipt; not resubmitted".into();
            }
        }
    }
    if let Some(command) = args.first() {
        match command.as_str() {
            "--prepare-saved-concepts" => {
                let target = args
                    .get(1)
                    .map(String::as_str)
                    .unwrap_or(&w.projects[w.active].id);
                let index = w
                    .projects
                    .iter()
                    .position(|project| project.id == target)
                    .ok_or_else(|| anyhow::anyhow!("Unknown project ID"))?;
                let mapping = concept_import::default_mapping(&w.projects[index]);
                let report = w.projects[index]
                    .import_saved_concepts(&mapping)
                    .map_err(anyhow::Error::msg)?;
                store.save(&w)?;
                println!("{}", serde_json::to_string(&report)?);
                return Ok(());
            }
            "--import-project" => {
                let path = args
                    .get(1)
                    .ok_or_else(|| anyhow::anyhow!("Expected project JSON path"))?;
                let project = project_io::decode(&std::fs::read_to_string(path)?)?;
                let name = project.name.clone();
                project_io::import(&mut w, project)?;
                w.backend = Backend::BflStudio;
                store.save(&w)?;
                println!("Imported {name}; existing projects preserved");
                return Ok(());
            }
            _ => unreachable!(),
        }
    }
    let options = eframe::NativeOptions {
        // A hidden Wayland surface must not hold the event loop in a frame-callback wait.
        vsync: false,
        viewport: egui::ViewportBuilder::default()
            .with_app_id(if std::env::var_os("STORYCRAFT_QA_WINDOW").is_some() {
                "storycraft-qa"
            } else {
                "storycraft"
            })
            .with_inner_size([1440., 900.])
            .with_min_inner_size([1000., 650.]),
        ..Default::default()
    };
    eframe::run_native(
        if std::env::var_os("STORYCRAFT_QA_WINDOW").is_some() {
            "Storycraft QA"
        } else {
            "Storycraft"
        },
        options,
        Box::new(move |cc| Ok(Box::new(App::new(cc, root, store, w)))),
    )
    .map_err(|e| anyhow::anyhow!("{e}"))
}
