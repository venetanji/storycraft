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
    center_card: Option<String>,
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
            center_card: None,
            sync_settings: std::env::var_os("STORYCRAFT_CANVAS_SETTINGS").map(PathBuf::from),
            syncing: None,
            sync_status: String::new(),
        }
    }
}
#[derive(Copy, Clone, PartialEq, Eq)]
enum Content {
    Concept,
    Note,
    FreeText,
    ProjectWriting,
    SceneWriting(usize),
    Relationship(usize),
}
struct Card {
    id: String,
    title: String,
    detail: String,
    kind: Option<ConceptKind>,
    image: Option<String>,
    pos: Pos2,
    content: Content,
}
const ROW_SCALE: f32 = 1.8;
fn display_pos(p: Pos2) -> Pos2 {
    Pos2::new(p.x, p.y * ROW_SCALE)
}
fn production_pos(p: Pos2) -> Pos2 {
    Pos2::new(p.x, p.y / ROW_SCALE)
}
impl Card {
    fn size(&self) -> Vec2 {
        if self.image.is_some() {
            Vec2::new(294., 210.)
        } else {
            Vec2::new(244., 168.)
        }
    }
    fn bounds(&self) -> Rect {
        Rect::from_min_size(display_pos(self.pos), self.size())
    }
}

fn story_cards(project: &Project) -> Vec<Card> {
    let mut cards = Vec::new();
    let mut concepts = BTreeMap::new();
    for node in &project.nodes {
        let concept = node.concept_kind;
        if concept.is_none()
            && !(node.kind == Kind::Text
                && node.graph_scope.is_none()
                && node.shot_id.is_none()
                && node.design_role.is_none())
        {
            continue;
        }
        if concept.is_some() {
            concepts.insert(
                node.id.as_str(),
                (node.title.as_str(), Pos2::new(node.x, node.y)),
            );
        }
        cards.push(Card {
            id: node.id.clone(),
            title: node.title.clone(),
            detail: concept.map_or_else(|| node.prompt.clone(), |k| k.label().into()),
            kind: concept,
            image: concept
                .and_then(|_| node.selected_image_id())
                .map(str::to_owned),
            pos: Pos2::new(node.x, node.y),
            content: if concept.is_some() {
                Content::Concept
            } else {
                Content::FreeText
            },
        });
    }
    for note in &project.story_canvas.notes {
        cards.push(Card {
            id: note.id.clone(),
            title: note.title.clone(),
            detail: note.text.clone(),
            pos: Pos2::new(note.x, note.y),
            kind: None,
            image: None,
            content: Content::Note,
        });
    }
    let right = concepts
        .values()
        .map(|(_, p)| p.x)
        .reduce(f32::max)
        .unwrap_or(0.)
        + 336.;
    let top = concepts
        .values()
        .map(|(_, p)| p.y)
        .reduce(f32::min)
        .unwrap_or(0.);
    let mut write = |id: String, title: String, detail: String, at: Pos2, content| {
        cards.push(Card {
            id,
            title,
            detail,
            pos: at,
            kind: None,
            image: None,
            content,
        });
    };
    write(
        "project/writing".into(),
        "Project notes".into(),
        project.notes.clone(),
        Pos2::new(right, top),
        Content::ProjectWriting,
    );
    let mut row = 1;
    for (i, scene) in project
        .scenes
        .iter()
        .enumerate()
        .filter(|(_, s)| !s.description.is_empty())
    {
        write(
            format!("scene/{}", scene.id),
            scene.title.clone(),
            scene.description.clone(),
            Pos2::new(right, top + 130. * row as f32),
            Content::SceneWriting(i),
        );
        row += 1;
    }
    let mut counts = BTreeMap::new();
    let mut lanes: Vec<Vec<f32>> = Vec::new();
    for (index, link) in project.story_links.iter().enumerate() {
        let (Some(&(from, at)), Some(&(to, _))) = (
            concepts.get(link.from.as_str()),
            concepts.get(link.to.as_str()),
        ) else {
            continue;
        };
        let ordinal = counts.entry((&link.from, &link.to)).or_insert(0);
        let key = format!("relationship/{}/{}/{}", link.from, link.to, *ordinal);
        *ordinal += 1;
        let lane = lanes
            .iter()
            .position(|ys| ys.iter().all(|y| (at.y - y).abs() * ROW_SCALE >= 192.))
            .unwrap_or(lanes.len());
        if lane == lanes.len() {
            lanes.push(Vec::new());
        }
        lanes[lane].push(at.y);
        let pos = Pos2::new(right + 282. + lane as f32 * 264., at.y);
        let mut text = format!("{} → {}", from, to);
        for part in [&link.note, &link.source] {
            if !part.is_empty() {
                text.push_str("\n\n");
                text.push_str(part);
            }
        }
        write(
            key,
            link.relation.clone(),
            text,
            pos,
            Content::Relationship(index),
        );
    }
    cards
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
        let cards = story_cards(self.p());
        let mut fit = false;
        let mut add = false;
        ui.horizontal_wrapped(|ui| {
            add = ui.button("Add note").clicked();
            ui.menu_button("Writing", |ui| {
                egui::ScrollArea::vertical()
                    .max_height(320.)
                    .show(ui, |ui| {
                        for c in cards.iter().filter(|c| c.content != Content::Concept) {
                            let caption = if matches!(c.content, Content::Relationship(_)) {
                                format!(
                                    "{} · {}",
                                    c.title,
                                    c.detail.lines().next().unwrap_or_default()
                                )
                            } else {
                                c.title.clone()
                            };
                            if ui.button(caption).clicked() {
                                self.ui.story.canvas.center_card = Some(c.id.clone());
                                self.ui.story.canvas.recenter = true;
                                ui.close_menu();
                            }
                        }
                    });
            });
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
            let bounds = cards.iter().fold(Rect::NOTHING, |r, c| r.union(c.bounds()));
            view.zoom = ((rect.width() - 24.) / bounds.width())
                .min((height - 24.) / bounds.height())
                .clamp(0.0001, 1.25);
            view.pan = rect.size() * 0.5 - bounds.center().to_vec2() * view.zoom;
        }
        if view.recenter {
            let target = view.center_card.take();
            if let Some(c) = cards
                .iter()
                .find(|c| c.id == target.as_ref().unwrap_or(&self.ui.story.focus).as_str())
            {
                let available = (rect.size() - Vec2::splat(10.)).max(Vec2::splat(1.));
                view.zoom = (available.x / c.size().x)
                    .min(available.y / c.size().y)
                    .clamp(0.035, 1.15);
                view.pan = rect.size() * 0.5 - (c.bounds().center().to_vec2()) * view.zoom;
            }
            view.recenter = false;
        }
        let pinch = canvas::zoom_canvas(ui, rect, &mut view.pan, &mut view.zoom, 0.0001, 2.);
        if !pinch && response.dragged() {
            view.pan += response.drag_delta();
        }
        let zoom = view.zoom;
        let origin = rect.min + view.pan;
        if add {
            self.checkpoint();
            let at = production_pos(((rect.center() - origin) / zoom).to_pos2());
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
                    origin + (c.bounds().center().to_vec2()) * zoom,
                )
            })
            .collect();
        let line = |from: &str, to: &str, color| {
            if let (Some(&a), Some(&b)) = (positions.get(from), positions.get(to)) {
                if Rect::from_two_pos(a, b).expand(2.).intersects(rect) {
                    painter.line_segment([a, b], Stroke::new(1.2_f32, color));
                }
            }
        };
        for c in &cards {
            if let Content::Relationship(i) = c.content {
                let link = &self.p().story_links[i];
                line(&link.from, &c.id, interface::MUTED);
                line(&c.id, &link.to, interface::MUTED);
            }
        }
        let free_text: HashSet<_> = cards
            .iter()
            .filter(|c| c.content == Content::FreeText)
            .map(|c| c.id.as_str())
            .collect();
        for (from, to) in &self.p().edges {
            if free_text.contains(from.as_str()) || free_text.contains(to.as_str()) {
                line(from, to, interface::MUTED);
            }
        }
        for note in &self.p().story_canvas.notes {
            if let Some(concept) = &note.concept_id {
                line(&note.id, concept, interface::BLUE);
            }
        }
        for c in &cards {
            let card = Rect::from_min_size(
                origin + display_pos(c.pos).to_vec2() * zoom,
                c.size() * zoom,
            );
            if !rect.intersects(card) {
                continue;
            }
            let selected = if c.content != Content::Concept {
                self.ui.story.canvas.note.as_ref() == Some(&c.id)
            } else {
                self.ui.story.focus == c.id
            };
            let r = ui.interact(
                card.intersect(rect),
                ui.id().with(("story-card", &c.id)),
                if matches!(
                    c.content,
                    Content::Concept | Content::Note | Content::FreeText
                ) {
                    egui::Sense::click_and_drag()
                } else {
                    egui::Sense::click()
                },
            );
            painter.rect_filled(
                card,
                12. * zoom,
                if c.content != Content::Concept {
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
            if card.width() >= 20. {
                if let Some(path) = c
                    .image
                    .as_ref()
                    .and_then(|id| self.p().assets.iter().find(|a| &a.id == id))
                    .and_then(Asset::preview_path)
                {
                    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(card));
                    child.set_clip_rect(rect.intersect(card));
                    let frame = Rect::from_min_max(card.min + Vec2::new(0., 34.) * zoom, card.max);
                    interface::paint_canvas_image(&child, &path.to_string_lossy(), frame);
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
                    if c.content != Content::Concept && y > 12. {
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
            }
            r.clone().on_hover_text(&c.title);
            if !pinch && r.clicked() {
                if c.content != Content::Concept {
                    self.checkpoint();
                    self.ui.story.canvas.note = Some(c.id.clone());
                } else {
                    self.open_concept_editor(&c.id);
                    self.ui.story.canvas.recenter = true;
                    self.ui.story.canvas.note = None;
                }
            }
            if !pinch && r.drag_started() {
                self.checkpoint();
            }
            if !pinch && r.dragged() {
                let pos = production_pos(display_pos(c.pos) + r.drag_delta() / zoom);
                match c.content {
                    Content::Note => {
                        if let Some(n) = self
                            .pm()
                            .story_canvas
                            .notes
                            .iter_mut()
                            .find(|n| n.id == c.id)
                        {
                            (n.x, n.y) = (pos.x, pos.y);
                        }
                    }
                    Content::Concept | Content::FreeText => {
                        if let Some(n) = self.pm().nodes.iter_mut().find(|n| n.id == c.id) {
                            (n.x, n.y) = (pos.x, pos.y);
                        }
                        self.pm().story_canvas.positions.remove(&c.id);
                    }
                    _ => {}
                }
            }
        }
        if let Some(card) = cards.iter().find(|c| {
            self.ui.story.canvas.note.as_ref() == Some(&c.id) && c.content != Content::Note
        }) {
            let mut open = true;
            egui::Window::new(&card.title)
                .id(ui.id().with("story-writing"))
                .open(&mut open)
                .default_width(340.)
                .show(ui.ctx(), |ui| {
                    let project = self.pm();
                    match card.content {
                        Content::ProjectWriting => {
                            ui.add(interface::text_area(&mut project.notes).desired_rows(8));
                        }
                        Content::SceneWriting(i) => {
                            ui.add(
                                interface::text_area(&mut project.scenes[i].description)
                                    .desired_rows(8),
                            );
                        }
                        Content::Relationship(i) => {
                            let link = &mut project.story_links[i];
                            ui.label(card.detail.lines().next().unwrap_or_default());
                            ui.label(&link.relation);
                            ui.add(
                                interface::text_area(&mut link.note)
                                    .hint_text("Relationship note")
                                    .desired_rows(4),
                            );
                            ui.add(interface::line_edit(&mut link.source).hint_text("Source"));
                        }
                        Content::FreeText => {
                            if let Some(n) = project.nodes.iter_mut().find(|n| n.id == card.id) {
                                ui.add(interface::line_edit(&mut n.title));
                                ui.add(interface::text_area(&mut n.prompt).desired_rows(6));
                            }
                        }
                        _ => {}
                    }
                });
            if !open {
                self.ui.story.canvas.note = None;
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
                    let choices: Vec<_> = cards
                        .iter()
                        .filter(|c| c.content == Content::Concept)
                        .collect();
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
    fn writing_cards_read_the_native_records_and_preserve_production_positions() {
        let mut p = Project::new("Commission");
        let a = p.add_concept(ConceptKind::Character);
        let b = p.add_concept(ConceptKind::Character);
        let note = p.add_node(Kind::Text);
        let n = p.nodes.iter_mut().find(|n| n.id == note).unwrap();
        n.prompt = "Hear the waves".into();
        n.y = 82400.;
        p.notes = "A choice".into();
        p.story_links.push(storyworld::StoryLink {
            from: a,
            to: b,
            relation: "commissions".into(),
            note: "At the quay".into(),
            source: "Letter 4".into(),
        });
        let cards = story_cards(&p);
        assert!(cards
            .iter()
            .any(|c| c.content == Content::ProjectWriting && c.detail == "A choice"));
        assert!(cards.iter().any(|c| c.content == Content::Relationship(0)
            && c.detail.contains("At the quay")
            && c.detail.contains("Letter 4")));
        let free = cards
            .iter()
            .find(|c| c.content == Content::FreeText)
            .unwrap();
        assert_eq!(free.detail, "Hear the waves");
        assert_eq!(production_pos(free.bounds().min), free.pos);
        let bounds = Rect::from_min_size(display_pos(Pos2::new(40., 160.)), Vec2::new(294., 210.));
        assert!(bounds.top() - 210. >= 60.);
        let moved = production_pos(display_pos(free.pos) + Vec2::new(12., 18.));
        assert_eq!(moved, free.pos + Vec2::new(12., 10.));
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
