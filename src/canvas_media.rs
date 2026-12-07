use super::*;
use interface::{paint_icon, Icon};
use std::{
    fs,
    io::{BufRead, BufReader},
    path::Path,
    process::{Command, Stdio},
};

pub(super) fn paint_kind(painter: &egui::Painter, center: Pos2, kind: &str, zoom: f32) {
    let (icon, color) = match kind {
        "image" => (Icon::Image, Color32::from_rgb(108, 181, 238)),
        "video" => (Icon::Board, Color32::from_rgb(238, 165, 103)),
        "audio" => (Icon::Audio, Color32::from_rgb(104, 201, 166)),
        "sheet" => (Icon::Concepts, Color32::from_rgb(173, 160, 232)),
        "tool" => (Icon::Settings, Color32::from_rgb(211, 182, 112)),
        "scene" | "group" => (Icon::Library, interface::MUTED),
        "text" | "note" => (Icon::Agent, interface::TEXT),
        _ => (Icon::More, interface::MUTED),
    };
    paint_icon(painter, center, icon, color, zoom);
}

#[derive(Default)]
pub(super) struct State {
    pub player: preview::VideoPreview,
    graph_active: bool,
    selection: Option<(String, String, String)>,
    cached: Option<(Kind, PathBuf)>,
    poster: Option<PathBuf>,
    pending: Option<(String, mpsc::Receiver<TransferEvent>)>,
    error: Option<(String, String)>,
    recover_shot: Option<(String, String)>,
}

enum TransferEvent {
    Authorize(String),
    Done(Result<(), String>),
}

pub(super) fn native_asset<'a>(
    project: &'a Project,
    remote: &str,
    local: Option<&str>,
) -> Option<&'a Asset> {
    let playable = |a: &&Asset| a.kind != Kind::Text && Path::new(&a.path).is_file();
    if let Some(local) = local {
        if let Some(asset) = project.assets.iter().find(|a| {
            a.id == local
                && a.remote_asset_id.as_deref().is_none_or(|id| id == remote)
                && playable(a)
        }) {
            return Some(asset);
        }
    }
    project
        .assets
        .iter()
        .find(|a| a.remote_asset_id.as_deref() == Some(remote) && playable(a))
        .or_else(|| {
            project
                .nodes
                .iter()
                .flat_map(|n| &n.bfl_library)
                .filter(|b| b.status == "mcp_bound" && b.asset_id.as_deref() == Some(remote))
                .find_map(|b| {
                    project
                        .assets
                        .iter()
                        .find(|a| a.id == b.variant_asset_id && playable(a))
                })
        })
}

#[derive(serde::Deserialize)]
struct Cached {
    #[serde(rename = "assetId")]
    asset_id: String,
    file: String,
    kind: String,
    bytes: u64,
}

fn cached(dir: &Path, asset: &str, mode: &str) -> Option<(Kind, PathBuf)> {
    let record: Cached =
        serde_json::from_slice(&fs::read(dir.join(format!("{mode}.json"))).ok()?).ok()?;
    let (stem, ext) = record.file.split_once('.')?;
    if record.asset_id != asset
        || record.bytes == 0
        || stem
            != if mode == "preview" {
                "preview"
            } else {
                "output"
            }
        || !ext.bytes().all(|b| b.is_ascii_alphanumeric())
        || ext.is_empty()
    {
        return None;
    }
    let path = dir.join(record.file);
    let metadata = fs::metadata(&path).ok()?;
    if !metadata.is_file() || metadata.len() != record.bytes {
        return None;
    }
    let kind = match record.kind.as_str() {
        "image" => Kind::Image,
        "audio" => Kind::Audio,
        "video" => Kind::Video,
        _ => return None,
    };
    Some((kind, path))
}

fn cache_target(root: &Path, asset: &str) -> Option<(String, PathBuf)> {
    uuid::Uuid::parse_str(asset).ok()?;
    let server = std::env::var("STORYCRAFT_CANVAS_SERVER").unwrap_or_else(|_| "bfl-studio".into());
    if server.is_empty()
        || !server
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return None;
    }
    let dir = root.join("canvas-media").join(&server).join(asset);
    Some((server, dir))
}

pub(super) fn graph_cached(root: &Path, asset: &str, mode: &str) -> Option<(Kind, PathBuf)> {
    let (_, dir) = cache_target(root, asset)?;
    cached(&dir, asset, mode)
}

impl State {
    pub(super) fn busy(&self) -> bool {
        self.pending.is_some()
    }

    pub(super) fn downloading(&self, asset: &str) -> bool {
        self.pending.as_ref().is_some_and(|(id, _)| id == asset)
    }

    pub(super) fn error(&self, asset: &str) -> Option<&str> {
        self.error
            .as_ref()
            .filter(|(id, _)| id == asset)
            .map(|(_, message)| message.as_str())
    }

    pub(super) fn needs_download_scope(&self, asset: &str) -> bool {
        self.error(asset).is_some_and(|message| {
            message.starts_with("Studio MCP lacks permission to download originals")
        })
    }

    pub(super) fn download(&mut self, ctx: &egui::Context, root: &Path, asset: &str) -> bool {
        let Some((server, dir)) = cache_target(root, asset) else {
            return false;
        };
        if self.busy() {
            return false;
        }
        let mode = if self.needs_download_scope(asset) {
            "reconnect"
        } else {
            "original"
        };
        self.fetch(ctx.clone(), mode, &server, asset, &dir);
        true
    }

    pub(super) fn reconnect_for_shot(
        &mut self,
        ctx: &egui::Context,
        root: &Path,
        asset: &str,
        project: &str,
        preparation: &str,
    ) -> bool {
        let Some((server, dir)) = cache_target(root, asset) else {
            return false;
        };
        if self.busy() {
            return false;
        }
        self.fetch(ctx.clone(), "reconnect", &server, asset, &dir);
        self.recover_shot = Some((project.to_owned(), preparation.to_owned()));
        true
    }

    pub(super) fn take_shot_recovery(&mut self, asset: &str) -> Option<(String, String)> {
        self.recover_shot
            .take()
            .filter(|_| self.error(asset).is_none())
    }

    fn fetch(
        &mut self,
        ctx: egui::Context,
        mode: &'static str,
        server: &str,
        id: &str,
        dir: &Path,
    ) {
        let (tx, rx) = mpsc::channel();
        self.pending = Some((id.to_owned(), rx));
        self.error = None;
        let mut cmd = Command::new("node");
        cmd.arg(platform::resource("scripts/canvas-output-media.mjs"))
            .args([mode, server, id])
            .arg(dir);
        std::thread::spawn(move || {
            let result = cmd
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .map_err(|_| "Could not start the Studio media helper.".to_owned())
                .and_then(|mut child| {
                    if let Some(stdout) = child.stdout.take() {
                        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                            if mode == "reconnect"
                                && line.starts_with(
                                    "https://bfl-studio.preview.bfl.ai/oauth/authorize?",
                                )
                            {
                                let _ = tx.send(TransferEvent::Authorize(line));
                                ctx.request_repaint();
                            }
                        }
                    }
                    child
                        .wait_with_output()
                        .map_err(|_| "The Studio media helper stopped.".to_owned())
                })
                .and_then(|out| {
                    if out.status.success() {
                        Ok(())
                    } else {
                        let message = String::from_utf8_lossy(&out.stderr);
                        // Only surface diagnostics deliberately emitted by our helper.
                        let diagnostic = message.trim();
                        Err(
                            if diagnostic.len() < 180
                                && !diagnostic.contains(['\n', '/', ':'])
                                && !diagnostic.is_empty()
                            {
                                diagnostic.to_owned()
                            } else {
                                "The Studio media helper failed to load this output.".into()
                            },
                        )
                    }
                });
            let _ = tx.send(TransferEvent::Done(result));
            ctx.request_repaint();
        });
    }

    pub(super) fn poll(&mut self, ctx: &egui::Context) -> Option<String> {
        let (asset, rx) = self.pending.as_ref()?;
        let result = match rx.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => Err("The Studio media helper stopped.".into()),
            Ok(TransferEvent::Done(result)) => result,
            Ok(TransferEvent::Authorize(url)) => {
                ctx.open_url(egui::OpenUrl::new_tab(url));
                ctx.request_repaint();
                return None;
            }
        };
        let asset = asset.clone();
        self.pending = None;
        self.error = result.err().map(|message| (asset.clone(), message));
        if self
            .selection
            .as_ref()
            .is_some_and(|(_, _, id)| id == &asset)
        {
            self.selection = None;
        }
        Some(asset)
    }
}

impl App {
    pub(super) fn canvas_output_media(
        &mut self,
        ui: &mut egui::Ui,
        board_id: &str,
        node_id: &str,
        asset_id: &str,
        kind: &str,
        local_id: Option<&str>,
    ) {
        let local = native_asset(self.p(), asset_id, local_id)
            .map(|a| (a.kind.clone(), PathBuf::from(&a.path)));
        let target = cache_target(&self.root, asset_id);
        let playing_in_graph = self.graph_video_active(board_id, node_id);
        let state = &mut self.ui.canvas_media;
        if playing_in_graph && !state.graph_active {
            state.player.dismiss_inline();
            state.player = Default::default();
        }
        state.graph_active = playing_in_graph;
        let key = (board_id.to_owned(), node_id.to_owned(), asset_id.to_owned());
        let changed = state.selection.as_ref() != Some(&key);
        if changed {
            state.player.dismiss_inline();
            state.selection = Some(key);
            state.cached = target
                .as_ref()
                .and_then(|(_, dir)| cached(dir, asset_id, "original"));
            state.poster = target
                .as_ref()
                .and_then(|(_, dir)| cached(dir, asset_id, "preview"))
                .map(|(_, p)| p);
        }
        let width = ui.available_width().max(1.);
        let size = Vec2::new(width, (width * 0.75).clamp(100., 360.));
        if let Some((kind, path)) = local.as_ref().or(state.cached.as_ref()) {
            match kind {
                Kind::Audio | Kind::Video if playing_in_graph => {
                    ui.weak("Playing on canvas");
                }
                Kind::Image => {
                    ui.add(
                        egui::Image::from_uri(format!("file://{}", path.display())).max_size(size),
                    );
                }
                Kind::Audio => {
                    state.player.show_audio(ui, &path.to_string_lossy());
                }
                Kind::Video => {
                    state.player.show(ui, &path.to_string_lossy(), size);
                }
                Kind::Text => {}
            }
            return;
        }
        let Some((server, dir)) = target else {
            ui.label("This output has no valid Studio media identity.");
            return;
        };
        if let Some(poster) = &state.poster {
            ui.add(egui::Image::from_uri(format!("file://{}", poster.display())).max_size(size));
        }
        let busy = state.busy();
        let reconnect = state.needs_download_scope(asset_id);
        if state.downloading(asset_id) {
            ui.label("Waiting for Studio media…");
        }
        if let Some(message) = state.error(asset_id) {
            ui.label(message);
        }
        ui.horizontal_wrapped(|ui| {
            if kind != "audio"
                && state.poster.is_none()
                && ui
                    .add_enabled(
                        !busy,
                        egui::Button::new(if kind == "video" {
                            "Load poster"
                        } else {
                            "Load image preview"
                        }),
                    )
                    .clicked()
            {
                state.fetch(ui.ctx().clone(), "preview", &server, asset_id, &dir);
            }
            if ui
                .add_enabled(
                    !busy,
                    egui::Button::new(if reconnect {
                        "Reconnect Studio and retry"
                    } else if matches!(kind, "audio" | "video") {
                        "Download for playback"
                    } else {
                        "Download original"
                    }),
                )
                .clicked()
            {
                state.download(ui.ctx(), &self.root, asset_id);
            }
            if reconnect {
                ui.hyperlink_to(
                    "Open asset in Studio",
                    format!("{}/library?asset={asset_id}", crate::bfl::BASE),
                );
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn canvas_media_uses_exact_remote_or_explicit_local_binding() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.mp3");
        fs::write(&path, b"voice").unwrap();
        let mut p = Project::new("Canvas media");
        let asset = Asset {
            id: "local".into(),
            kind: Kind::Audio,
            path: path.to_string_lossy().into(),
            ..Default::default()
        };
        p.assets = vec![asset];
        assert!(native_asset(&p, "unrelated", None).is_none());
        assert_eq!(
            native_asset(&p, "studio", Some("local")).unwrap().kind,
            Kind::Audio
        );
        p.assets[0].remote_asset_id = Some("newer".into());
        assert!(native_asset(&p, "studio", Some("local")).is_none());
        assert!(native_asset(&p, "newer", None).is_some());
        fs::remove_file(path).unwrap();
        assert!(native_asset(&p, "newer", None).is_none());
    }
}
