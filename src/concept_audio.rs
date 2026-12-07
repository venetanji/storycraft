use super::*;
use serde_json::{json, Value};
use std::path::Path;

#[derive(Default)]
pub(super) struct State {
    key: String,
    target: Option<(String, String)>,
    draft: elevenlabs::Draft,
    source_card: Option<(String, String)>,
    pending: Option<(String, String)>,
    pending_generation: bool,
    operation: Option<String>,
    result: Option<(String, String, String)>,
    audition: Option<String>,
    pub preview: preview::VideoPreview,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct Operation {
    project: String,
    concept: String,
    fingerprint: String,
    status: String,
    asset_id: Option<String>,
    error: Option<String>,
}

impl State {
    pub(super) fn generating_concept(&self, project: &str) -> Option<&str> {
        self.pending.as_ref()
            .filter(|(id, _)| self.pending_generation && id == project)
            .map(|(_, concept)| concept.as_str())
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Variant {
    pub asset_id: String,
    pub alias: String,
}

pub(super) fn alias(asset_id: &str) -> Option<String> {
    let id = uuid::Uuid::parse_str(asset_id).ok()?.simple().to_string();
    Some(format!("aud-{}", &id[..28]))
}

pub(super) fn is_alias(value: &str) -> bool {
    value.len() == 32
        && value.strip_prefix("aud-").is_some_and(|id| {
            id.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        })
}

impl Project {
    pub fn concept_audio_assets(&self, node: &Node) -> Result<Vec<&Asset>, String> {
        if node.concept_kind.is_none() {
            return Err("Audio variants must belong to a concept.".into());
        }
        let mut seen = HashSet::new();
        node.audio_assets
            .iter()
            .map(|variant| {
                self.assets
                    .iter()
                    .find(|asset| {
                        asset.id == variant.asset_id
                            && asset.kind == Kind::Audio
                            && is_alias(&variant.alias)
                            && seen.insert(&variant.alias)
                    })
                    .ok_or_else(|| {
                        format!("{} has an invalid or missing audio variant.", node.title)
                    })
            })
            .collect()
    }

    pub fn concept_audio_reference(&self, name: &str) -> Result<(&Node, &Asset), String> {
        if self
            .nodes
            .iter()
            .any(|n| n.concept_kind.is_some() && mentions::concept_handle(n) == name)
        {
            return Err(format!(
                "The audio alias @{name} conflicts with a concept handle."
            ));
        }
        let mut matches = self
            .nodes
            .iter()
            .filter(|n| n.concept_kind.is_some())
            .flat_map(|node| {
                node.audio_assets
                    .iter()
                    .filter(move |variant| variant.alias == name)
                    .map(move |variant| (node, &variant.asset_id))
            });
        let (node, id) = matches.next().ok_or_else(|| {
            format!(
                "Audio take @{name} is no longer available. Choose a saved take from autocomplete."
            )
        })?;
        if matches.next().is_some() {
            return Err(format!("The audio alias @{name} is ambiguous."));
        }
        let asset = self
            .assets
            .iter()
            .find(|a| a.id == *id && a.kind == Kind::Audio)
            .ok_or_else(|| format!("Audio take @{name} is missing or has the wrong media type."))?;
        Ok((node, asset))
    }
}


impl App {
    pub(super) fn audio_mcp_command(&mut self, method: &str, params: Value) -> Result<Value, String> {
        if method == "audio.connection" {
            let key = self.concept_audio.key.trim();
            return Ok(json!({"provider":"ElevenLabs","configured":!key.is_empty() && key.len() <= 256 && key.bytes().all(|b| b.is_ascii_graphic()),"modes":["effect","voice"],"busy":self.concept_audio.pending.is_some()}));
        }
        let project = params["project_id"].as_str().ok_or("A project ID is required.")?;
        let id = params["operation_id"].as_str().filter(|id| !id.is_empty() && id.len() <= 256)
            .ok_or("A stable operation ID is required.")?;
        let saved = self.store.audio_operation(id).map_err(|_| "Could not read the saved audio operation.")?;
        if let Some(operation) = saved {
            if operation.project != project { return Err("Audio operation not found in this project.".into()); }
            if method == "audio.generate" && control::fingerprint(&params)? != operation.fingerprint {
                return Err("This audio operation ID was already used with a different request.".into());
            }
            return Ok(self.audio_operation_status(id, operation));
        }
        if method == "audio.status" { return Err("Audio operation not found in this project.".into()); }
        if params["confirm"] != true { return Err("Use confirm:true for an explicitly requested audio take.".into()); }
        if self.concept_audio.pending.is_some() { return Err("An audio take is already in progress.".into()); }
        if std::env::var_os("STORYCRAFT_OFFLINE_QA").is_some() { return Err("ElevenLabs generation is disabled in offline QA.".into()); }
        let key = self.concept_audio.key.trim();
        if key.is_empty() || key.len() > 256 || !key.bytes().all(|b| b.is_ascii_graphic()) {
            return Err("Enter your ElevenLabs API key in Storycraft Settings.".into());
        }
        let project = self.w.projects.iter().find(|p| p.id == project).ok_or("Project not found.")?;
        let concept = project.nodes.iter().find(|n| n.concept_kind.is_some() && params["concept_id"].as_str() == Some(&n.id))
            .ok_or("Choose a destination concept in this project.")?;
        let mode = match params["mode"].as_str() {
            Some("effect") => elevenlabs::Mode::Effect,
            Some("voice") => elevenlabs::Mode::Voice,
            _ => return Err("Choose effect or voice.".into()),
        };
        let draft = elevenlabs::Draft {
            mode,
            name: params["name"].as_str().unwrap_or_default().into(),
            voice: params["voice_id"].as_str().unwrap_or_default().into(),
            text: params["text"].as_str().unwrap_or_default().into(),
            duration: if params["duration_seconds"].is_null() { String::new() } else { params["duration_seconds"].to_string() },
        };
        let request = draft.prepare(concept.audio_assets.len() + 1)?;
        let session = project.sessions.first().cloned().unwrap_or_else(|| "Concept audio".into());
        let operation = Operation {
            project: project.id.clone(), concept: concept.id.clone(), fingerprint: control::fingerprint(&params)?,
            status: "submission_unknown".into(), asset_id: None, error: None,
        };
        // Persist the operation before sending any request that could be charged.
        self.store.save_audio_operation(id, &operation).map_err(|_| "Could not save the audio operation.")?;
        self.start_concept_audio((operation.project.clone(), operation.concept.clone()), session, request, Some(id.into()));
        Ok(self.audio_operation_status(id, operation))
    }

    fn audio_operation_status(&self, id: &str, mut operation: Operation) -> Value {
        if let Some(asset) = self.w.projects.iter().find(|p| p.id == operation.project).and_then(|p| {
            p.assets.iter().find(|a| a.kind == Kind::Audio && a.origin == "elevenlabs" && a.generation_operation_id.as_deref() == Some(id))
        }) {
            operation.status = "completed".into();
            operation.asset_id = Some(asset.id.clone());
            operation.error = None;
        } else if self.concept_audio.operation.as_deref() == Some(id) {
            operation.status = "running".into();
        }
        json!({"operation_id":id,"project_id":operation.project,"concept_id":operation.concept,
            "status":operation.status,"asset_id":operation.asset_id,"alias":operation.asset_id.as_deref().and_then(alias),"error":operation.error})
    }

    fn start_concept_audio(&mut self, target: (String, String), session: String, request: elevenlabs::Request, operation: Option<String>) {
        let state = &mut self.concept_audio;
        state.pending = Some(target);
        state.pending_generation = true;
        state.result = None;
        state.operation = operation;
        let key = state.key.trim().to_owned();
        let root = self.root.clone();
        let tx = self.tx.clone();
        self.runtime.spawn(async move {
            let result = request.generate(key, root, session).await;
            let _ = tx.send(Event::ConceptAudioFinished(result));
        });
    }

    pub(super) fn elevenlabs_settings(&mut self, ui: &mut egui::Ui) {
        if std::mem::take(&mut self.ui.focus_audio_settings) {
            ui.scroll_to_cursor(Some(egui::Align::Center));
        }
        ui.add_space(12.);
        let label = interface::input_label(ui, "ElevenLabs API key");
        let field = interface::form_input(&mut self.concept_audio.key)
            .password(true).char_limit(256).show(ui);
        let response = field.response.labelled_by(label.id);
        let mut edit_state = field.state;
        edit_state.clear_undoer();
        edit_state.store(ui.ctx(), response.id);
        ui.weak("Used for audio generation. Kept in memory until you close Storycraft.");
    }

    pub(super) fn scene_audio_generation(&mut self, ui: &mut egui::Ui, scene: &Scene) {
        ui.strong(&scene.title);
        let scope = ui.make_persistent_id(("audio_concept", &self.p().id, &scene.id));
        let choices = mentions::matching_concept_tags(self.p(), "");
        let mut selected = ui.data_mut(|data| data.get_temp::<String>(scope))
            .filter(|id| choices.iter().any(|(candidate, _, _)| candidate == id));
        if let Some((_, title, handle)) = choices.iter().find(|(id, _, _)| Some(id) == selected.as_ref()) {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(format!("@{handle}")).color(interface::BLUE))
                    .on_hover_text(title);
                if interface::icon_button(ui, interface::Icon::Close, "Remove concept tag", false).clicked() {
                    selected = None;
                }
            });
        } else {
            let search_id = scope.with("query");
            let mut query = ui.data_mut(|data| data.get_temp::<String>(search_id)).unwrap_or_default();
            let response = ui.add(interface::line_edit(&mut query)
                .hint_text("@ Tag a concept…").desired_width(f32::INFINITY));
            let matches = mentions::matching_concept_tags(self.p(), &query);
            if response.has_focus() || !query.trim().is_empty() {
                egui::ScrollArea::vertical().id_salt(scope.with("suggestions")).max_height(130.).show(ui, |ui| {
                    for (id, title, handle) in &matches {
                        if ui.add(egui::Button::new(format!("{title} · @{handle}")).truncate()).clicked() {
                            selected = Some(id.clone());
                        }
                    }
                    if matches.is_empty() {
                        ui.weak("No concepts match.");
                    }
                });
            }
            if matches.len() == 1 && (response.has_focus() || response.lost_focus())
                && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter))
            {
                selected = Some(matches[0].0.clone());
            }
            if selected.is_some() {
                query.clear();
            }
            ui.data_mut(|data| data.insert_temp(search_id, query));
            if selected.is_none() && interface::control_button(ui, "New scene audio concept").clicked() {
                self.checkpoint();
                let id = self.pm().add_concept(ConceptKind::Prop);
                if let Some(node) = self.pm().nodes.iter_mut().find(|node| node.id == id) {
                    node.title = format!("{} audio", scene.title);
                }
                self.save();
                selected = Some(id);
            }
        }
        if let Some(concept) = selected {
            ui.data_mut(|data| data.insert_temp(scope, concept.clone()));
            self.concept_audio_form_inner(ui, &concept, None, Some(scene));
        } else {
            ui.data_mut(|data| data.remove::<String>(scope));
        }
    }

    pub(super) fn concept_audio_tools(&mut self, ui: &mut egui::Ui, concept: &str) {
        self.concept_audio_form(ui, concept, None);
    }

    pub(super) fn concept_audio_form(&mut self, ui: &mut egui::Ui, concept: &str, source: Option<(&str, &board_library::BoardCard)>) {
        self.concept_audio_form_inner(ui, concept, source, None);
    }

    fn concept_audio_form_inner(&mut self, ui: &mut egui::Ui, concept: &str,
        source: Option<(&str, &board_library::BoardCard)>, scene: Option<&Scene>,
    ) {
        let project = self.p().id.clone();
        let session = self
            .p()
            .sessions
            .get(self.session)
            .or_else(|| self.p().sessions.first())
            .cloned()
            .unwrap_or_else(|| "Concept audio".into());
        let node = self.p().nodes.iter().find(|n| n.id == concept).unwrap();
        let audio = match self.p().concept_audio_assets(node) {
            Ok(assets) => assets.into_iter().cloned().collect::<Vec<_>>(),
            Err(error) => {
                ui.label(error);
                return;
            }
        };
        let variants = node.audio_assets.clone();
        let take_number = variants.len() + 1;
        let target = (project.clone(), concept.to_owned());
        if source.is_some_and(|(board, card)| self.graph_video_active(board, &card.id)) && self.concept_audio.audition.take().is_some() {
            self.concept_audio.preview.dismiss_inline();
        }
        let source_card = source.map(|(board, card)| (board.to_owned(), card.id.clone()));
        if self.concept_audio.target.as_ref() != Some(&target) || self.concept_audio.source_card != source_card {
            self.concept_audio.source_card = source_card;
            self.concept_audio.target = Some(target.clone());
            self.concept_audio.draft = source.map(|(board, card)| canvas_audio_editor::seed(self.p(), board, card)).unwrap_or_default();
            self.concept_audio.audition = None;
            self.concept_audio.preview.dismiss_inline();
        }

        ui.separator();
        if scene.is_none() {
            ui.strong("Concept audio");
        }
        if source.is_some() && ui.add_enabled(self.concept_audio.pending.is_none(), egui::Button::new("Import audio take…")).clicked() {
            self.import_concept_audio(target.clone(), session.clone());
        }
        let render_form = |ui: &mut egui::Ui| {
            if self.concept_audio.key.trim().is_empty()
                && interface::control_button(ui, "Set ElevenLabs key in Settings").clicked()
            {
                self.ui.settings_open = true;
                self.ui.settings_tab = interface::SettingsTab::General;
                self.ui.focus_audio_settings = true;
            }
            let state = &mut self.concept_audio;
            let draft = &mut state.draft;
            ui.horizontal(|ui| {
                ui.selectable_value(&mut draft.mode, elevenlabs::Mode::Voice, "Voice");
                ui.selectable_value(&mut draft.mode, elevenlabs::Mode::Effect, "Sound effect");
            });
            ui.label("Take name");
            ui.add(interface::form_input(&mut draft.name).char_limit(100));
            if draft.mode == elevenlabs::Mode::Voice {
                ui.label("Voice ID for narration");
                ui.add(interface::form_input(&mut draft.voice).char_limit(64));
                ui.label("Script");
                ui.weak("For dialogue, leave the Voice ID above blank and start each line with its own voice ID followed by a colon.");
            } else {
                ui.label("Duration in seconds (optional)");
                ui.add(interface::form_input(&mut draft.duration).char_limit(10));
                ui.label("Describe the sound");
            }
            ui.add(interface::text_area(&mut draft.text).char_limit(5000).desired_rows(4).desired_width(f32::INFINITY));
            if ui.add_enabled(state.pending.is_none() && !state.key.trim().is_empty(), interface::primary_button("Generate audio take")).clicked() {
                match draft.prepare(take_number) {
                    Ok(request) => self.start_concept_audio(target.clone(), session, request, None),
                    Err(error) => state.result = Some((target.0.clone(), target.1.clone(), error)),
                }
            }
            let state = &self.concept_audio;
            if state.pending.is_some() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Preparing audio take…");
                });
            }
            if let Some((_, _, result)) = state.result.as_ref().filter(|(p, n, _)| p == &target.0 && n == &target.1) {
                ui.label(result);
            }
        };
        if scene.is_some() {
            render_form(ui);
            if !audio.is_empty() {
                ui.separator();
                ui.strong("Saved takes");
            }
        } else {
            egui::CollapsingHeader::new("Generate audio")
                .id_salt(("concept-audio", concept, source.map(|(_, card)| &card.id)))
                .default_open(source.is_some())
                .show(ui, render_form);
        }
        for asset in &audio {
            ui.push_id(&asset.id, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(&asset.name);
                    if let Some(metadata) = &asset.audio_generation {
                        ui.weak(&metadata.model);
                    }
                    let playing = self.concept_audio.audition.as_ref() == Some(&asset.id);
                    if ui
                        .add_enabled(
                            Path::new(&asset.path).is_file(),
                            egui::Button::new(if playing { "Close player" } else { "Audition" }),
                        )
                        .clicked()
                    {
                        if !playing && source.is_some() {
                            self.close_card_video();
                            self.ui.canvas_media.player.dismiss_inline();
                        }
                        self.concept_audio.preview.dismiss_inline();
                        self.concept_audio.audition = (!playing).then(|| asset.id.clone());
                    }
                    let alias = &variants
                        .iter()
                        .find(|variant| variant.asset_id == asset.id)
                        .unwrap()
                        .alias;
                    if ui
                        .small_button("Copy @ reference")
                        .on_hover_text(format!("@{alias}"))
                        .clicked()
                    {
                        ui.ctx().copy_text(format!("@{alias}"));
                    }
                    if let Some(scene) = scene {
                        ui.menu_button("Place cue", |ui| {
                            use crate::sequence::AudioRole;
                            for (role, label) in [(AudioRole::Voice, "Voice"), (AudioRole::Effect, "Sound effect")] {
                                if interface::control_button(ui, label).clicked()
                                    && self.add_scene_audio(&scene.id, asset, role)
                                {
                                    self.notice = "Placed at scene start. Move or trim it in Sequencer.".into();
                                    ui.close_menu();
                                }
                            }
                        });
                    }
                    if source.is_some() && ui.small_button("Export original…").clicked() {
                        self.export_original(asset);
                    }
                });
                if self.concept_audio.audition.as_ref() == Some(&asset.id) {
                    self.concept_audio.preview.show_audio(ui, &asset.path);
                }
            });
        }
    }

    fn import_concept_audio(&mut self, target: (String, String), session: String) {
        self.concept_audio.pending = Some(target);
        self.concept_audio.pending_generation = false;
        self.concept_audio.operation = None;
        self.concept_audio.result = None;
        let root = self.root.clone();
        let tx = self.tx.clone();
        self.runtime.spawn(async move {
            let result = match rfd::AsyncFileDialog::new().add_filter("Audio", &["mp3", "wav", "flac"]).pick_file().await {
                Some(file) => tokio::task::spawn_blocking(move || {
                    canvas_audio_editor::import_audio(file.path(), &root, &session)
                }).await.unwrap_or_else(|_| Err("Audio import was interrupted.".into())),
                None => Err("Audio import cancelled.".into()),
            };
            let _ = tx.send(Event::ConceptAudioFinished(result));
        });
    }

    pub(super) fn finish_concept_audio(&mut self, result: Result<Asset, String>) {
        let Some((project_id, concept_id)) = self.concept_audio.pending.take() else {
            return;
        };
        self.concept_audio.pending_generation = false;
        let operation_id = self.concept_audio.operation.take();
        let mut attached = None;
        let message = match result {
            Ok(mut asset) => {
                asset.generation_operation_id = operation_id.clone();
                let target = self.w.projects.iter_mut().find(|p| p.id == project_id);
                if let Some((project, index)) = target.and_then(|p| {
                    let index = p
                        .nodes
                        .iter()
                        .position(|n| n.id == concept_id && n.concept_kind.is_some())?;
                    Some((p, index))
                }) {
                    let asset_id = asset.id.clone();
                    let path = asset.path.clone();
                    let alias = alias(&asset_id).expect("managed audio uses a UUID");
                    project.nodes[index].audio_assets.push(Variant {
                        asset_id: asset_id.clone(),
                        alias,
                    });
                    project.assets.push(asset);
                    if self.save() {
                        attached = Some(asset_id);
                        "Saved the new take in Concept audio.".into()
                    } else {
                        let project = self
                            .w
                            .projects
                            .iter_mut()
                            .find(|p| p.id == project_id)
                            .unwrap();
                        project.nodes[index]
                            .audio_assets
                            .retain(|variant| variant.asset_id != asset_id);
                        project.assets.retain(|a| a.id != asset_id);
                        let _ = std::fs::remove_file(path);
                        self.notice.clone()
                    }
                } else {
                    let _ = std::fs::remove_file(asset.path);
                    "The destination concept was removed while the take was generating.".into()
                }
            }
            Err(error) => error,
        };
        if let Some(id) = operation_id {
            if let Ok(Some(mut operation)) = self.store.audio_operation(&id) {
                operation.status = if attached.is_some() { "completed" } else { "needs_review" }.into();
                operation.error = attached.is_none().then(|| message.clone());
                operation.asset_id = attached;
                let _ = self.store.save_audio_operation(&id, &operation);
            }
        }
        self.notice = message.clone();
        self.concept_audio.result = Some((project_id, concept_id, message));
    }
}


#[cfg(test)]
mod audio_tag_tests {
    use super::*;

    #[test]
    fn native_audio_tools_report_connection_and_recover_the_exact_take() {
        let directory = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let store = store::Store::open(&directory.path().join("workspace.sqlite")).unwrap();
        let mut app = App::with_context(&ctx, directory.path().into(), store, Workspace::default());
        let project = app.p().id.clone();
        let concept = app.pm().add_concept(ConceptKind::Prop);
        assert_eq!(app.audio_mcp_command("audio.connection", json!({})).unwrap()["configured"], false);
        app.concept_audio.key = "fixture-never-sent".into();
        let connection = app.audio_mcp_command("audio.connection", json!({})).unwrap();
        assert_eq!(connection["configured"], true);
        assert!(!connection.to_string().contains(&app.concept_audio.key));
        let args = json!({"project_id":project,"concept_id":concept,"operation_id":"fixture-audio","mode":"effect","text":"Waves","confirm":true});
        let operation = Operation {
            project: project.clone(), concept: concept.clone(), fingerprint: control::fingerprint(&args).unwrap(),
            status: "submission_unknown".into(), asset_id: None, error: None,
        };
        app.store.save_audio_operation("fixture-audio", &operation).unwrap();
        assert_eq!(app.audio_mcp_command("audio.generate", args.clone()).unwrap()["status"], "submission_unknown");
        let mut changed = args.clone(); changed["text"] = json!("Wind");
        assert!(app.audio_mcp_command("audio.generate", changed).is_err());
        app.concept_audio.pending = Some((project, concept.clone()));
        app.concept_audio.operation = Some("fixture-audio".into());
        assert_eq!(app.audio_mcp_command("audio.status", args.clone()).unwrap()["status"], "running");
        let asset_id = id();
        app.finish_concept_audio(Ok(Asset { id: asset_id.clone(), kind: Kind::Audio, origin: "elevenlabs".into(), ..Default::default() }));
        let result = app.audio_mcp_command("audio.generate", args).unwrap();
        assert_eq!(result["status"], "completed");
        assert_eq!(result["asset_id"], asset_id);
        assert_eq!(result["alias"], alias(&asset_id).unwrap());
        assert_eq!(app.p().nodes.iter().find(|n| n.id == concept).unwrap().audio_assets.len(), 1);
    }

    #[test]
    fn library_activity_includes_only_audio_generation_from_the_current_project() {
        let mut state = State { pending: Some(("project".into(), "concept".into())), ..Default::default() };
        assert_eq!(state.generating_concept("project"), None);
        state.pending_generation = true;
        assert_eq!(state.generating_concept("other"), None);
        assert_eq!(state.generating_concept("project"), Some("concept"));
    }

    #[test]
    fn concept_tags_match_title_or_handle_and_sort_alphabetically() {
        let mut p = Project::new("Test");
        for (title, handle) in [("Zebra", "gray-coat"), ("alpha", "gray-hat"), ("Barge", "river-barge")] {
            let effect = p.add_concept(ConceptKind::Prop);
            let node = p.nodes.iter_mut().find(|node| node.id == effect).unwrap();
            node.title = title.into();
            node.reference_name = handle.into();
        }
        assert_eq!(mentions::matching_concept_tags(&p, "@GRAY").iter()
            .map(|(_, title, _)| title.as_str()).collect::<Vec<_>>(), ["alpha", "Zebra"]);
        assert_eq!(mentions::matching_concept_tags(&p, "barge").len(), 1);
    }
}
