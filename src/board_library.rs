use super::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default, Clone, Serialize, Deserialize)]
pub struct BoardLibrary {
    #[serde(default)]
    pub boards: Vec<Board>,
    #[serde(default)]
    pub concept: Option<String>,
    #[serde(default)]
    pub episodes: BTreeMap<String, EpisodeBoards>,
}

#[derive(Default, Clone, Serialize, Deserialize)]
pub struct EpisodeBoards {
    pub boards: Vec<String>,
    pub active: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Board {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub revision: Option<u64>,
    pub groups: Vec<Group>,
    pub cards: Vec<BoardCard>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Group {
    pub id: String,
    pub name: String,
    pub xy: [f32; 2],
    pub size: [f32; 2],
    #[serde(default)]
    pub inputs: Vec<String>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct BoardCard {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub xy: [f32; 2],
    #[serde(default)]
    pub scene: Option<String>,
    #[serde(default)]
    pub inputs: Vec<String>,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub selected_asset: Option<String>,
    #[serde(default)]
    pub local_asset: Option<String>,
    #[serde(default)]
    pub local_concept: Option<String>,
    #[serde(default)]
    pub local_shot: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub runs: Vec<crate::studio_node::NodeRun>,
}

impl BoardLibrary {
    pub fn is_empty(&self) -> bool {
        self.boards.is_empty() && self.concept.is_none() && self.episodes.is_empty()
    }

    pub(super) fn select(&mut self, episode: Option<&str>, id: Option<String>) {
        if let Some(episode) = episode {
            let slot = self.episodes.entry(episode.into()).or_default();
            if let Some(id) = &id {
                if !slot.boards.contains(id) {
                    slot.boards.push(id.clone());
                }
            }
            slot.active = id;
        } else {
            self.concept = id;
        }
    }

    pub fn install(&mut self, mut board: Board) -> Result<(), String> {
        board.validate()?;
        if let Some(old) = self.boards.iter_mut().find(|b| b.id == board.id) {
            if matches!((old.revision, board.revision), (Some(a), Some(b)) if b<a) {
                return Err("This snapshot predates the loaded canvas.".into());
            }
            for c in &mut board.cards {
                if let Some(before) = old.cards.iter().find(|b| b.id == c.id) {
                    if !before.runs.is_empty() {
                        c.runs.clone_from(&before.runs);
                    }
                    if c.local_shot.is_none() {
                        c.local_shot.clone_from(&before.local_shot);
                    }
                    if c.local_concept.is_none() {
                        c.local_concept.clone_from(&before.local_concept);
                    }
                    if c.local_asset.is_none() && c.selected_asset == before.selected_asset {
                        c.local_asset.clone_from(&before.local_asset);
                    }
                }
            }
            *old = board;
        } else {
            self.boards.push(board);
        }
        Ok(())
    }

    pub fn validate(&self) -> Result<(), String> {
        let mut ids = BTreeSet::new();
        for b in &self.boards {
            b.validate()?;
            if !ids.insert(&b.id) {
                return Err("Duplicate canvas ID.".into());
            }
        }
        if self.concept.as_ref().is_some_and(|id| !ids.contains(id))
            || self.episodes.iter().any(|(e, set)| {
                e.trim().is_empty()
                    || set.boards.iter().collect::<BTreeSet<_>>().len() != set.boards.len()
                    || set.boards.iter().any(|id| !ids.contains(id))
                    || set
                        .active
                        .as_ref()
                        .is_some_and(|id| !set.boards.contains(id))
            })
        {
            return Err("A canvas assignment is invalid.".into());
        }
        Ok(())
    }
}

impl Board {
    fn validate(&self) -> Result<(), String> {
        if uuid::Uuid::parse_str(&self.id).is_err() || self.title.trim().is_empty() {
            return Err("A canvas needs a Studio ID and title.".into());
        }
        let mut ids = BTreeSet::new();
        for g in &self.groups {
            if g.id.is_empty()
                || !ids.insert(&g.id)
                || !g.xy.iter().all(|v| v.is_finite())
                || !g.size.iter().all(|v| v.is_finite() && *v > 0.)
            {
                return Err("Invalid scene geometry or ID.".into());
            }
        }
        for c in &self.cards {
            if c.id.is_empty()
                || !ids.insert(&c.id)
                || !c.xy.iter().all(|v| v.is_finite())
                || c.scene
                    .as_ref()
                    .is_some_and(|id| !self.groups.iter().any(|g| &g.id == id))
            {
                return Err("Invalid canvas card or scene binding.".into());
            }
        }
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct BoardUi {
    project: String,
    episode: String,
    pub(super) drawer_open: bool,
    fit_board: bool,
    focus_group: Option<String>,
    new_episode: String,
    source: String,
    view_key: String,
    pub(super) focus_shot: Option<String>,
    selected: Option<String>,
    pan: Vec2,
    zoom: f32,
    load: Option<std::sync::mpsc::Receiver<Result<Board, String>>>,
    loading_for: Option<String>,
    status: String,
}

impl BoardUi {
    pub(super) fn open_episode(&mut self, project: &str, episode: Option<&str>) {
        if self.project != project {
            *self = Self {
                project: project.into(),
                ..Default::default()
            };
        }
        if let Some(episode) = episode {
            self.episode = episode.to_owned();
        }
    }
}

fn source_id(input: &str) -> Option<String> {
    let input = input.trim();
    if let Ok(id) = uuid::Uuid::parse_str(input) {
        return Some(id.to_string());
    }
    let url = reqwest::Url::parse(input).ok()?;
    if url.scheme() != "https"
        || url.host_str() != Some("bfl-studio.preview.bfl.ai")
        || url.path().trim_end_matches('/') != "/canvas"
    {
        return None;
    }
    url.query_pairs()
        .find(|(k, _)| k == "project")
        .and_then(|(_, v)| uuid::Uuid::parse_str(&v).ok())
        .map(|v| v.to_string())
}

impl App {
    pub(super) fn active_board(&mut self, storyboard: bool) -> Option<String> {
        if self.ui.boards.project != self.p().id {
            self.ui.boards = BoardUi {
                project: self.p().id.clone(),
                ..Default::default()
            };
        }
        let result = self
            .ui
            .boards
            .load
            .as_ref()
            .and_then(|rx| match rx.try_recv() {
                Ok(v) => Some(v),
                Err(std::sync::mpsc::TryRecvError::Empty) => None,
                Err(_) => Some(Err("Canvas loader stopped.".into())),
            });
        if let Some(result) = result {
            self.ui.boards.load = None;
            let target = self.ui.boards.loading_for.take();
            match result.and_then(|board| {
                let id = board.id.clone();
                self.pm().board_library.install(board)?;
                Ok(id)
            }) {
                Ok(id) => {
                    self.pm().board_library.select(target.as_deref(), Some(id));
                    self.ui.boards.status.clear();
                    self.ui.boards.view_key.clear();
                }
                Err(e) => self.ui.boards.status = e,
            }
        }
        if !storyboard {
            return self.p().board_library.concept.clone();
        }
        if self.ui.boards.episode.is_empty() {
            self.ui.boards.episode = if !self.collection.is_empty() {
                self.collection.clone()
            } else {
                self.p()
                    .board_library
                    .episodes
                    .keys()
                    .next()
                    .cloned()
                    .or_else(|| self.p().scenes.first().map(|s| s.collection.clone()))
                    .unwrap_or_else(|| "Storyboard".into())
            };
        }
        self.p()
            .board_library
            .episodes
            .get(&self.ui.boards.episode)
            .and_then(|slot| slot.active.clone())
    }

    pub(super) fn graph_drawer(&mut self, ui: &mut egui::Ui, storyboard: bool) {
        self.active_board(storyboard);
        ui.horizontal(|ui| {
            ui.heading(if storyboard {
                "Storyboard canvases"
            } else {
                "Concept canvas"
            });
        });
        if let Some(id) = self.board_picker(ui, storyboard) {
            if let Some(board) = self.p().board_library.boards.iter().find(|b| b.id == id) {
                let source = board.source.clone();
                let groups: Vec<_> = board
                    .groups
                    .iter()
                    .map(|g| (g.id.clone(), g.name.clone()))
                    .collect();
                ui.separator();
                if ui.button("Fit canvas").clicked() {
                    self.ui.boards.fit_board = true;
                }
                for (id, name) in groups {
                    if ui.button(name).clicked() {
                        self.ui.boards.focus_group = Some(id);
                    }
                }
                ui.weak(source);
            }
        }
        if ui.button("Hide drawer").clicked() {
            self.ui.boards.drawer_open = false;
        }
    }

    pub(super) fn board_picker(&mut self, ui: &mut egui::Ui, storyboard: bool) -> Option<String> {
        if storyboard {
            let mut episodes: BTreeSet<String> = self
                .p()
                .scenes
                .iter()
                .map(|s| s.collection.clone())
                .filter(|s| !s.is_empty())
                .chain(self.p().board_library.episodes.keys().cloned())
                .collect();
            if !self.ui.boards.episode.is_empty() {
                episodes.insert(self.ui.boards.episode.clone());
            }
            if episodes.is_empty() {
                episodes.insert("Storyboard".into());
            }
            if self.ui.boards.episode.is_empty() {
                self.ui.boards.episode = if episodes.contains(&self.collection) {
                    self.collection.clone()
                } else {
                    episodes.first().unwrap().clone()
                };
            }
            ui.horizontal_wrapped(|ui| {
                ui.label("Episode");
                egui::ComboBox::from_id_salt("storyboard-episode")
                    .selected_text(&self.ui.boards.episode)
                    .show_ui(ui, |ui| {
                        for e in episodes {
                            ui.selectable_value(&mut self.ui.boards.episode, e.clone(), e);
                        }
                        ui.separator();
                        ui.add(
                            interface::line_edit(&mut self.ui.boards.new_episode)
                                .hint_text("New episode"),
                        );
                        if ui
                            .add_enabled(
                                !self.ui.boards.new_episode.trim().is_empty(),
                                egui::Button::new("Add episode"),
                            )
                            .clicked()
                        {
                            let name = self.ui.boards.new_episode.trim().to_owned();
                            self.pm()
                                .board_library
                                .episodes
                                .entry(name.clone())
                                .or_default();
                            self.ui.boards.episode = name;
                            self.ui.boards.new_episode.clear();
                            ui.close_menu();
                        }
                    });
            });
        }
        let episode = storyboard.then(|| self.ui.boards.episode.clone());
        let library = &self.p().board_library;
        let mut selected = if let Some(e) = episode.as_ref() {
            library.episodes.get(e).and_then(|s| s.active.clone())
        } else {
            library.concept.clone()
        };
        let previous = selected.clone();
        let names: Vec<_> = library
            .boards
            .iter()
            .map(|b| (b.id.clone(), b.title.clone()))
            .collect();
        let assigned: Vec<_> = episode
            .as_ref()
            .and_then(|e| library.episodes.get(e))
            .map(|s| s.boards.clone())
            .unwrap_or_default();
        ui.horizontal_wrapped(|ui| {
            let fallback = if storyboard {
                "Choose a canvas"
            } else {
                "Native story graph"
            };
            let title = names
                .iter()
                .find(|(id, _)| Some(id) == selected.as_ref())
                .map(|(_, n)| n.as_str())
                .unwrap_or(fallback);
            egui::ComboBox::from_id_salt(("canvas-choice", storyboard))
                .selected_text(title)
                .truncate()
                .show_ui(ui, |ui| {
                    if !storyboard {
                        ui.selectable_value(&mut selected, None, "Native story graph");
                    }
                    for (id, name) in &names {
                        if !storyboard || assigned.contains(id) {
                            ui.selectable_value(&mut selected, Some(id.clone()), name);
                        }
                    }
                    if storyboard {
                        ui.separator();
                        ui.weak("Link a canvas to this episode");
                        for (id, name) in &names {
                            if !assigned.contains(id) && ui.button(name).clicked() {
                                selected = Some(id.clone());
                                ui.close_menu();
                            }
                        }
                    }
                });
            ui.menu_button("Load canvas", |ui| {
                if let Some(id) = selected.as_ref() {
                    if ui
                        .add_enabled(
                            self.ui.boards.load.is_none(),
                            egui::Button::new("Refresh from Studio"),
                        )
                        .clicked()
                    {
                        self.start_board_load(id.clone(), false, episode.clone());
                        ui.close_menu();
                    }
                    if let Some(episode) = &episode {
                        if ui.button("Unlink from this episode").clicked() {
                            self.checkpoint();
                            if let Some(slot) = self.pm().board_library.episodes.get_mut(episode) {
                                slot.boards.retain(|key| key != id);
                                selected = slot.boards.last().cloned();
                            }
                            ui.close_menu();
                        }
                    }
                    ui.separator();
                }
                ui.add(
                    interface::line_edit(&mut self.ui.boards.source)
                        .hint_text("Studio canvas URL or ID"),
                );
                let remote = source_id(&self.ui.boards.source);
                let busy = self.ui.boards.load.is_some();
                if ui
                    .add_enabled(
                        !busy && remote.is_some(),
                        egui::Button::new("Load from Studio"),
                    )
                    .clicked()
                {
                    self.start_board_load(remote.unwrap(), false, episode.clone());
                    ui.close_menu();
                }
                if ui
                    .add_enabled(!busy, egui::Button::new("Open saved canvas JSON…"))
                    .clicked()
                {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("Canvas JSON", &["json"])
                        .pick_file()
                    {
                        self.start_board_load(
                            path.to_string_lossy().into_owned(),
                            true,
                            episode.clone(),
                        );
                    }
                    ui.close_menu();
                }
            });
        });
        if previous != selected {
            self.pm()
                .board_library
                .select(episode.as_deref(), selected.clone());
        }
        if self.ui.boards.load.is_some() {
            ui.label("Loading canvas…");
            ui.ctx().request_repaint_after(Duration::from_millis(150));
        }
        if !self.ui.boards.status.is_empty() {
            ui.label(&self.ui.boards.status);
        }
        selected
    }

    fn start_board_load(&mut self, source: String, file: bool, target: Option<String>) {
        let script = platform::resource("scripts/load-studio-board.mjs");
        let server =
            std::env::var("STORYCRAFT_CANVAS_SERVER").unwrap_or_else(|_| "bfl-studio".into());
        let cached = self
            .p()
            .board_library
            .boards
            .iter()
            .find(|b| b.id == source)
            .cloned();
        let (tx, rx) = std::sync::mpsc::channel();
        self.ui.boards.load = Some(rx);
        self.ui.boards.loading_for = target;
        self.ui.boards.status.clear();
        std::thread::spawn(move || {
            let result = (|| {
                use std::io::Write;
                use std::process::{Command, Stdio};
                let mut child = Command::new("node")
                    .arg(script)
                    .arg(if file { "file" } else { "studio" })
                    .arg(source)
                    .arg(server)
                    .stdin(Stdio::piped())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped())
                    .spawn()
                    .map_err(|e| e.to_string())?;
                let mut stdin = child.stdin.take().unwrap();
                serde_json::to_writer(&mut stdin, &cached).map_err(|e| e.to_string())?;
                stdin.flush().map_err(|e| e.to_string())?;
                drop(stdin);
                let out = child.wait_with_output().map_err(|e| e.to_string())?;
                if !out.status.success() {
                    return Err(String::from_utf8_lossy(&out.stderr)
                        .trim()
                        .chars()
                        .take(360)
                        .collect());
                }
                serde_json::from_slice(&out.stdout).map_err(|e| format!("Invalid canvas: {e}"))
            })();
            let _ = tx.send(result);
        });
    }
}

fn preview_path(project: &Project, card: &BoardCard) -> Option<std::path::PathBuf> {
    let asset = card
        .local_asset
        .as_deref()
        .and_then(|id| project.assets.iter().find(|a| a.id == id))
        .or_else(|| {
            card.selected_asset.as_deref().and_then(|id| {
                project
                    .assets
                    .iter()
                    .find(|a| a.remote_asset_id.as_deref() == Some(id))
            })
        });
    if let Some(asset) = asset {
        return asset.preview_path();
    }
    if card.selected_asset.is_some() {
        return None;
    }
    let id = card
        .local_shot
        .as_deref()
        .and_then(|id| project.shots.iter().find(|s| s.id == id))
        .and_then(|s| {
            s.video_asset
                .as_ref()
                .or(s.anchor_asset.as_ref())
                .or(s.asset.as_ref())
        })
        .or_else(|| {
            card.local_concept
                .as_deref()
                .and_then(|id| project.nodes.iter().find(|n| n.id == id))
                .and_then(|n| n.asset.as_ref())
        })?;
    project.assets.iter().find(|a| &a.id == id)?.preview_path()
}

fn fit(view: &mut BoardUi, screen: Rect, bounds: Rect) {
    if bounds.is_positive() && screen.is_positive() {
        let space = (screen.size() - Vec2::splat(24.)).max(Vec2::splat(1.));
        view.zoom = (space.x / bounds.width())
            .min(space.y / bounds.height())
            .clamp(0.0001, 1.25);
        view.pan = screen.size() * 0.5 - bounds.center().to_vec2() * view.zoom;
    }
}

impl App {
    pub(super) fn viewing_studio_concepts(&self) -> bool {
        self.page == Page::Canvas
            && self.design.view == design_library::DesignView::Library
            && self.ui.story.graph
            && self.p().board_library.concept.is_some()
    }

    pub(super) fn production_card_inspector(&mut self, ui: &mut egui::Ui) {
        let state = &self.ui.boards;
        let lib = &self.p().board_library;
        let board = if self.viewing_studio_concepts() {
            lib.concept.as_ref()
        } else {
            lib.episodes
                .get(&state.episode)
                .and_then(|e| e.active.as_ref())
        };
        let selection = board
            .filter(|id| *id == &state.view_key)
            .and_then(|id| lib.boards.iter().find(|b| &b.id == id))
            .and_then(|b| {
                b.cards
                    .iter()
                    .find(|c| Some(&c.id) == state.selected.as_ref())
                    .map(|c| (b.id.clone(), c.clone()))
            });
        if let Some((board, card)) = selection {
            egui::ScrollArea::vertical()
                .id_salt(("studio-node", &board, &card.id))
                .show(ui, |ui| self.studio_node_inspector(ui, &board, &card));
        } else {
            ui.label("Select a canvas node to inspect its settings and outputs.");
        }
    }

    pub(super) fn draw_imported_board(&mut self, ui: &mut egui::Ui, id: &str) {
        let project = &self.w.projects[self.w.active];
        let Some(board) = project.board_library.boards.iter().find(|b| b.id == id) else {
            return;
        };
        let view = &mut self.ui.boards;
        let new_board = view.view_key != id;
        if new_board {
            view.view_key = id.into();
            view.selected = None;
            view.zoom = 1.;
            view.pan = Vec2::ZERO;
        }
        let geometry: BTreeMap<_, _> = board
            .cards
            .iter()
            .map(|c| {
                let path = preview_path(project, c);
                let height = path
                    .as_ref()
                    .map(|path| interface::canvas_image_size(ui.ctx(), path, 294.).y)
                    .unwrap_or(if c.text.is_empty() { 42. } else { 140. });
                let rect =
                    Rect::from_min_size(Pos2::new(c.xy[0], c.xy[1]), Vec2::new(294., height + 34.));
                (c.id.as_str(), (rect, path))
            })
            .collect();
        let groups: Vec<_> = board
            .groups
            .iter()
            .map(|g| {
                let frame = Rect::from_min_size(
                    Pos2::new(g.xy[0], g.xy[1]),
                    Vec2::new(g.size[0], g.size[1]),
                );
                (g, frame)
            })
            .collect();
        let bounds = geometry
            .values()
            .fold(Rect::NOTHING, |r, (c, _)| r.union(*c));
        let bounds = groups.iter().fold(bounds, |r, (_, g)| r.union(*g));
        let mut focus = if new_board {
            groups.first().map(|(_, r)| *r).or(Some(bounds))
        } else {
            None
        };
        if let Some(shot) = view.focus_shot.take() {
            if let Some(c) = board
                .cards
                .iter()
                .find(|c| c.local_shot.as_ref() == Some(&shot))
            {
                view.selected = Some(c.id.clone());
                focus = Some(geometry[c.id.as_str()].0.expand(100.));
                self.show_inspector = Some(true);
                self.ui.shot_media = if c.kind == "image" {
                    interface::ShotMedia::Image
                } else {
                    interface::ShotMedia::Video
                };
            }
        }
        if std::mem::take(&mut view.fit_board) {
            focus = Some(bounds);
        }
        if let Some(group) = view.focus_group.take() {
            focus = groups.iter().find(|(g, _)| g.id == group).map(|(_, r)| *r);
        }
        let (screen, response) = ui.allocate_exact_size(
            ui.available_size().max(Vec2::ZERO),
            egui::Sense::click_and_drag(),
        );
        if let Some(bounds) = focus {
            fit(view, screen, bounds);
        }
        let pinch = canvas::zoom_canvas(ui, screen, &mut view.pan, &mut view.zoom, 0.0001, 2.);
        if !pinch && response.dragged() {
            view.pan += response.drag_delta();
        }
        let zoom = view.zoom;
        let origin = screen.min + view.pan;
        let transform =
            |r: Rect| Rect::from_min_size(origin + r.min.to_vec2() * zoom, r.size() * zoom);
        let painter = ui.painter_at(screen);
        for (g, frame) in &groups {
            let frame = transform(*frame);
            if !frame.intersects(screen) {
                continue;
            }
            painter.rect_filled(frame, 8. * zoom, interface::PANEL);
            painter.rect_stroke(
                frame,
                8. * zoom,
                Stroke::new(1_f32, interface::BORDER),
                egui::StrokeKind::Inside,
            );
            painter.text(
                frame.min + Vec2::splat(12.) * zoom,
                egui::Align2::LEFT_TOP,
                &g.name,
                egui::FontId::proportional(20. * zoom),
                interface::TEXT,
            );
        }
        let endpoints: BTreeMap<_, _> = groups
            .iter()
            .map(|(g, r)| (g.id.as_str(), *r))
            .chain(geometry.iter().map(|(id, (r, _))| (*id, *r)))
            .collect();
        let links = board
            .groups
            .iter()
            .map(|g| (&g.id, &g.inputs))
            .chain(board.cards.iter().map(|c| (&c.id, &c.inputs)));
        for (target, inputs) in links {
            let dest = transform(endpoints[target.as_str()]).left_center();
            for input in inputs {
                if let Some(from) = endpoints.get(input.as_str()) {
                    painter.line_segment(
                        [transform(*from).right_center(), dest],
                        Stroke::new(1_f32, interface::MUTED),
                    );
                }
            }
        }

        for c in &board.cards {
            let (rect, path) = &geometry[c.id.as_str()];
            let frame = transform(*rect);
            if !screen.intersects(frame) {
                continue;
            }
            let click = ui.interact(
                frame.intersect(screen),
                ui.id().with((id, &c.id)),
                egui::Sense::click(),
            );
            let selected = view.selected.as_ref() == Some(&c.id);
            interface::paint_canvas_card(&painter, frame, zoom, selected, interface::CARD);
            let clipped = painter.with_clip_rect(screen.intersect(frame));
            let font = |size: f32| egui::FontId::proportional(size * zoom);
            crate::canvas_media::paint_kind(
                &clipped,
                frame.min + Vec2::new(16., 17.) * zoom,
                &c.kind,
                zoom,
            );
            clipped.text(
                frame.min + Vec2::new(32., 8.) * zoom,
                egui::Align2::LEFT_TOP,
                &c.name,
                font(15.),
                interface::TEXT,
            );
            let media = Rect::from_min_max(frame.min + Vec2::new(0., 34. * zoom), frame.max);
            if let Some(path) = path {
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(media));
                child.set_clip_rect(media.intersect(screen));
                interface::paint_canvas_image(&child, &path.to_string_lossy(), media);
            } else {
                let label = if c.text.is_empty() {
                    c.kind.as_str()
                } else {
                    c.text.as_str()
                };
                let galley = clipped.layout(
                    label.chars().take(650).collect(),
                    font(13.),
                    interface::MUTED,
                    (frame.width() - 16. * zoom).max(1.),
                );
                clipped.galley(
                    media.min + Vec2::new(8., 2.) * zoom,
                    galley,
                    interface::MUTED,
                );
            }
            if !pinch && click.clicked() {
                view.selected = Some(c.id.clone());
                self.show_inspector = Some(true);
                if self.page == Page::Storyboard {
                    self.show_inspector = Some(true);
                    if c.local_shot.is_some() {
                        self.ui.shot_media = if c.kind == "image" {
                            interface::ShotMedia::Image
                        } else {
                            interface::ShotMedia::Video
                        };
                    }
                }
                if let Some(shot) = &c.local_shot {
                    self.selected_shot = Some(shot.clone());
                }
            }
            click.on_hover_text(format!("{} · {}", c.kind, c.name));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn board(id: &str) -> Board {
        serde_json::from_value(serde_json::json!({"id":id,"title":"Test","revision":2,"groups":[],"cards":[{"id":"a","name":"Actor","kind":"image","xy":[100,40],"selected_asset":"first","local_asset":"file","local_shot":"shot"}]})).unwrap()
    }
    #[test]
    fn projects_keep_independent_concept_and_episode_assignments() {
        let mut project = Project::new("Series");
        let a = id();
        let b = id();
        for id in [&a, &b] {
            project.board_library.install(board(id)).unwrap();
        }
        for (episode, id) in [
            (None, &a),
            (Some("One"), &a),
            (Some("One"), &b),
            (Some("Two"), &a),
        ] {
            project.board_library.select(episode, Some(id.clone()));
        }
        let doc = serde_json::to_value(&project).unwrap();
        let project: Project = serde_json::from_value(doc).unwrap();
        project.validate().unwrap();
        let lib = &project.board_library;
        assert_eq!(lib.concept.as_ref(), Some(&a));
        assert_eq!(lib.episodes["One"].boards, [a.clone(), b.clone()]);
        assert_eq!(lib.episodes["One"].active.as_ref(), Some(&b));
        assert_eq!(lib.episodes["Two"].active.as_ref(), Some(&a));
    }
    #[test]
    fn refreshed_cards_keep_native_links_and_reject_old_revisions() {
        let mut lib = BoardLibrary::default();
        let mut b = board(&id());
        lib.install(b.clone()).unwrap();
        b.cards[0].local_asset = None;
        b.cards[0].local_shot = None;
        lib.install(b.clone()).unwrap();
        assert_eq!(lib.boards[0].cards[0].local_asset.as_deref(), Some("file"));
        b.revision = Some(3);
        b.cards[0].selected_asset = Some("other".into());
        lib.install(b.clone()).unwrap();
        assert!(lib.boards[0].cards[0].local_asset.is_none());
        assert_eq!(lib.boards[0].cards[0].local_shot.as_deref(), Some("shot"));
        b.revision = Some(2);
        assert!(lib.install(b).is_err());
        assert_eq!(lib.boards[0].revision, Some(3));
    }
}
