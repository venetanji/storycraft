use super::*;
use board_library::BoardCard;
use std::path::Path;

pub(super) fn import_audio(path: &Path, root: &Path, session: &str) -> Result<Asset, String> {
    let extension = path
        .extension()
        .and_then(|v| v.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if !matches!(extension.as_str(), "mp3" | "wav" | "flac") {
        return Err("Choose an MP3, WAV or FLAC file.".into());
    }
    file_tasks::prepare_media(path, root, session).map_err(|e| e.to_string())
}

fn current_audio<'a>(p: &'a Project, card: &BoardCard) -> Option<&'a Asset> {
    let asset = if let Some(remote) = &card.selected_asset {
        canvas_media::native_asset(p, remote, card.local_asset.as_deref())
    } else {
        card.local_asset
            .as_deref()
            .and_then(|id| p.assets.iter().find(|a| a.id == id))
    };
    asset.filter(|a| a.kind == Kind::Audio)
}

pub(super) fn seed(p: &Project, board: &str, card: &BoardCard) -> elevenlabs::Draft {
    let meta = current_audio(p, card).and_then(|a| a.audio_generation.as_ref());
    let name = card.name.to_ascii_lowercase();
    let effect = meta.map_or_else(
        || {
            ["sound effect", "sfx", "ambience", "ambient", "foley"]
                .iter()
                .any(|word| name.contains(word))
        },
        |m| m.kind == "sfx",
    );
    let board = p.board_library.boards.iter().find(|b| b.id == board);
    let mut text = card.text.trim().to_owned();
    if text.is_empty() {
        if let Some(b) = board {
            text = card
                .inputs
                .iter()
                .filter_map(|id| b.cards.iter().find(|c| &c.id == id && c.kind == "text"))
                .map(|c| c.text.trim())
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("\n");
        }
    }
    if text.is_empty() && effect {
        text = card.name.clone();
    }
    elevenlabs::Draft {
        mode: if effect {
            elevenlabs::Mode::Effect
        } else {
            elevenlabs::Mode::Voice
        },
        name: card.name.chars().take(100).collect(),
        text: text.chars().take(5000).collect(),
        ..Default::default()
    }
}

fn attach(p: &mut Project, concept: &str, asset: &str) -> Result<(), String> {
    if !p
        .assets
        .iter()
        .any(|a| a.id == asset && a.kind == Kind::Audio)
    {
        return Err("This audio take is no longer in the project.".into());
    }
    let index = p
        .nodes
        .iter()
        .position(|n| n.id == concept && n.concept_kind.is_some())
        .ok_or("The audio concept is no longer available.")?;
    if p.nodes[index]
        .audio_assets
        .iter()
        .any(|v| v.asset_id == asset)
    {
        return Ok(());
    }
    let mut alias =
        concept_audio::alias(asset).unwrap_or_else(|| concept_audio::alias(&id()).unwrap());
    // Takes can be shared between concepts. Each graph mention identifies a single variant.
    while p.nodes.iter().any(|n| {
        n.audio_assets.iter().any(|v| v.alias == alias)
            || n.concept_kind.is_some() && mentions::concept_handle(n) == alias
    }) {
        alias = concept_audio::alias(&id()).unwrap();
    }
    p.nodes[index].audio_assets.push(concept_audio::Variant {
        asset_id: asset.into(),
        alias,
    });
    Ok(())
}

fn bind(
    p: &mut Project,
    board: &str,
    card_id: &str,
    existing: Option<&str>,
) -> Result<String, String> {
    let bi = p
        .board_library
        .boards
        .iter()
        .position(|b| b.id == board)
        .ok_or("This canvas is no longer available.")?;
    let ci = p.board_library.boards[bi]
        .cards
        .iter()
        .position(|c| c.id == card_id && c.kind == "audio")
        .ok_or("This audio card is no longer available.")?;
    let card = &p.board_library.boards[bi].cards[ci];
    let local = current_audio(p, card).map(|a| a.id.clone());
    let bound = card.local_concept.as_ref().and_then(|id| {
        p.nodes
            .iter()
            .find(|n| &n.id == id && n.concept_kind.is_some())
    });
    let concept = match (bound, existing) {
        (Some(n), Some(id)) if n.id != id => {
            return Err("This card is already linked to another concept.".into())
        }
        (Some(n), _) => n.id.clone(),
        (None, Some(id)) => p
            .nodes
            .iter()
            .find(|n| n.id == id && n.concept_kind.is_some())
            .ok_or("The selected concept is no longer available.")?
            .id
            .clone(),
        (None, None) => {
            let name = card.name.clone();
            let prompt = card.text.clone();
            let id = p.add_concept(ConceptKind::Moodboard);
            let node = p.nodes.iter_mut().find(|n| n.id == id).unwrap();
            node.title = name;
            node.prompt = prompt;
            id
        }
    };
    if let Some(asset) = local {
        attach(p, &concept, &asset)?;
    }
    p.board_library.boards[bi].cards[ci].local_concept = Some(concept.clone());
    Ok(concept)
}

impl App {
    pub(super) fn canvas_audio_editor(&mut self, ui: &mut egui::Ui, board: &str, card: &BoardCard) {
        if card.kind != "audio" {
            return;
        }
        let concept = card.local_concept.as_ref().and_then(|id| {
            self.p()
                .nodes
                .iter()
                .find(|n| &n.id == id && n.concept_kind.is_some())
        });
        let mut choice = None;
        if let Some(n) = concept {
            let concept = n.id.clone();
            ui.label(format!("Audio concept · {}", n.title));
            if let Some(take) = current_audio(self.p(), card) {
                if !n.audio_assets.iter().any(|v| v.asset_id == take.id)
                    && ui.button("Add current output to takes").clicked()
                {
                    choice = Some(Some(concept.clone()));
                }
            }
            self.concept_audio_form(ui, &concept, Some((board, card)));
            ui.weak("Use Copy @ reference for the native graph. To use a take in Studio, export the original, add it to the Studio Library, then choose its asset ID on this card.");
        } else {
            ui.strong("Audio takes");
            ui.weak("Link this card to a local concept to generate, import and audition alternate takes.");
            if ui.button("Create audio concept").clicked() {
                choice = Some(None);
            }
            let options: Vec<_> = self
                .p()
                .nodes
                .iter()
                .filter(|n| n.concept_kind.is_some())
                .map(|n| (&n.id, &n.title))
                .collect();
            if !options.is_empty() {
                egui::ComboBox::from_id_salt(("canvas-audio-concept", board, &card.id))
                    .selected_text("Link existing concept…")
                    .show_ui(ui, |ui| {
                        for (id, title) in options {
                            if ui.selectable_label(false, title).clicked() {
                                choice = Some(Some(id.clone()));
                            }
                        }
                    });
            }
        }
        if let Some(existing) = choice {
            let before = self.p().clone();
            self.checkpoint();
            match bind(self.pm(), board, &card.id, existing.as_deref()) {
                Ok(_) => {
                    if !self.save() {
                        *self.pm() = before;
                    }
                }
                Err(error) => {
                    *self.pm() = before;
                    self.notice = error;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture(dir: &Path) -> (Project, String, String) {
        let mut p = Project::new("test");
        let source = dir.join("take.mp3");
        std::fs::write(&source, b"fixture").unwrap();
        let take = import_audio(&source, dir, "Test session").unwrap();
        let take_id = take.id.clone();
        p.assets.push(take);
        let b = id();
        p.board_library.boards.push(board_library::Board {
            id: b.clone(),
            title: "Board".into(),
            source: String::new(),
            revision: None,
            groups: vec![],
            cards: vec![
                BoardCard {
                    id: "audio".into(),
                    kind: "audio".into(),
                    name: "Stockholm siege - sound effects".into(),
                    inputs: vec!["prompt".into()],
                    local_asset: Some(take_id.clone()),
                    selected_asset: Some(id()),
                    ..Default::default()
                },
                BoardCard {
                    id: "prompt".into(),
                    kind: "text".into(),
                    text: "Distant horses on cobblestones".into(),
                    ..Default::default()
                },
            ],
        });
        (p, b, take_id)
    }
    #[test]
    fn canvas_audio_binding_preserves_selection_and_creates_a_graph_alias() {
        let dir = tempfile::tempdir().unwrap();
        let (mut p, board, take) = fixture(dir.path());
        let selected = p.board_library.boards[0].cards[0].selected_asset.clone();
        let concept = bind(&mut p, &board, "audio", None).unwrap();
        assert_eq!(bind(&mut p, &board, "audio", None).unwrap(), concept);
        let card = &p.board_library.boards[0].cards[0];
        assert_eq!(card.selected_asset, selected);
        assert_eq!(card.local_concept.as_deref(), Some(concept.as_str()));
        let form = seed(&p, &board, card);
        assert!(form.mode == elevenlabs::Mode::Effect);
        assert_eq!(form.text, "Distant horses on cobblestones");
        assert_eq!(p.nodes[0].audio_assets.len(), 1);
        let alias = &p.nodes[0].audio_assets[0].alias;
        assert_eq!(p.concept_audio_reference(alias).unwrap().1.id, take);
    }
    #[test]
    fn canvas_audio_inspector_offers_the_take_workflow_after_binding() {
        let dir = tempfile::tempdir().unwrap();
        let (mut project, board, _) = fixture(dir.path());
        bind(&mut project, &board, "audio", None).unwrap();
        let card = project.board_library.boards[0].cards[0].clone();
        let ctx = egui::Context::default();
        let store = store::Store::open(&dir.path().join("workspace.sqlite")).unwrap();
        let mut app = App::with_context(&ctx, dir.path().into(), store, Workspace::default());
        *app.pm() = project;
        let frame = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(520., 850.))),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .show(ctx, |ui| app.canvas_audio_editor(ui, &board, &card));
            },
        );
        for label in [
            "Audition",
            "Copy @ reference",
            "Import audio take…",
            "Generate audio take",
            "Describe the sound",
        ] {
            assert!(
                frame.shapes.iter().any(|shape| matches!(&shape.shape,
                egui::epaint::Shape::Text(text) if text.galley.text() == label)),
                "missing {label}"
            );
        }
        assert!(app.p().jobs.is_empty());
    }

    #[test]
    fn canvas_audio_existing_concept_keeps_images_and_aliases_unambiguous() {
        let dir = tempfile::tempdir().unwrap();
        let (mut p, board, take) = fixture(dir.path());
        let first = p.add_concept(ConceptKind::Character);
        let second = p.add_concept(ConceptKind::Character);
        let image = id();
        p.nodes[1].asset = Some(image.clone());
        attach(&mut p, &first, &take).unwrap();
        bind(&mut p, &board, "audio", Some(&second)).unwrap();
        assert_eq!(p.nodes[1].asset.as_deref(), Some(image.as_str()));
        let aliases: Vec<_> = p.nodes.iter().map(|n| &n.audio_assets[0].alias).collect();
        assert_ne!(aliases[0], aliases[1]);
        for alias in aliases {
            assert_eq!(p.concept_audio_reference(alias).unwrap().1.id, take);
        }
        let r = bind(&mut p, &board, "audio", Some(&first));
        assert!(r.is_err());
        let card = &mut p.board_library.boards[0].cards[0];
        card.name = "Maren and Klaus - dialogue".into();
        card.text = "voice_one: At dawn.".into();
        let f = seed(&p, &board, &p.board_library.boards[0].cards[0]);
        assert!(f.mode == elevenlabs::Mode::Voice);
        assert!(f.prepare(1).is_ok());
        assert!(import_audio(&dir.path().join("audio.png"), dir.path(), "Test").is_err());
    }
}
