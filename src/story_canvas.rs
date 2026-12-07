use super::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

#[derive(Default, Clone, Serialize, Deserialize)]
pub struct StoryCanvas {
    #[serde(default)]
    pub positions: BTreeMap<String, [f32; 2]>,
    #[serde(default)]
    pub notes: Vec<CanvasNote>,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct CanvasNote {
    pub id: String,
    pub title: String,
    pub text: String,
    pub x: f32,
    pub y: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub concept_id: Option<String>,
}
impl StoryCanvas {
    pub fn is_empty(&self) -> bool {
        self.positions.is_empty() && self.notes.is_empty()
    }
    pub fn validate(&self, p: &Project) -> Result<(), String> {
        let concepts: HashSet<_> = p
            .nodes
            .iter()
            .filter(|n| n.concept_kind.is_some())
            .map(|n| &n.id)
            .collect();
        let mut ids: HashSet<_> = p.nodes.iter().map(|n| &n.id).collect();
        if self
            .positions
            .iter()
            .any(|(id, xy)| !concepts.contains(id) || !xy.iter().all(|v| v.is_finite()))
            || self.notes.iter().any(|n| {
                n.id.is_empty()
                    || !ids.insert(&n.id)
                    || !n.x.is_finite()
                    || !n.y.is_finite()
                    || n.concept_id
                        .as_ref()
                        .is_some_and(|id| !concepts.contains(id))
            })
        {
            return Err("The story canvas has an invalid card or link.".into());
        }
        Ok(())
    }
    pub fn forget_concepts(&mut self, removed: &HashSet<String>) {
        self.positions.retain(|id, _| !removed.contains(id));
        for note in &mut self.notes {
            if note
                .concept_id
                .as_ref()
                .is_some_and(|k| removed.contains(k))
            {
                note.concept_id = None;
            }
        }
    }
}

pub(super) struct CanvasView {
    project: String,
    pan: Vec2,
    zoom: f32,
    pub(super) recenter: bool,
    note: Option<String>,
    sync_settings: Option<PathBuf>,
    syncing: Option<std::sync::mpsc::Receiver<String>>,
    sync_status: String,
}
impl Default for CanvasView {
    fn default() -> Self {
        Self {
            project: String::new(),
            pan: Vec2::splat(16.),
            zoom: 0.8,
            recenter: true,
            note: None,
            sync_settings: std::env::var_os("STORYCRAFT_CANVAS_SETTINGS").map(PathBuf::from),
            syncing: None,
            sync_status: String::new(),
        }
    }
}
struct Card {
    id: String,
    title: String,
    detail: String,
    kind: Option<ConceptKind>,
    image: Option<String>,
    pos: Pos2,
    note: bool,
}
impl Card {
    fn size(&self) -> Vec2 {
        if self.image.is_some() {
            // A 282-point media well, with a gutter in the production graph's 300-point columns.
            Vec2::new(294., 210.)
        } else {
            Vec2::new(244., 168.)
        }
    }
}
impl App {
    fn story_canvas_sync_controls(&mut self, ui: &mut egui::Ui) {
        let project_id = self.p().id.clone();
        let socket = self.root.join("storycraft.sock");
        let state = &mut self.ui.story.canvas;
        if let Some(receiver) = &state.syncing {
            match receiver.try_recv() {
                Ok(status) => {
                    state.sync_status = status;
                    state.syncing = None;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    state.sync_status = "Studio sync stopped.".into();
                    state.syncing = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    ui.ctx().request_repaint_after(Duration::from_millis(200))
                }
            }
        }
        let enabled = cfg!(unix)
            && state.syncing.is_none()
            && std::env::var_os("STORYCRAFT_OFFLINE_QA").is_none();
        ui.menu_button("Studio", |ui| {
            if ui
                .add_enabled(enabled, egui::Button::new("Sync to BFL Studio"))
                .clicked()
            {
                ui.close_menu();
                if state.sync_settings.is_none() {
                    state.sync_settings = rfd::FileDialog::new()
                        .add_filter("Studio board settings", &["json"])
                        .pick_file();
                }
                if let Some(settings) = state.sync_settings.clone() {
                    let script = platform::resource("scripts/sync-story-canvas.mjs");
                    let (tx, rx) = std::sync::mpsc::channel();
                    state.syncing = Some(rx);
                    state.sync_status = "Syncing story canvas...".into();
                    std::thread::spawn(move || {
                        let result = std::process::Command::new("node")
                            .arg(script)
                            .arg(settings)
                            .arg(socket)
                            .arg(project_id)
                            .output();
                        let text = match result {
                            Ok(out) if out.status.success() => {
                                String::from_utf8_lossy(&out.stdout).trim().to_owned()
                            }
                            Ok(out) => String::from_utf8_lossy(&out.stderr)
                                .trim()
                                .chars()
                                .take(480)
                                .collect(),
                            Err(e) => format!("Could not start Studio sync: {e}"),
                        };
                        let _ = tx.send(text);
                    });
                }
            }
            if enabled && state.sync_settings.is_some() && ui.button("Change boards").clicked() {
                ui.close_menu();
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("Studio board settings", &["json"])
                    .pick_file()
                {
                    state.sync_settings = Some(path);
                }
            }
        });
        if !state.sync_status.is_empty() {
            ui.small(&state.sync_status);
        }
    }
    pub(super) fn draw_story_canvas(&mut self, ui: &mut egui::Ui) {
        let project_id = self.p().id.clone();
        if self.ui.story.canvas.project != project_id {
            self.ui.story.canvas = CanvasView {
                project: project_id.clone(),
                ..Default::default()
            };
        }
        let mut cards = Vec::new();
        for n in self.p().nodes.iter().filter(|n| n.concept_kind.is_some()) {
            cards.push(Card {
                id: n.id.clone(),
                title: n.title.clone(),
                detail: n.concept_kind.unwrap().label().into(),
                pos: Pos2::new(n.x, n.y),
                kind: n.concept_kind,
                image: n
                    .selected_image_id()
                    .and_then(|id| self.p().assets.iter().find(|a| a.id == id))
                    .and_then(Asset::preview_path)
                    .map(|path| path.to_string_lossy().into_owned()),
                note: false,
            });
        }
        for n in &self.p().story_canvas.notes {
            cards.push(Card {
                id: n.id.clone(),
                title: n.title.clone(),
                detail: n.text.clone(),
                pos: Pos2::new(n.x, n.y),
                kind: None,
                image: None,
                note: true,
            });
        }
        ui.collapsing("Project notes", |ui| {
            ui.add(
                interface::text_area(&mut self.pm().notes)
                    .desired_rows(3)
                    .desired_width(f32::INFINITY),
            );
        });
        let mut fit = false;
        let mut add = false;
        ui.horizontal_wrapped(|ui| {
            add = ui.button("Add note").clicked();
            fit = ui.button("Fit canvas").clicked();
            self.story_canvas_sync_controls(ui);
        });
        let height = ui.available_height().max(0.);
        let (rect, response) = ui.allocate_exact_size(
            Vec2::new(ui.available_width(), height),
            egui::Sense::click_and_drag(),
        );
        let view = &mut self.ui.story.canvas;
        if fit && !cards.is_empty() {
            let bounds = cards.iter().fold(Rect::NOTHING, |r, c| {
                r.union(Rect::from_min_size(c.pos, c.size()))
            });
            view.zoom = ((rect.width() - 24.) / bounds.width())
                .min((height - 24.) / bounds.height())
                .clamp(0.035, 1.25);
            view.pan = rect.size() * 0.5 - bounds.center().to_vec2() * view.zoom;
        }
        if view.recenter {
            if let Some(c) = cards.iter().find(|c| c.id == self.ui.story.focus) {
                let available = (rect.size() - Vec2::splat(10.)).max(Vec2::splat(1.));
                view.zoom = (available.x / c.size().x)
                    .min(available.y / c.size().y)
                    .clamp(0.035, 1.15);
                view.pan = rect.size() * 0.5 - (c.pos.to_vec2() + c.size() * 0.5) * view.zoom;
            }
            view.recenter = false;
        }
        if response.dragged() {
            view.pan += response.drag_delta();
        }
        if let Some(mouse) = ui
            .input(|i| i.pointer.hover_pos())
            .filter(|p| rect.contains(*p))
        {
            let delta = ui.input(|i| i.smooth_scroll_delta.y);
            if delta.abs() > 0.1 {
                let old = view.zoom;
                view.zoom = (old * (delta * 0.002).exp()).clamp(0.035, 2.);
                let local = mouse - rect.min;
                view.pan = local - (local - view.pan) * (view.zoom / old);
            }
        }
        let zoom = view.zoom;
        let origin = rect.min + view.pan;
        if add {
            self.checkpoint();
            let at = (rect.center() - origin) / zoom;
            let id = id();
            self.pm().story_canvas.notes.push(CanvasNote {
                id: id.clone(),
                title: "New note".into(),
                text: String::new(),
                x: at.x,
                y: at.y,
                concept_id: None,
            });
            self.ui.story.canvas.note = Some(id);
        }
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 6, interface::FIELD);
        let positions: BTreeMap<_, _> = cards
            .iter()
            .map(|c| {
                (
                    c.id.as_str(),
                    origin + (c.pos.to_vec2() + c.size() * 0.5) * zoom,
                )
            })
            .collect();
        let line = |from: &str, to: &str, color| {
            if let (Some(&a), Some(&b)) = (positions.get(from), positions.get(to)) {
                painter.line_segment([a, b], Stroke::new(1.2_f32, color));
            }
        };
        for link in &self.p().story_links {
            line(&link.from, &link.to, interface::MUTED);
        }
        for note in &self.p().story_canvas.notes {
            if let Some(concept) = &note.concept_id {
                line(&note.id, concept, interface::BLUE);
            }
        }
        for c in &cards {
            let card = Rect::from_min_size(origin + c.pos.to_vec2() * zoom, c.size() * zoom);
            if !rect.intersects(card) {
                continue;
            }
            let selected = if c.note {
                self.ui.story.canvas.note.as_ref() == Some(&c.id)
            } else {
                self.ui.story.focus == c.id
            };
            let r = ui.interact(
                card.intersect(rect),
                ui.id().with(("story-card", &c.id)),
                egui::Sense::click_and_drag(),
            );
            painter.rect_filled(
                card,
                12. * zoom,
                if c.note {
                    Color32::from_rgb(67, 56, 36)
                } else if selected {
                    interface::ACTIVE
                } else {
                    interface::CARD
                },
            );
            painter.rect_stroke(
                card,
                12. * zoom,
                Stroke::new(
                    1.0_f32,
                    if selected {
                        interface::BLUE
                    } else {
                        interface::BORDER
                    },
                ),
                egui::StrokeKind::Inside,
            );
            if let Some(path) = &c.image {
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(card));
                child.set_clip_rect(rect.intersect(card));
                let frame = Rect::from_min_max(
                    card.min + Vec2::new(6., 32.) * zoom,
                    card.max - Vec2::splat(6. * zoom),
                );
                interface::paint_reference(&child, path, frame);
            }
            let text = painter.with_clip_rect(rect.intersect(card.shrink(4. * zoom)));
            if let Some(kind) = c.kind {
                canvas::concept_icon(
                    &text,
                    card.min + Vec2::new(19., 21.) * zoom,
                    Some(kind),
                    zoom,
                );
            }
            for (y, label, size, color) in [
                (12., &c.title, 16., Color32::WHITE),
                (44., &c.detail, 13., interface::MUTED),
            ] {
                if c.image.is_some() && y > 12. {
                    continue;
                }
                if c.note && y > 12. {
                    let layout = text.layout(
                        label.clone(),
                        egui::FontId::proportional(size * zoom),
                        color,
                        (c.size().x - 20.) * zoom,
                    );
                    text.galley(card.min + Vec2::new(10., y) * zoom, layout, color);
                    continue;
                }
                text.text(
                    card.min
                        + Vec2::new(
                            if c.kind.is_some() && y == 12. {
                                34.
                            } else {
                                10.
                            },
                            y,
                        ) * zoom,
                    egui::Align2::LEFT_TOP,
                    label,
                    egui::FontId::proportional(size * zoom),
                    color,
                );
            }
            r.clone().on_hover_text(&c.title);
            if r.clicked() {
                if c.note {
                    self.ui.story.canvas.note = Some(c.id.clone());
                } else {
                    self.open_concept_editor(&c.id);
                    self.ui.story.canvas.recenter = true;
                    self.ui.story.canvas.note = None;
                }
            }
            if r.drag_started() {
                self.checkpoint();
            }
            if r.dragged() {
                let pos = c.pos + r.drag_delta() / zoom;
                if c.note {
                    if let Some(n) = self
                        .pm()
                        .story_canvas
                        .notes
                        .iter_mut()
                        .find(|n| n.id == c.id)
                    {
                        (n.x, n.y) = (pos.x, pos.y);
                    }
                } else {
                    if let Some(node) = self.pm().nodes.iter_mut().find(|node| node.id == c.id) {
                        node.x = pos.x;
                        node.y = pos.y;
                    }
                    self.pm().story_canvas.positions.remove(&c.id);
                }
            }
        }
        if let Some(i) = self
            .ui
            .story
            .canvas
            .note
            .as_ref()
            .and_then(|id| self.p().story_canvas.notes.iter().position(|n| &n.id == id))
        {
            let mut open = true;
            egui::Window::new("Edit note")
                .id(ui.id().with("story-note-editor"))
                .open(&mut open)
                .default_width(300.)
                .resizable(true)
                .show(ui.ctx(), |ui| {
                    let choices: Vec<_> = cards.iter().filter(|c| !c.note).collect();
                    let note = &mut self.pm().story_canvas.notes[i];
                    ui.add(interface::line_edit(&mut note.title));
                    ui.add(
                        interface::text_area(&mut note.text)
                            .hint_text("Note")
                            .desired_rows(2)
                            .desired_width(f32::INFINITY),
                    );
                    ui.horizontal(|ui| {
                        egui::ComboBox::from_id_salt("story-note-concept")
                            .selected_text(
                                choices
                                    .iter()
                                    .find(|c| Some(&c.id) == note.concept_id.as_ref())
                                    .map_or("Link to concept", |c| c.title.as_str()),
                            )
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut note.concept_id, None, "Unlinked");
                                for c in choices {
                                    ui.selectable_value(
                                        &mut note.concept_id,
                                        Some(c.id.clone()),
                                        &c.title,
                                    );
                                }
                            });
                    });
                    if ui.small_button("Remove note").clicked() {
                        self.checkpoint();
                        self.pm().story_canvas.notes.remove(i);
                        self.ui.story.canvas.note = None;
                    }
                });
            if !open {
                self.ui.story.canvas.note = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn canvas_uses_the_remaining_window_and_production_card_coordinates() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let store = store::Store::open(&dir.path().join("workspace.sqlite")).unwrap();
        let mut app = App::with_context(&ctx, dir.path().into(), store, Workspace::default());
        let a = app.pm().add_concept(ConceptKind::Character);
        let b = app.pm().add_concept(ConceptKind::Location);
        for (key, title, x) in [(&a, "Sailor", 640.), (&b, "Harbour", 940.)] {
            let n = app.pm().nodes.iter_mut().find(|n| &n.id == key).unwrap();
            n.title = title.into();
            n.x = x;
            n.y = 2680.;
        }
        app.ui.story.focus = a.clone();
        for height in [480., 1280.] {
            app.ui.story.canvas.recenter = true;
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1200., height))),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| app.draw_story_canvas(ui));
                },
            );
            let board = out
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::epaint::Shape::Rect(r) if r.fill == interface::FIELD => Some(r.rect),
                    _ => None,
                })
                .max_by(|a, b| a.height().total_cmp(&b.height()))
                .unwrap();
            assert!(
                board.bottom() > height - 16.,
                "board ends at {}",
                board.bottom()
            );
            let label = |name: &str| {
                out.shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        egui::epaint::Shape::Text(t) if t.galley.text() == name => Some(t.pos),
                        _ => None,
                    })
                    .unwrap()
            };
            let offset = label("Harbour") - label("Sailor");
            assert!((offset.x - 300. * app.ui.story.canvas.zoom).abs() < 1. && offset.y.abs() < 1.);
        }
    }

    #[test]
    fn layout_and_notes_round_trip_without_affecting_generation_wires() {
        let mut p = Project::new("Test");
        let concept = p.add_concept(ConceptKind::Character);
        p.story_canvas
            .positions
            .insert(concept.clone(), [120., 48.]);
        p.story_canvas.notes.push(CanvasNote {
            id: "note-1".into(),
            title: "Voice".into(),
            text: "Call across the water.".into(),
            x: 248.,
            y: 240.,
            concept_id: Some(concept.clone()),
        });
        let mut p: Project = serde_json::from_value(serde_json::to_value(p).unwrap()).unwrap();
        p.validate_storyworld().unwrap();
        assert_eq!(p.story_canvas.notes[0].text, "Call across the water.");
        assert!(p.edges.is_empty());
        p.remove_node(&concept);
        assert_eq!(p.story_canvas.notes[0].concept_id, None);
        assert!(p.story_canvas.positions.is_empty());
        p.validate_storyworld().unwrap();
    }
}
