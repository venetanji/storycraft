mod platform;
use platform::PrivateOptions;
mod agent_responses;
mod agent_mcp;
mod api;
mod app_runtime;
mod bfl;
mod canvas;
mod canvas_media;
mod canvas_audio_editor;
mod character_sheet;
mod codex_chat;
mod concept_audio;
mod concept_import;
mod concepts;
mod elevenlabs;
mod continuity;
mod control;
mod control_boundary;
mod control_generation;
mod control_mcp;
mod data_dir;
mod design_library;
mod file_tasks;
mod filmcraft;
mod file_ui;
mod generation_review;
mod inputs;
mod interface;
mod library_sync;
mod mcp_media;
mod mentions;
mod model;
mod output;
mod preview;
mod project_io;
mod regenerate;
mod desktop_generation;
mod scene_locator;
mod sequence;
mod sequencer_ui;
mod shot_chat;
mod store;
mod board_library;
mod canvas_batch;
mod story_canvas;
mod storyworld;
mod studio_mcp;
mod studio_node;
mod thumbnails;
mod ui_channel;
#[cfg(target_os = "linux")]
mod wayland_pinch;
mod video_posters;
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
    ConceptAudioFinished(Result<Asset, String>),
    DesktopGenerationFinished(String, String, Result<(), String>),
    FileFinished(String, Result<Option<file_tasks::Output>, String>),
    McpImported {
        project: String,
        preparation: String,
        operation: String,
        result: Result<mcp_media::ImportedMedia, String>,
    },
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
    #[cfg(target_os = "linux")]
    wayland_pinch: Option<wayland_pinch::Pinch>,
    store: store::Store,
    w: Workspace,
    chat: shot_chat::Chat,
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
    camera: String,
    model: String,
    size: String,
    seconds: u32,
    studio_options: Option<StudioOptions>,
    reference: Option<PathBuf>,
    token: String,
    notice: String,
    models: Vec<String>,
    runtime: app_runtime::BackgroundRuntime,
    tx: ui_channel::Sender<Event>,
    rx: mpsc::Receiver<Event>,
    busy: HashSet<String>,
    auto_downloads: HashSet<String>,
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
    sequence_editor: sequencer_ui::Editor,
    last_frame: Instant,
    control_generations: control_generation::GenerationState,
    control_boundaries: control_boundary::BoundaryState,
    controller: Option<control::Controller>,
    file_task: Option<file_ui::Pending>,
    concept_audio: concept_audio::State,
}
impl App {
    fn new(
        cc: &eframe::CreationContext<'_>,
        root: PathBuf,
        store: store::Store,
        w: Workspace,
    ) -> Self {
        let app = Self::with_context(&cc.egui_ctx, root, store, w);
        #[cfg(target_os = "linux")]
        let app = Self {
            wayland_pinch: wayland_pinch::Pinch::new(cc),
            ..app
        };
        app
    }
    fn with_context(ctx: &egui::Context, root: PathBuf, store: store::Store, w: Workspace) -> Self {
        egui_extras::install_image_loaders(ctx);
        ctx.add_image_loader(std::sync::Arc::new(thumbnails::Thumbnails::default()));
        interface::install_style(ctx);
        let (tx, rx) = ui_channel::channel(ctx);
        let chat = shot_chat::Chat::load(&store);
        let selected_shot = w
            .projects
            .get(w.active)
            .and_then(|p| p.shots.iter().find(|shot| !shot.black_gap))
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
        let reduce_motion = store.reduced_motion().unwrap_or(false);
        let ui_scale_percent = store.ui_scale_percent().unwrap_or(100);
        ctx.set_zoom_factor(f32::from(ui_scale_percent) / 100.);
        let mut app = Self {
            #[cfg(target_os = "linux")]
            wayland_pinch: None,
            store,
            w,
            chat,
            root,
            page: Page::Storyboard,
            ui: interface::UiState {
                reduce_motion,
                ..Default::default()
            },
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
            camera: String::new(),
            model,
            size: "1024x1024".into(),
            seconds: 4,
            studio_options: None,
            reference: None,
            token: std::env::var("EASEL_API_KEY").unwrap_or_default(),
            notice: "Local workspace ready. No generation runs without confirmation.".into(),
            models: vec![],
            runtime: app_runtime::BackgroundRuntime::new().unwrap(),
            tx,
            rx,
            busy: HashSet::new(),
            auto_downloads: HashSet::new(),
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
            sequence_editor: Default::default(),
            last_frame: Instant::now(),
            control_generations,
            control_boundaries,
            controller: None,
            file_task: None,
            concept_audio: Default::default(),
        };
        match control::Controller::start(&app.root, app.tx.clone()) {
            Ok(controller) => { app.controller = Some(controller); app.resume_studio_workers(); },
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
        self.visible_cut()
            .into_iter()
            .filter(|shot| !shot.black_gap)
            .collect()
    }
    fn visible_cut(&self) -> Vec<Shot> {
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
        self.camera = if kind == Kind::Video {
            shot.as_ref()
                .and_then(|id| self.p().shots.iter().find(|s| &s.id == id))
                .map_or_else(String::new, |s| s.camera.clone())
        } else {
            String::new()
        };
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
        self.studio_options = generation.studio_options;
        self.generation_shot = shot;
        self.generation_node = node;
        self.page = Page::Generate;
        self.show_inspector = Some(true);
        self.notice =
            "Prompt prepared with no reference media attached. Generate submits only after review."
                .into();
    }
    fn stage_shot_generation(&mut self, index: usize, kind: Kind) {
        self.close_regen();
        self.ui.composer = Some(regenerate::ComposerSnapshot::capture(self));
        self.ui.story.panel = None;
        self.ui.drawer_opened = None;
        let shot = self.p().shots[index].clone();
        self.selected_shot = Some(shot.id.clone());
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
        self.show_inspector = Some(true);
        self.ui.regen = self
            .generation_shot
            .clone()
            .map(|s| (self.p().id.clone(), s));
        self.ui.regen_seed = Some(regenerate::ComposerSnapshot::capture(self));
        if let Some((project, shot)) = &self.ui.regen {
            let key = Self::parked_regen_key(project, shot, &kind, self.w.backend);
            if let Some(draft) = self.ui.parked_regen.remove(&key) {
                draft.restore(self);
            }
        }
        self.ui.shot_dock = Some(interface::ShotDockTab::Regenerate);
        self.ui.shot_media = if kind == Kind::Image { interface::ShotMedia::Image } else { interface::ShotMedia::Video };
        self.notice.clear();
    }
    fn import_project(&mut self) {
        let active = self.p().id.clone();
        self.begin_file_task(
            "Import project",
            file_ui::Target::Project { active },
            file_tasks::Request::ImportProject,
        );
    }
    fn export_project(&mut self) {
        match project_io::encode(self.p()) {
            Ok(contents) => self.begin_file_task(
                "Export project",
                file_ui::Target::Export,
                file_tasks::Request::Export {
                    filename: "project.storycraft.json".into(),
                    contents,
                },
            ),
            Err(error) => self.notice = format!("Cannot export project: {error}"),
        }
    }
    fn reset_selection(&mut self) {
        self.close_card_video();
        self.close_regen();
        self.ui.shot_search.clear();
        self.ui.shot_dock = None;
        self.ui.scene_audio = None;
        self.design = Default::default();
        self.selected = None;
        self.selected_edge = None;
        self.link_from = None;
        self.selected_scene = None;
        self.selected_shot = self
            .p()
            .shots
            .iter()
            .find(|s| !s.black_gap)
            .map(|s| s.id.clone());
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
        self.camera.clear();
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
    #[cfg(test)]
    fn add_shot(&mut self) {
        let scene=self.ensure_scene();
        self.add_shot_in_scene(&scene);
    }

    fn add_shot_in_scene(&mut self, scene: &str) {
        let Some(scene_index)=self.p().scenes.iter().position(|s|s.id==scene) else {return};
        self.checkpoint();
        let project=self.p();
        let insert=project.shots.iter().rposition(|s|s.scene==scene).map(|i|i+1)
            .or_else(||project.shots.iter().position(|s|project.scenes[scene_index+1..].iter().any(|later|later.id==s.scene)))
            .unwrap_or(project.shots.len());
        let shot=Shot {id:id(),scene:scene.to_owned(),title:format!("Shot {:02}",project.shots.len()+1),duration:4.,..Default::default()};
        self.selected_shot=Some(shot.id.clone());
        self.pm().shots.insert(insert,shot);
        self.save();
    }
    fn delete_scene_shot(&mut self, scene: &str, shot_id: &str) -> bool {
        let Some(index) = self.p().shots.iter().position(|s| s.scene == scene && s.id == shot_id) else {
            return false;
        };
        let before = self.p().clone();
        let project = self.pm();
        project.shots.remove(index);
        for shot in &mut project.shots {
            if shot.continuity.as_ref().is_some_and(|c| c.previous_shot_id == shot_id) {
                shot.continuity = None;
            }
        }
        if let Some(node) = project.nodes.iter().find(|n| n.shot_id.as_deref() == Some(shot_id)) {
            let node_id = node.id.clone();
            project.remove_node(&node_id);
        }
        for card in project.board_library.boards.iter_mut().flat_map(|b| &mut b.cards) {
            if card.local_shot.as_deref() == Some(shot_id) {
                card.local_shot = None;
            }
        }
        if !self.save() {
            *self.pm() = before;
            return false;
        }
        // A canvas undo snapshot can otherwise restore a node bound to the deleted shot.
        self.undo.clear();
        self.redo.clear();
        if self.ui.regen.as_ref().is_some_and(|(_, id)| id == shot_id) {
            self.close_regen();
        }
        if self.generation_shot.as_deref() == Some(shot_id) {
            self.generation_shot = None;
            self.preparing = None;
            self.prepared = None;
            self.confirm = false;
        }
        if self.selected_shot.as_deref() == Some(shot_id) {
            let shots = &self.p().shots;
            self.selected_shot = shots[index..].iter().chain(shots[..index].iter().rev())
                .find(|s| s.scene == scene && !s.black_gap).map(|s| s.id.clone());
            self.ui.preview_output = None;
            if self.selected_shot.is_none() && self.ui.storyboard_view == interface::StoryboardView::Generations {
                self.selected_scene = Some(scene.to_owned());
                self.ui.storyboard_view = interface::StoryboardView::Board;
            }
        }
        true
    }

    fn import_script(&mut self) {
        let scene = self.selected_scene.clone().or_else(|| {
            self.p()
                .scenes
                .iter()
                .find(|s| self.collection.is_empty() || s.collection == self.collection)
                .map(|s| s.id.clone())
        });
        self.begin_file_task(
            "Import script",
            file_ui::Target::Script {
                project: self.p().id.clone(),
                scene,
                collection: self.collection.clone(),
            },
            file_tasks::Request::ImportScript,
        );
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
        self.import_media(None);
    }
    fn import_image_for_node(&mut self, node: &str) {
        self.import_media(Some(node.into()));
    }
    fn import_media(&mut self, image_node: Option<String>) {
        let session = self
            .p()
            .sessions
            .get(self.session)
            .or_else(|| self.p().sessions.first())
            .cloned()
            .unwrap_or_else(|| "Imported media".into());
        self.begin_file_task(
            if image_node.is_some() { "Import image" } else { "Import media" },
            file_ui::Target::Media {
                project: self.p().id.clone(),
                image_node: image_node.clone(),
            },
            file_tasks::Request::ImportMedia {
                root: self.root.clone(),
                session,
                image_only: image_node.is_some(),
            },
        );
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
        let inputs = match inputs::compile_with_options(
            self.p(),
            self.generation_shot.as_deref(),
            self.generation_node.as_deref(),
            &self.kind,
            &self.model,
            &self.prompt,
            inputs::CompileOptions {
                variants: &self.generation_variants,
                camera: (self.kind == Kind::Video).then_some(self.camera.as_str()),
            },
        ) {
            Ok(value) => value,
            Err(error) => {
                self.notice = error;
                self.confirm = false;
                return;
            }
        };
        if self.w.backend == Backend::Easel
            && (inputs.references.len() > 1
                || inputs.first_frame.is_some()
                || inputs.references.iter().any(|r| r.kind != Kind::Image))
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
        let prepared = PreparedGeneration {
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
                studio_options: self.studio_options.clone(),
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
        self.notice = "Checking the selected reference files...".into();
        let tx = self.tx.clone();
        let root = self.root.clone();
        self.runtime.spawn(async move {
            let result = control_generation::freeze(prepared, root).await;
            let _ = tx.send(Event::GenerationPrepared(token, Box::new(result)));
        });
    }
    fn submit(&mut self) {
        let Some(prepared) = self.prepared.take() else {
            self.notice = "Review the generation inputs again before submitting.".into();
            return;
        };
        if let Err(error) = self.submit_gui_prepared(prepared) {
            self.notice = error;
        }
    }
    fn submit_prepared(&mut self, prepared: PreparedGeneration) -> Result<String, String> {
        self.queue_prepared(prepared, false)
    }
    fn submit_gui_prepared(&mut self, prepared: PreparedGeneration) -> Result<String, String> {
        let project = prepared.project.clone();
        let studio = prepared.backend == Backend::BflStudio;
        if studio && self.controller.is_none() {
            return Err("Open the native document owner with its Studio MCP bridge before confirming generation.".into());
        }
        let token = self.queue_prepared(prepared, studio)?;
        if studio {
            self.start_studio_worker(&project, &token, true);
        }
        Ok(token)
    }
    fn queue_prepared(&mut self, prepared: PreparedGeneration, desktop: bool) -> Result<String, String> {
        if cfg!(windows) && prepared.backend == Backend::BflStudio {
            return Err(platform::WINDOWS_STUDIO.into());
        }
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
        let api = if self.w.backend == Backend::BflStudio {
            None
        } else {
            Some(
                self.api(&base, self.w.backend)
                    .ok_or("Invalid generation connection")?,
            )
        };
        if prepared.request.kind == Kind::Audio {
            return Err("Suno generation is not connected yet.".into());
        }
        let project = prepared.project.clone();
        let submission_id = prepared.request.submission_id.clone();
        let selected_at_submit = control_mcp::selection(document, prepared.shot.as_deref(), prepared.node.as_deref(), &prepared.request.kind);
        let job = Job {
            id: submission_id.clone(),
            kind: prepared.request.kind.clone(),
            status: if self.w.backend == Backend::BflStudio {
                "awaiting_agent"
            } else {
                "submitting"
            }
            .into(),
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
            mcp: (self.w.backend == Backend::BflStudio).then(|| {
                Box::new(control_mcp::McpJob {
                    desktop,
                    selected_at_submit: Some(selected_at_submit),
                    request: prepared.request.clone(),
                    ..Default::default()
                })
            }),
        };
        let r = prepared.request;
        self.w.projects[project_index].jobs.push(job.clone());
        if !self.save() {
            self.w.projects[project_index]
                .jobs
                .retain(|j| j.id != job.id);
            return Err(self.notice.clone());
        }
        let Some(api) = api else {
            self.notice="Queued for the connected Studio MCP agent. References and operation ID are frozen; no browser or provider request was started.".into();
            return Ok(submission_id);
        };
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
                Event::DesktopGenerationFinished(project, prep, result) => self.finish_studio_worker(&project, &prep, result),
                Event::ConceptAudioFinished(result) => self.finish_concept_audio(result),
                Event::FileFinished(token, result) => self.finish_file_task(&token, result),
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
                        Ok(prepared) if prepared.project==self.p().id && prepared.backend==self.w.backend && prepared.shot==self.generation_shot && prepared.node==self.generation_node && prepared.inputs.authored_prompt==self.prompt && (self.kind!=Kind::Video || prepared.inputs.camera==self.camera) => {
                            if self.ui.regen.is_some() && self.ui.submit_draft.as_deref()==Some(&token) {
                                self.ui.submit_draft=None;
                                if self.regen_matches() {
                                    match self.submit_gui_prepared(prepared) {
                                        Ok(_) => {
                                            self.close_regen();
                                            if self.ui.storyboard_view == interface::StoryboardView::ProductionCanvas {
                                                self.show_inspector = Some(true);
                                            }
                                        }
                                        Err(error) => self.notice = error,
                                    }
                                } else {self.close_regen();}
                                continue;
                            }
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
                                        if !["flux-3-omni", "flux-3-video", "flux-3-max"]
                                            .contains(&target.generation.model.as_str())
                                        {
                                            target.generation.model = "flux-3-omni".into();
                                        }
                                        target.use_anchor = false;
                                    }
                                    self.notice="Outgoing frame captured as the next shot's explicit MCP start frame. Review the continuation before queueing generation.".into();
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
                            self.notice = if backend == Backend::BflStudio {
                                format!("{} Studio MCP models in the saved catalogue. The agent checks the live connection before generation.",self.models.len())
                            } else {
                                format!("Connected: {} advertised models", self.models.len())
                            };
                        }
                        Err(e) => self.notice = e,
                    }
                }
                Event::McpImported {
                    project,
                    preparation,
                    operation,
                    result,
                } => {
                    self.control_mcp_imported(&project, &preparation, &operation, result);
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
                                p.accept_output(&job, &path.to_string_lossy(), remote);
                            }
                            self.notice = "Output saved in the local asset library".into();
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
                    .filter(|j| {
                        j.backend != Backend::BflStudio && !j.terminal() && j.status != "submitting"
                    })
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
        if j.backend == Backend::BflStudio {
            if j.mcp.as_ref().is_some_and(|m| m.receipt.is_some()) {
                self.start_studio_worker(&pid, &j.submission_id, false);
                return;
            }
            self.notice="The Studio MCP agent downloads the result and imports it with its original receipt.".into();
            return;
        }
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
    fn open_output(&mut self, path: &str) -> bool {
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
                self.notice = "Video ready in the shot preview".into();
                return true;
            }
        }
        match std::process::Command::new(if cfg!(windows) {
            "explorer"
        } else if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        })
        .arg(path)
        .spawn()
        {
            Ok(_) => {
                self.notice = "Opened generated output in your media viewer".into();
                true
            }
            Err(e) => {
                self.notice = format!("Could not open output: {e}");
                false
            }
        }
    }
    fn video_preview(&mut self, ui: &mut egui::Ui, asset: &Asset, max_size: Vec2) {
        self.preview.show(ui, &asset.path, max_size);
    }
    fn preview_rect(ui: &mut egui::Ui, a: &Asset, size: Vec2) -> Rect {
        if let Some(path) =
            video_posters::for_asset(ui, a, Rect::from_min_size(ui.next_widget_position(), size))
        {
            ui.add(
                egui::Image::from_uri(format!("file://{}", path.display())).fit_to_exact_size(size),
            )
            .rect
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
            r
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
                    let studio_working = self.busy.contains(&format!("studio:{}", j.submission_id));
                    let (state, activity) = interface::library_job_state(&j, downloading, studio_working);
                    let status = if downloading {
                        "Downloading output"
                    } else if studio_working || state == interface::LibraryJobState::Attention {
                        activity
                    } else if !j.download_error.is_empty() {
                        "Download failed"
                    } else if j.downloaded {
                        "Ready"
                    } else {
                        j.status_label()
                    };
                    ui.horizontal_wrapped(|ui| {
                        if !self.ui.reduce_motion
                            && state == interface::LibraryJobState::Running
                        {
                            ui.spinner();
                        }
                        ui.label(
                            RichText::new(format!("{} / {}", j.kind.label(), status)).strong(),
                        );
                        if j.status == "completed"
                            && j.mcp.is_none()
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
                    let project_id = self.p().id.clone();
                    self.studio_job_action(ui, &project_id, &j);
                    if j.status=="awaiting_agent" && !j.mcp.as_ref().is_some_and(|m|m.desktop) {
                        ui.small("Ask the connected agent to process Storycraft's pending MCP requests. No unattended worker is running.");
                        if j.mcp.as_ref().is_some_and(|mcp|mcp.call.is_none())&&ui.button("Cancel queued request").clicked() {
                            match self.control_mcp("generation.mcp_cancel",serde_json::json!({"operation_id":format!("cancel-{}",j.submission_id),"project_id":self.p().id,"preparation_id":j.submission_id,"confirm":true})) {
                                Ok(_)=>self.notice="Queued request cancelled. No provider call was made.".into(),
                                Err(error)=>self.notice=error,
                            }
                        }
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
                        self.notice=format!("Ask the Studio MCP agent to recover operation {}. The saved request is retained; do not purchase it again.",j.submission_id);
                    }
                    ui.collapsing("Request / receipt", |ui| {
                        ui.small(format!("{} / {} / {}", j.backend.label(), j.model, j.id));
                        ui.add(egui::Label::new(&j.prompt).wrap());
                        ui.add(egui::Label::new(&j.detail).wrap());
                        if let Some(mcp)=&j.mcp {
                            if let Some(receipt)=&mcp.receipt {ui.small(format!("Studio operation {} / request {}",j.submission_id,receipt.request_id.as_deref().unwrap_or("acceptance unknown")));}
                            ui.small(format!("{} verified Library bindings / {} local output imports",mcp.bindings.len(),mcp.imports.len()));
                        }
                    });
                });
            });
        }
    }
    fn settings(&mut self, ui: &mut egui::Ui) {
        use interface::{form_input, input_label, settings_section};
        settings_section(ui, "Project", "Name and project exchange", |ui| {
            let label = input_label(ui, "Project name");
            ui.add(form_input(&mut self.pm().name))
                .labelled_by(label.id);
            ui.add_space(5.);
            let label = input_label(ui, "Production notes");
            ui.add(
                interface::text_area(&mut self.pm().notes)
                    .desired_rows(2)
                    .desired_width(f32::INFINITY),
            )
            .labelled_by(label.id);
            ui.add_space(4.);
            ui.add_enabled_ui(self.file_task.is_none(), |ui| {
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Import project JSON").clicked() {
                        self.import_project();
                    }
                    if ui.button("Export project JSON").clicked() {
                        self.export_project();
                    }
                });
            });
        });
        settings_section(ui, "Generation", "Where generation runs", |ui| {
            self.generation_settings(ui);
            self.elevenlabs_settings(ui);
        });
        settings_section(ui, "Local data", "Workspace storage and display", |ui| {
            let current = (ui.ctx().zoom_factor() * 100.).round() as u16;
            let scale_label = |percent| {
                if percent == 100 { "System (100%)".to_owned() } else { format!("{percent}%") }
            };
            interface::input_label(ui, "UI scale");
            let mut chosen = None;
            egui::ComboBox::from_id_salt("workspace_ui_scale")
                .selected_text(scale_label(current))
                .show_ui(ui, |ui| {
                    for percent in [80, 85, 90, 100, 110, 125] {
                        if ui.selectable_label(current == percent, scale_label(percent)).clicked() {
                            chosen = Some(percent);
                        }
                    }
                });
            if let Some(scale) = chosen {
                match self.store.set_ui_scale_percent(scale) {
                    Ok(()) => ui.ctx().set_zoom_factor(f32::from(scale) / 100.),
                    Err(_) => self.notice = "Could not save the UI scale.".into(),
                }
            }
            ui.weak("Adjusts Storycraft relative to your system display scale.");
            if ui
                .checkbox(&mut self.ui.reduce_motion, "Reduce motion")
                .changed()
            {
                if self
                    .store
                    .set_reduced_motion(self.ui.reduce_motion)
                    .is_err()
                {
                    self.notice = "Could not save the motion preference.".into();
                }
            }
            ui.horizontal_wrapped(|ui| {
                ui.label("Local workspace");
                if ui.button("Copy folder path").clicked() {
                    ui.ctx().copy_text(self.root.display().to_string());
                    self.notice = "Workspace folder path copied.".into();
                }
            });
            ui.add(
                egui::Label::new(
                    RichText::new(self.root.display().to_string())
                        .small()
                        .weak(),
                )
                .wrap(),
            );
        });
        ui.add_space(18.);
    }

    fn generation_settings(&mut self, ui: &mut egui::Ui) {
        let previous = self.w.backend;
        interface::input_label(ui, "Generation backend");
        ui.scope(|ui| {
            ui.spacing_mut().interact_size.y = 42.;
            egui::ComboBox::from_id_salt("backend")
                .width(ui.available_width())
                .selected_text(self.w.backend.label())
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.w.backend, Backend::BflStudio, "BFL Studio MCP");
                    ui.selectable_value(&mut self.w.backend, Backend::Easel, "Easel");
                });
        });
        if cfg!(windows) {
            ui.small(platform::WINDOWS_STUDIO);
        }
        if previous != self.w.backend {
            self.models.clear();
            self.model = self.w.backend.default_model(&self.kind).into();
            self.reference = None;
            self.anchor_asset_id = None;
        }
        if self.w.backend == Backend::BflStudio {
            if ui.button("Studio sign-in for Agent").clicked() {
                self.open_agent_settings();
            }
            ui.label(
                "Generation uses the external Studio agent for reviewed requests. The in-app Studio connection reads the model catalog only.",
            );
            ui.label(
                "Create anchor images and videos with FLUX 3.1; FLUX 3 Max also supports text-only video.",
            );
            ui.label("Generate queues a frozen request. A connected agent must process it; Storycraft does not start an unattended agent worker.");
        } else {
            ui.add_space(5.);
            let label = interface::input_label(ui, "Easel server URL");
            ui.add(interface::form_input(&mut self.w.easel))
                .labelled_by(label.id);
            ui.add_space(5.);
            let label = interface::input_label(ui, "Bearer token · this session only");
            ui.add(interface::form_input(&mut self.token).password(true))
                .labelled_by(label.id);
            ui.small("You can also set EASEL_API_KEY before launching Storycraft.");
        }
        if ui
            .button(if self.w.backend == Backend::BflStudio {
                "Show MCP model catalogue"
            } else {
                "Check connection / discover models"
            })
            .clicked()
        {
            self.discover_models();
        }
        ui.label("Audio default: Suno. Audio generation is not connected yet.");
        ui.collapsing("About generation jobs", |ui| {
            ui.small("Each job keeps its backend, submission ID and source shot. Unknown submissions can be recovered without resending.");
        });
    }
}
impl eframe::App for App {
    #[cfg(target_os = "linux")]
    fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        if let Some(pinch) = &mut self.wayland_pinch {
            let delta = pinch.poll();
            if matches!(self.page, Page::Canvas | Page::Storyboard)
                && input.focused
                && input.viewport_id == egui::ViewportId::ROOT
            {
                if delta.is_finite()
                    && delta > 0.
                    && delta != 1.
                    && !input
                        .events
                        .iter()
                        .any(|event| matches!(event, egui::Event::Zoom(_)))
                {
                    input.events.push(egui::Event::Zoom(delta));
                }
                if ctx.pointer_hover_pos().is_some() {
                    ctx.request_repaint_after(Duration::from_millis(16));
                }
            }
        }
    }

    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.poll_studio_nodes(ctx);
        if let Some(asset) = self.ui.canvas_media.poll(ctx) {
            self.ui.boards.invalidate_media(&asset);
            self.notice = self.ui.canvas_media.error(&asset).unwrap_or("Studio media is available on this device.").into();
            if let Some((project, preparation)) = self.ui.canvas_media.take_shot_recovery(&asset) {
                self.start_studio_worker(&project, &preparation, false);
            }
        }
        let animation_time = if self.ui.reduce_motion { 0. } else { 0.15 };
        if ctx.style().animation_time != animation_time {
            ctx.style_mut(|style| style.animation_time = animation_time);
        }
        if self.w.backend == Backend::BflStudio {
            self.chat.restore_studio_session();
        }
        self.chat.update(&self.store);
        if self.ui.regen.is_some() && !self.regen_matches() {
            self.park_regen();
        }
        if self
            .ui
            .story
            .panel
            .as_ref()
            .is_some_and(|panel| !panel.matches(self))
        {
            self.ui.story.panel = None;
            self.show_inspector = Some(false);
        }
        self.events();
        self.poll();
        self.control_tick();
        let dt = self.last_frame.elapsed().as_secs_f64();
        self.last_frame = Instant::now();
        self.header(ctx);
        self.close_hidden_card_video(ctx.screen_rect().width());
        if !matches!(self.page, Page::Sequencer) {
            self.play = false;
        }
        if self.ui.regen.is_some() && !self.regen_matches() {
            self.park_regen();
        }
        if !self.ui.settings_open && self.has_inspector() {
            self.inspector(ctx);
        }
        if !self.ui.settings_open {
            let margin = if self.is_graph_workspace() { 0 } else { 20 };
            egui::CentralPanel::default()
                .frame(
                    egui::Frame::new()
                        .fill(interface::BACKGROUND)
                        .inner_margin(egui::Margin::same(margin)),
                )
                .show(ctx, |ui| {
                    if self.ui.settings_open {
                        ui.disable();
                    }
                    if self.page != Page::Storyboard
                        && ctx.screen_rect().width() < 900.
                        && !self.split_inspector(ctx.screen_rect().width())
                        && self.show_inspector == Some(true)
                        && self.has_inspector()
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
        }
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
        self.sequence_editor.mixer.finish_frame();
        self.concept_audio.preview.finish_frame();
        self.ui.canvas_media.player.finish_frame();
        ctx.request_repaint_after(Duration::from_millis(if self.play { 30 } else { 250 }));
    }
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        #[cfg(target_os = "linux")]
        drop(self.wayland_pinch.take());
        self.chat.flush(&self.store);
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
    let document_owner = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .private_file()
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
        p.normalize_black_gaps();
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
            .with_min_inner_size([640., 480.]),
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
