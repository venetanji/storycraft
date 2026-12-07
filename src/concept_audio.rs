use super::*;
use std::path::Path;

#[derive(Default)]
pub(super) struct State {
    key: String,
    target: Option<(String, String)>,
    draft: elevenlabs::Draft,
    source_card: Option<(String, String)>,
    pending: Option<(String, String)>,
    result: Option<(String, String, String)>,
    audition: Option<String>,
    pub preview: preview::VideoPreview,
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
    pub(super) fn concept_audio_tools(&mut self, ui: &mut egui::Ui, concept: &str) {
        self.concept_audio_form(ui, concept, None);
    }

    pub(super) fn concept_audio_form(&mut self, ui: &mut egui::Ui, concept: &str, source: Option<(&str, &board_library::BoardCard)>) {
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
        ui.strong("Concept audio");
        if source.is_some() && ui.add_enabled(self.concept_audio.pending.is_none(), egui::Button::new("Import audio take…")).clicked() {
            self.import_concept_audio(target.clone(), session.clone());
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
                    if source.is_some() && ui.small_button("Export original…").clicked() {
                        self.export_original(asset);
                    }
                });
                if self.concept_audio.audition.as_ref() == Some(&asset.id) {
                    self.concept_audio.preview.show_audio(ui, &asset.path);
                }
            });
        }
        egui::CollapsingHeader::new("Generate audio")
            .id_salt(("concept-audio", concept, source.map(|(_, card)| &card.id)))
            .default_open(source.is_some())
            .show(ui, |ui| {
                let state = &mut self.concept_audio;
                let draft = &mut state.draft;
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut draft.mode, elevenlabs::Mode::Voice, "Voice");
                    ui.selectable_value(&mut draft.mode, elevenlabs::Mode::Effect, "Sound effect");
                });
                ui.label("ElevenLabs API key for this session");
                let key_edit = egui::TextEdit::singleline(&mut state.key)
                    .password(true).char_limit(256).show(ui);
                let mut edit_state = key_edit.state;
                edit_state.clear_undoer();
                edit_state.store(ui.ctx(), key_edit.response.id);
                ui.label("Take name");
                ui.add(egui::TextEdit::singleline(&mut draft.name).char_limit(100));
                if draft.mode == elevenlabs::Mode::Voice {
                    ui.label("Voice ID for narration");
                    ui.add(egui::TextEdit::singleline(&mut draft.voice).char_limit(64));
                    ui.label("Script");
                    ui.weak("For dialogue, leave the Voice ID above blank and start each line with its own voice ID followed by a colon.");
                } else {
                    ui.label("Duration in seconds (optional)");
                    ui.add(egui::TextEdit::singleline(&mut draft.duration).char_limit(10));
                    ui.label("Describe the sound");
                }
                ui.add(egui::TextEdit::multiline(&mut draft.text).char_limit(5000).desired_rows(4).desired_width(f32::INFINITY));
                if ui.add_enabled(state.pending.is_none() && !state.key.trim().is_empty(), egui::Button::new("Generate one take")).clicked() {
                    match draft.prepare(take_number) {
                        Ok(request) => {
                            state.pending = Some(target.clone());
                            state.result = None;
                            let key = state.key.trim().to_owned();
                            let root = self.root.clone();
                            let tx = self.tx.clone();
                            self.runtime.spawn(async move {
                                let result = request.generate(key, root, session).await;
                                let _ = tx.send(Event::ConceptAudioFinished(result));
                            });
                        }
                        Err(error) => state.result = Some((target.0.clone(), target.1.clone(), error)),
                    }
                }
                if state.pending.is_some() {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Preparing audio take…");
                    });
                }
                if let Some((_, _, result)) = state.result.as_ref().filter(|(p, n, _)| p == &target.0 && n == &target.1) {
                    ui.label(result);
                }
            });
    }

    fn import_concept_audio(&mut self, target: (String, String), session: String) {
        self.concept_audio.pending = Some(target);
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
        let message = match result {
            Ok(asset) => {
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
        self.notice = message.clone();
        self.concept_audio.result = Some((project_id, concept_id, message));
    }
}
