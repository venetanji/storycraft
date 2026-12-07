use eframe::egui::{
    self,
    load::{ImageLoadResult, ImageLoader, ImagePoll, LoadError, SizeHint},
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{mpsc, Arc, Mutex, OnceLock},
};

const PREFIX: &str = "storycraft-thumbnail://";
const MAX_EDGE: u32 = 640;

pub(super) fn image(path: &str) -> egui::Image<'static> {
    egui::Image::from_uri(format!("{PREFIX}{path}"))
}

// Geometry needs only image headers, including on zoomed-out boards with no textures.
#[derive(Clone)]
struct Dimensions {
    cache: Arc<Mutex<HashMap<PathBuf, Option<(u32, u32)>>>>,
    jobs: mpsc::Sender<(PathBuf, egui::Context)>,
}

impl Default for Dimensions {
    fn default() -> Self {
        let cache = Arc::new(Mutex::new(HashMap::new()));
        let results = Arc::clone(&cache);
        let (jobs, requests) = mpsc::channel::<(PathBuf, egui::Context)>();
        std::thread::spawn(move || {
            for (path, ctx) in requests {
                let size = image::ImageReader::open(&path)
                    .ok()
                    .and_then(|r| r.with_guessed_format().ok())
                    .and_then(|r| r.into_dimensions().ok());
                results.lock().unwrap().insert(path, size);
                ctx.request_repaint();
            }
        });
        Self { cache, jobs }
    }
}

pub(super) fn dimensions(ctx: &egui::Context, path: &Path) -> Option<(u32, u32)> {
    let lookup = ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Dimensions>(egui::Id::new("canvas image dimensions"))
            .clone()
    });
    let mut cache = lookup.cache.lock().unwrap();
    if let Some(size) = cache.get(path) {
        return *size;
    }
    cache.insert(path.to_path_buf(), None);
    let _ = lookup.jobs.send((path.to_path_buf(), ctx.clone()));
    None
}

type Decoded = Result<Arc<egui::ColorImage>, LoadError>;

enum Entry {
    Pending(mpsc::Receiver<Decoded>),
    Loaded(Decoded),
}

struct Request {
    path: String,
    reply: mpsc::Sender<Decoded>,
    context: egui::Context,
}

#[derive(Default)]
pub(super) struct Thumbnails {
    entries: Mutex<HashMap<String, Entry>>,
    worker: OnceLock<mpsc::Sender<Request>>,
}

fn decode(path: &str) -> Decoded {
    let source = image::ImageReader::open(path)
        .and_then(|reader| reader.with_guessed_format())
        .map_err(|e| LoadError::Loading(e.to_string()))?
        .decode()
        .map_err(|e| LoadError::Loading(e.to_string()))?;
    let small = if source.width().max(source.height()) > MAX_EDGE {
        source.thumbnail(MAX_EDGE, MAX_EDGE)
    } else {
        source
    };
    let pixels = small.into_rgba8();
    Ok(Arc::new(egui::ColorImage::from_rgba_unmultiplied(
        [pixels.width() as usize, pixels.height() as usize],
        &pixels,
    )))
}

impl ImageLoader for Thumbnails {
    fn id(&self) -> &str {
        egui::generate_loader_id!(Thumbnails)
    }

    fn load(&self, ctx: &egui::Context, uri: &str, _: SizeHint) -> ImageLoadResult {
        let path = uri.strip_prefix(PREFIX).ok_or(LoadError::NotSupported)?;
        let mut entries = self.entries.lock().unwrap();
        let entry = entries.entry(uri.into()).or_insert_with(|| {
            // One decoder bounds peak memory even when a large gallery first becomes visible.
            let worker = self.worker.get_or_init(|| {
                let (send, jobs) = mpsc::channel::<Request>();
                std::thread::spawn(move || {
                    for job in jobs {
                        let _ = job.reply.send(decode(&job.path));
                        job.context.request_repaint();
                    }
                });
                send
            });
            let (reply, ready) = mpsc::channel();
            let _ = worker.send(Request {
                path: path.into(),
                reply,
                context: ctx.clone(),
            });
            Entry::Pending(ready)
        });
        if let Entry::Pending(ready) = entry {
            match ready.try_recv() {
                Ok(result) => *entry = Entry::Loaded(result),
                Err(mpsc::TryRecvError::Empty) => return Ok(ImagePoll::Pending { size: None }),
                Err(mpsc::TryRecvError::Disconnected) => {
                    return Err(LoadError::Loading("Thumbnail decoder stopped".into()))
                }
            }
        }
        match entry {
            Entry::Loaded(result) => result.clone().map(|image| ImagePoll::Ready { image }),
            Entry::Pending(_) => unreachable!(),
        }
    }

    fn forget(&self, uri: &str) {
        self.entries.lock().unwrap().remove(uri);
    }
    fn forget_all(&self) {
        self.entries.lock().unwrap().clear();
    }
    fn byte_size(&self) -> usize {
        self.entries
            .lock()
            .unwrap()
            .values()
            .filter_map(|e| match e {
                Entry::Loaded(Ok(image)) => Some(image.pixels.len() * 4),
                _ => None,
            })
            .sum()
    }
}
