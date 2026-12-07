use crate::model::{Asset, Kind};
use eframe::egui;
use std::{
    collections::{HashMap, VecDeque},
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{mpsc, Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};

const QUEUE_LIMIT: usize = 16;
const TIMEOUT: Duration = Duration::from_secs(8);

#[derive(Clone, Copy, Eq, PartialEq)]
enum Status {
    Pending,
    Failed,
}
#[derive(Default)]
struct State {
    statuses: HashMap<PathBuf, Status>,
    failures: VecDeque<PathBuf>,
}
struct Request {
    source: PathBuf,
    poster: PathBuf,
    ctx: egui::Context,
}
struct Cache {
    root: PathBuf,
    state: Arc<Mutex<State>>,
    tx: mpsc::SyncSender<Request>,
}

pub(super) fn for_asset(ui: &egui::Ui, asset: &Asset, rect: egui::Rect) -> Option<PathBuf> {
    asset.preview_path().or_else(|| {
        (asset.kind == Kind::Video && ui.is_rect_visible(rect))
            .then(|| for_video(ui.ctx(), Path::new(&asset.path)))
            .flatten()
    })
}

pub(super) fn paint(ui: &egui::Ui, rect: egui::Rect, poster: &Path) {
    let image = egui::Image::from_uri(format!("file://{}", poster.display())).corner_radius(4);
    if let Some(size) = image
        .load_for_size(ui.ctx(), rect.size())
        .ok()
        .and_then(|load| load.size())
    {
        let scale = (rect.width() / size.x).min(rect.height() / size.y);
        image.paint_at(
            ui,
            egui::Rect::from_center_size(rect.center(), size * scale),
        );
    }
}

pub(super) fn for_video(ctx: &egui::Context, path: &Path) -> Option<PathBuf> {
    let sidecar = path.with_extension("preview.jpg");
    if sidecar.is_file() {
        return Some(sidecar);
    }
    static CACHE: OnceLock<Option<Cache>> = OnceLock::new();
    let cache = CACHE
        .get_or_init(|| {
            let dirs = directories::ProjectDirs::from("org", "local", "storycraft")?;
            Cache::start(dirs.cache_dir().join("video-posters-v1"))
        })
        .as_ref()?;
    cache.get(ctx, path)
}

impl Cache {
    fn start(root: PathBuf) -> Option<Self> {
        let state = Arc::new(Mutex::new(State::default()));
        let shared = state.clone();
        let (tx, rx) = mpsc::sync_channel::<Request>(QUEUE_LIMIT);
        std::thread::Builder::new()
            .name("storycraft-video-posters".into())
            .spawn(move || {
                for request in rx {
                    let ok = write_poster(&request.source, &request.poster);
                    if let Ok(mut state) = shared.lock() {
                        state.statuses.remove(&request.poster);
                        if !ok {
                            if state.failures.len() == 512 {
                                if let Some(old) = state.failures.pop_front() {
                                    state.statuses.remove(&old);
                                }
                            }
                            state
                                .statuses
                                .insert(request.poster.clone(), Status::Failed);
                            state.failures.push_back(request.poster);
                        }
                    }
                    request.ctx.request_repaint();
                }
            })
            .ok()?;
        Some(Self { root, state, tx })
    }

    fn get(&self, ctx: &egui::Context, source: &Path) -> Option<PathBuf> {
        // Only real local files; no URLs, pipes, playlists, or device inputs.
        let source = source.canonicalize().ok()?;
        let metadata = source.metadata().ok()?;
        if !metadata.is_file() {
            return None;
        }
        let poster = self.root.join(cache_name(&source, &metadata));
        if poster.is_file() {
            return Some(poster);
        }
        let mut state = self.state.lock().ok()?;
        if !state.statuses.contains_key(&poster)
            && self
                .tx
                .try_send(Request {
                    source,
                    poster: poster.clone(),
                    ctx: ctx.clone(),
                })
                .is_ok()
        {
            state.statuses.insert(poster, Status::Pending);
        }
        None
    }
}

fn cache_name(source: &Path, metadata: &fs::Metadata) -> String {
    let mut key = DefaultHasher::new();
    source.hash(&mut key);
    metadata.len().hash(&mut key);
    metadata.modified().ok().hash(&mut key);
    format!("{:016x}.jpg", key.finish())
}

fn write_poster(source: &Path, poster: &Path) -> bool {
    let Some(parent) = poster.parent() else {
        return false;
    };
    if fs::create_dir_all(parent).is_err() {
        return false;
    }
    let tmp = parent.join(format!(".{}.jpg", uuid::Uuid::new_v4()));
    // Look a little past fade-ins. Short clips fall back to their first frame.
    let rendered = ["0.35", "0"].iter().any(|seek| {
        let started = Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-v",
                "error",
                "-y",
                "-ss",
                seek,
                "-protocol_whitelist",
                "file,pipe",
                "-format_whitelist",
                "mov,matroska,webm,avi,mpegts,mpeg,ogg,flv",
                "-threads",
                "1",
                "-i",
            ])
            .arg(source)
            .args([
                "-map",
                "0:V:0",
                "-frames:v",
                "1",
                "-vf",
                "scale=w='min(480,iw)':h='min(480,ih)':force_original_aspect_ratio=decrease,setsar=1",
                "-threads",
                "1",
                "-q:v",
                "4",
            ])
            .arg(&tmp)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        let Ok(mut child) = started else { return false };
        let deadline = Instant::now() + TIMEOUT;
        let ok = loop {
            match child.try_wait() {
                Ok(Some(exit)) => break exit.success(),
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break false;
                }
            }
        };
        if ok && fs::metadata(&tmp).is_ok_and(|m| m.len() > 0) {
            true
        } else {
            let _ = fs::remove_file(&tmp);
            false
        }
    });
    let source_unchanged = source.metadata().is_ok_and(|metadata| {
        poster
            .file_name()
            .is_some_and(|name| name == cache_name(source, &metadata).as_str())
    });
    let ready =
        rendered && source_unchanged && (fs::rename(&tmp, poster).is_ok() || poster.is_file());
    let _ = fs::remove_file(&tmp);
    ready
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn old_video_gets_one_cached_poster_in_the_background() {
        if Command::new("ffmpeg").arg("-version").output().is_err() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("old portrait clip.mp4");
        assert!(Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=blue:s=48x96:r=24",
                "-frames:v",
                "3",
                "-c:v",
                "mpeg4"
            ])
            .arg(&source)
            .status()
            .unwrap()
            .success());
        let cache_dir = dir.path().join("cache");
        let cache = Cache::start(cache_dir.clone()).unwrap();
        let ctx = egui::Context::default();
        assert!(cache.get(&ctx, &source).is_none());
        let deadline = Instant::now() + Duration::from_secs(10);
        let poster = loop {
            if let Some(poster) = cache.get(&ctx, &source) {
                break poster;
            }
            assert!(Instant::now() < deadline, "poster worker did not finish");
            std::thread::sleep(Duration::from_millis(20));
        };
        let image = image::open(&poster).unwrap();
        assert_eq!((image.width(), image.height()), (48, 96));
        assert!(!source.with_extension("preview.jpg").exists());
        assert_eq!(fs::read_dir(&cache_dir).unwrap().count(), 1);
        let reopened = Cache::start(cache_dir).unwrap();
        assert_eq!(reopened.get(&ctx, &source), Some(poster));
    }
}
