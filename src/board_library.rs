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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alias: Option<String>,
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
    pub(super) focus_node: Option<String>,
    selected: Option<String>,
    cached_outputs: BTreeMap<String, CachedOutput>,
    pan: Vec2,
    zoom: f32,
    load: Option<std::sync::mpsc::Receiver<Result<Board, String>>>,
    loading_for: Option<String>,
    status: String,
}

struct CachedOutput {
    checked: Instant,
    original: Option<(Kind, PathBuf)>,
    image: Option<PathBuf>,
}

impl BoardUi {
    pub(super) fn invalidate_media(&mut self, asset: &str) {
        self.cached_outputs.remove(asset);
    }

    fn card_image(
        &mut self,
        root: &std::path::Path,
        card: &BoardCard,
        asset: Option<&Asset>,
    ) -> Option<PathBuf> {
        asset.and_then(Asset::preview_path).or_else(|| {
            if !matches!(card.kind.as_str(), "image" | "sheet") {
                return None;
            }
            let cached = self.cached_output(root, card.selected_asset.as_deref()?);
            cached
                .original
                .as_ref()
                .filter(|(kind, _)| *kind == Kind::Image)
                .map(|(_, path)| path.clone())
                .or_else(|| cached.image.clone())
        })
    }

    fn cached_output(&mut self, root: &std::path::Path, remote: &str) -> &CachedOutput {
        if self
            .cached_outputs
            .get(remote)
            .is_none_or(|entry| entry.checked.elapsed() > Duration::from_secs(1))
        {
            let original = crate::canvas_media::graph_cached(root, remote, "original");
            let image = crate::canvas_media::graph_cached(root, remote, "preview")
                .and_then(|(kind, path)| (kind == Kind::Image).then_some(path));
            self.cached_outputs.insert(
                remote.into(),
                CachedOutput {
                    checked: Instant::now(),
                    original,
                    image,
                },
            );
        }
        &self.cached_outputs[remote]
    }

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
                let run_node = board.cards.iter()
                    .find(|card| Some(&card.id) == self.ui.boards.selected.as_ref()
                        && matches!(card.kind.as_str(), "image" | "sheet" | "video" | "tool"))
                    .or_else(|| board.cards.iter().find(|card| matches!(card.kind.as_str(), "image" | "sheet" | "video" | "tool")))
                    .map(|card| card.id.clone());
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
                if storyboard {
                    if let Some(node) = run_node {
                        if interface::control_button(ui, "Review entire canvas run…").clicked() {
                            self.ui.boards.focus_node = Some(node.clone());
                            self.review_canvas_rerun(&id, &node);
                        }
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

fn card_asset<'a>(project: &'a Project, card: &BoardCard) -> Option<&'a Asset> {
    if card.kind == "sheet" {
        let remote = card.selected_asset.as_deref()?;
        return crate::canvas_media::native_asset(project, remote, None)
            .filter(|a| a.kind == Kind::Image);
    }
    if let Some(remote) = card.selected_asset.as_deref() {
        return crate::canvas_media::native_asset(project, remote, card.local_asset.as_deref());
    }
    let linked = card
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
        });
    card.local_asset
        .iter()
        .chain(linked)
        .find_map(|id| project.assets.iter().find(|a| &a.id == id))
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
    pub(super) fn graph_video_active(&self, board: &str, node: &str) -> bool {
        self.ui.card_video.as_ref().is_some_and(|v| {
            v.project == self.p().id
                && matches!(&v.surface,
                interface::CardSurface::Graph { board: b, node: n } if b == board && n == node)
        })
    }

    pub(super) fn graph_board_visible(&self, board: &str) -> bool {
        let library = &self.p().board_library;
        (self.viewing_studio_concepts() && library.concept.as_deref() == Some(board))
            || (self.page == Page::Storyboard
                && self.ui.storyboard_view == interface::StoryboardView::ProductionCanvas
                && library
                    .episodes
                    .get(&self.ui.boards.episode)
                    .and_then(|slot| slot.active.as_deref())
                    == Some(board))
    }
    pub(super) fn viewing_studio_concepts(&self) -> bool {
        self.page == Page::Canvas
            && self.design.view == design_library::DesignView::Library
            && self.ui.story.graph
            && self.p().board_library.concept.is_some()
    }

    pub(super) fn selected_production_graph_shot(&self) -> Option<&str> {
        let state = &self.ui.boards;
        let library = &self.p().board_library;
        let active = library.episodes.get(&state.episode)?.active.as_deref()?;
        if state.project != self.p().id || state.view_key != active {
            return None;
        }
        let selected = state.selected.as_deref()?;
        library.boards.iter().find(|board| board.id == active)?
            .cards.iter().find(|card| card.id == selected)?.local_shot.as_deref()
    }

    pub(super) fn selected_canvas_card(&self) -> Option<(&str, &BoardCard)> {
        let state = &self.ui.boards;
        let lib = &self.p().board_library;
        if state.project != self.p().id { return None; }
        let board = if self.viewing_studio_concepts() {
            lib.concept.as_ref()
        } else {
            lib.episodes
                .get(&state.episode)
                .and_then(|e| e.active.as_ref())
        };
        board
            .filter(|id| *id == &state.view_key)
            .and_then(|id| lib.boards.iter().find(|b| &b.id == id))
            .and_then(|b| {
                b.cards
                    .iter()
                    .find(|c| Some(&c.id) == state.selected.as_ref())
                    .map(|c| (b.id.as_str(), c))
            })
    }

    pub(super) fn production_card_inspector(&mut self, ui: &mut egui::Ui) {
        let selection = self.selected_canvas_card().map(|(id, card)| (id.to_owned(), card.clone()));
        if let Some((board, card)) = selection {
            self.studio_node_inspector(ui, &board, &card);
        } else {
            ui.label("Select a canvas node to inspect its settings and outputs.");
        }
    }

    fn show_graph_card_details(&mut self) {
        if self.page == Page::Storyboard {
            self.open_production_details();
        } else {
            self.show_inspector = Some(true);
        }
    }

    pub(super) fn draw_imported_board(&mut self, ui: &mut egui::Ui, id: &str) {
        let project = &self.w.projects[self.w.active];
        let Some(board) = project.board_library.boards.iter().find(|b| b.id == id) else {
            return;
        };
        let mut show_details = false;
        let view = &mut self.ui.boards;
        let new_board = view.view_key != id;
        if new_board {
            view.cached_outputs.clear();
            view.view_key = id.into();
            view.selected = None;
            view.zoom = 1.;
            view.pan = Vec2::ZERO;
        }
        let geometry: BTreeMap<_, _> = board
            .cards
            .iter()
            .map(|c| {
                let asset = card_asset(project, c);
                let image = view.card_image(&self.root, c, asset);
                let height = if let Some(info) = asset
                    .and_then(|a| a.video_info.as_ref())
                    .filter(|info| info.width > 0 && info.height > 0)
                {
                    294. * info.height as f32 / info.width as f32
                } else if c.kind == "video" || asset.is_some_and(|a| a.kind == Kind::Video) {
                    294. * 9. / 16.
                } else if c.kind == "audio" {
                    54.
                } else {
                    image
                        .as_ref()
                        .map(|p| interface::canvas_image_size(ui.ctx(), p, 294.).y)
                        .unwrap_or(if c.text.is_empty() { 42. } else { 140. })
                };
                let rect =
                    Rect::from_min_size(Pos2::new(c.xy[0], c.xy[1]), Vec2::new(294., height + 34.));
                (c.id.as_str(), (rect, (asset, image)))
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
        if let Some(node) = view.focus_node.take() {
            if let Some((rect, _)) = geometry.get(node.as_str()) {
                view.selected = Some(node);
                focus = Some(rect.expand(100.));
                show_details = true;
            }
        }
        if let Some(shot) = view.focus_shot.take() {
            if let Some(c) = board
                .cards
                .iter()
                .find(|c| c.local_shot.as_ref() == Some(&shot))
            {
                view.selected = Some(c.id.clone());
                focus = Some(geometry[c.id.as_str()].0.expand(100.));
                show_details = true;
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

        let mut playback_visible = false;
        for c in &board.cards {
            let (rect, (asset, image)) = &geometry[c.id.as_str()];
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
            let remote = c.selected_asset.as_deref();
            let cache = remote.map(|asset| view.cached_output(&self.root, asset));
            let download = remote.filter(|id| {
                matches!(c.kind.as_str(), "image" | "sheet" | "audio" | "video")
                    && uuid::Uuid::parse_str(id).is_ok()
                    && asset.is_none_or(|a| !std::path::Path::new(&a.path).is_file())
                    && cache.is_none_or(|out| out.original.is_none())
                    && 34. * zoom >= 20.
            });
            let title_clip = frame.with_max_x(frame.max.x - if download.is_some() { 34. * zoom } else { 0. });
            crate::canvas_media::paint_kind(
                &clipped,
                frame.min + Vec2::new(16., 17.) * zoom,
                &c.kind,
                zoom,
            );
            clipped.with_clip_rect(screen.intersect(title_clip)).text(
                frame.min + Vec2::new(32., 8.) * zoom,
                egui::Align2::LEFT_TOP,
                &c.name,
                font(15.),
                interface::TEXT,
            );
            let media = Rect::from_min_max(frame.min + Vec2::new(0., 34. * zoom), frame.max);
            let is_video = c.kind == "video" || asset.is_some_and(|a| a.kind == Kind::Video);
            let is_audio = c.kind == "audio" || asset.is_some_and(|a| a.kind == Kind::Audio);
            let mut clicked_play = false;
            if (is_video || is_audio) && media.intersects(screen.intersect(ui.clip_rect())) {
                let kind = if is_audio { Kind::Audio } else { Kind::Video };
                let local =
                    asset.filter(|a| a.kind == kind && std::path::Path::new(&a.path).is_file());
                let original = local.map(|a| PathBuf::from(&a.path)).or_else(|| {
                    let (cached_kind, path) = cache?.original.as_ref()?;
                    (*cached_kind == kind).then(|| path.clone())
                });
                let target = original.as_ref().map(|_| interface::CardVideo {
                    project: project.id.clone(),
                    asset: remote
                        .or_else(|| local.map(|a| a.id.as_str()))
                        .unwrap_or_default()
                        .to_owned(),
                    surface: interface::CardSurface::Graph {
                        board: id.into(),
                        node: c.id.clone(),
                    },
                });
                let mut child = ui.new_child(
                    egui::UiBuilder::new()
                        .id_salt(("graph-media", id, &c.id))
                        .max_rect(media)
                        .layout(egui::Layout::top_down(egui::Align::Min)),
                );
                child.set_clip_rect(screen.intersect(media).intersect(ui.clip_rect()));
                if target.is_some() && self.ui.card_video == target {
                    playback_visible = true;
                    let path = original.as_ref().unwrap().to_string_lossy();
                    if is_audio {
                        self.preview
                            .show_inline_audio(&mut child, &path, media.size());
                    } else {
                        self.preview.show_inline_with_poster(
                            &mut child,
                            &path,
                            media.size(),
                            cache.and_then(|entry| entry.image.as_deref()),
                        );
                    }
                } else {
                    let poster = if is_audio {
                        None
                    } else {
                        local
                            .and_then(|a| crate::video_posters::for_asset(&child, a, media))
                            .or_else(|| cache.and_then(|entry| entry.image.clone()))
                            .or_else(|| {
                                crate::video_posters::for_video(ui.ctx(), original.as_deref()?)
                            })
                    };
                    if let Some(path) = poster {
                        crate::video_posters::paint(&child, media, &path);
                    } else if original.is_none() {
                        clipped.text(
                            media.center(),
                            egui::Align2::CENTER_CENTER,
                            if remote.is_some() { "Original in Studio" } else { "Media unavailable locally" },
                            font(12.),
                            interface::MUTED,
                        );
                    }
                    if let Some(target) = target {
                        let play = child.interact(
                            child.clip_rect(),
                            child.id().with("play"),
                            egui::Sense::click(),
                        );
                        let radius = (16. * zoom).min(media.height() * 0.4);
                        clipped.circle_filled(
                            media.center(),
                            radius,
                            Color32::from_black_alpha(180),
                        );
                        interface::paint_icon(
                            &clipped,
                            media.center(),
                            interface::Icon::Play,
                            interface::TEXT,
                            zoom,
                        );
                        clicked_play = !pinch && play.on_hover_text("Play in place").clicked();
                        if clicked_play {
                            self.preview.dismiss_inline();
                            self.ui.card_video = Some(target);
                            playback_visible = true;
                            ui.ctx().request_repaint();
                        }
                    }
                }
            } else if let Some(path) = image {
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
            let mut clicked_download = false;
            if let Some(asset_id) = download {
                let area = Rect::from_min_size(
                    frame.right_top() - Vec2::new(34. * zoom, 0.),
                    Vec2::splat(34. * zoom),
                );
                if screen.intersects(area) {
                    let transfer = &mut self.ui.canvas_media;
                    let running = transfer.downloading(asset_id);
                    let reconnect = transfer.needs_download_scope(asset_id);
                    let label = if running {
                        "Waiting for Studio media"
                    } else if transfer.busy() {
                        "Another Studio download is in progress"
                    } else {
                        "Download original"
                    };
                    let button = ui.interact(area.intersect(screen), click.id.with("download"), egui::Sense::click());
                    button.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, !transfer.busy(), label));
                    let color = if running || reconnect { interface::BLUE }
                        else if button.hovered() || button.has_focus() { interface::TEXT }
                        else { interface::MUTED };
                    if button.hovered() || button.has_focus() {
                        clipped.rect_filled(area.shrink(3. * zoom), 4, interface::ACTIVE);
                    }
                    interface::paint_icon(&clipped, area.center(), interface::Icon::Import, color, zoom);
                    if !pinch && button.on_hover_text(label).clicked() {
                        clicked_download = transfer.download(ui.ctx(), &self.root, asset_id);
                        if clicked_download {
                            self.notice = "Downloading the selected Studio output…".into();
                        }
                    }
                }
            }
            if !pinch && (click.clicked() || clicked_play || clicked_download) {
                if !clicked_play && self.ui.card_video.as_ref().is_some_and(|video|
                    matches!(&video.surface, interface::CardSurface::Graph { node, .. } if node != &c.id)) {
                    self.ui.card_video = None;
                    self.preview.dismiss_inline();
                }
                view.selected = Some(c.id.clone());
                show_details = true;
                if self.page == Page::Storyboard {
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
        if show_details {
            self.show_graph_card_details();
        }
        if !playback_visible
            && self
                .ui
                .card_video
                .as_ref()
                .is_some_and(|video| matches!(video.surface, interface::CardSurface::Graph { .. }))
        {
            self.close_card_video();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sheet_uses_its_exact_cached_image_even_when_the_card_has_a_local_portrait() {
        let dir = tempfile::tempdir().unwrap();
        let remote = uuid::Uuid::new_v4().to_string();
        let mut project = Project::new("Sheets");
        let portrait = dir.path().join("actor.png");
        std::fs::write(&portrait, b"portrait").unwrap();
        project.assets.push(Asset {
            id: "actor".into(),
            kind: Kind::Image,
            path: portrait.to_string_lossy().into_owned(),
            ..Default::default()
        });
        let card = BoardCard {
            kind: "sheet".into(),
            selected_asset: Some(remote.clone()),
            local_asset: Some("actor".into()),
            ..Default::default()
        };
        let server =
            std::env::var("STORYCRAFT_CANVAS_SERVER").unwrap_or_else(|_| "bfl-studio".into());
        let cache = dir.path().join("canvas-media").join(server).join(&remote);
        std::fs::create_dir_all(&cache).unwrap();
        for (mode, name) in [("preview", "preview.png"), ("original", "output.png")] {
            let path = cache.join(name);
            std::fs::write(&path, b"sheet").unwrap();
            std::fs::write(
                cache.join(format!("{mode}.json")),
                serde_json::json!({
                    "assetId":remote, "file":name, "kind":"image", "bytes":5
                })
                .to_string(),
            )
            .unwrap();
            let asset = card_asset(&project, &card);
            assert!(asset.is_none());
            assert_eq!(
                BoardUi::default().card_image(dir.path(), &card, asset),
                Some(path)
            );
        }
    }

    #[test]
    fn graph_video_poster_click_selects_the_node_and_plays_inside_it_until_culled() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("graph-video.mp4");
        assert!(std::process::Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=blue:s=64x96:r=24",
                "-t",
                "2",
                "-c:v",
                "mpeg4",
                "-threads",
                "1"
            ])
            .arg(&path)
            .status()
            .unwrap()
            .success());
        let ctx = egui::Context::default();
        let store = store::Store::open(&dir.path().join("workspace.sqlite")).unwrap();
        let mut app = App::with_context(&ctx, dir.path().into(), store, Workspace::default());
        let id = "test-board";
        app.page = Page::Storyboard;
        app.ui.storyboard_view = interface::StoryboardView::ProductionCanvas;
        app.ui.agent_open = true;
        let mut board = board(id);
        board.cards[0].kind = "video".into();
        app.pm().assets.push(Asset {
            id: "file".into(),
            kind: Kind::Video,
            path: path.to_string_lossy().into_owned(),
            remote_asset_id: Some("first".into()),
            ..Default::default()
        });
        app.pm().board_library.boards.push(board);
        app.ui.boards.view_key = id.into();
        app.ui.boards.zoom = 1.;
        let point = Pos2::new(190., 110.);
        let draw = |app: &mut App, events| {
            ctx.run(
                egui::RawInput {
                    events,
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(640., 640.))),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| app.draw_imported_board(ui, id));
                },
            )
        };
        draw(&mut app, vec![]);
        for pressed in [true, false] {
            draw(
                &mut app,
                vec![
                    egui::Event::PointerMoved(point),
                    egui::Event::PointerButton {
                        pos: point,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ],
            );
        }
        assert_eq!(app.ui.boards.selected.as_deref(), Some("a"));
        assert!(app.show_inspector == Some(true));
        assert!(app.ui.agent_open);
        assert!(
            app.ui.card_video.is_some(),
            "a click on the graph poster starts inline playback"
        );
        let start = Instant::now();
        loop {
            draw(&mut app, vec![]);
            if app
                .preview
                .position_for(path.to_str().unwrap())
                .is_some_and(|p| p > 0.1)
            {
                break;
            }
            assert!(
                start.elapsed() < Duration::from_secs(6),
                "graph playback did not advance"
            );
            std::thread::sleep(Duration::from_millis(16));
        }
        app.ui.boards.pan = Vec2::splat(2000.);
        draw(&mut app, vec![]);
        assert!(app.ui.card_video.is_none());
        assert!(app.preview.position_for(path.to_str().unwrap()).is_none());
    }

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
