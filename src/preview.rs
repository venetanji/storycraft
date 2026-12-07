use eframe::egui::{self, Color32, ColorImage, TextureHandle, Vec2};
use std::{
    path::PathBuf,
    sync::{mpsc, Arc, Mutex},
    time::{Duration, Instant},
};

#[path = "preview_controls.rs"]
mod controls;

#[derive(Clone)]
pub struct Frame {
    pub size: [usize; 2],
    pub pixels: Arc<[u8]>,
    pub sequence: u64,
}
#[derive(Clone, Default)]
pub struct Snapshot {
    pub token: u64,
    pub frame: Option<Frame>,
    pub position: f64,
    pub duration: f64,
    pub paused: bool,
    pub muted: bool,
    pub eof: bool,
    pub loading: bool,
    pub seeking: bool,
    pub error: Option<String>,
}
enum Command {
    Load(PathBuf, u64),
    LoadAudio(PathBuf, u64, bool),
    LoadAudioAt(PathBuf, u64, f64),
    LoadAt {
        path: PathBuf,
        token: u64,
        position: f64,
        playing: bool,
    },
    Pause(bool),
    Seek(f64),
    Mute(bool),
    Stop,
}
pub struct PlaybackControl<'a> {
    pub segment: &'a str,
    pub source_start: f64,
    pub position: f64,
    pub playing: bool,
    pub seek: bool,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Transport {
    pub position: f64,
    pub duration: f64,
    pub playing: bool,
}
impl Transport {
    fn sanitized(self) -> Self {
        let duration = if self.duration.is_finite() {
            self.duration.max(0.)
        } else {
            0.
        };
        Self {
            position: if self.position.is_finite() {
                self.position.clamp(0., duration)
            } else {
                0.
            },
            duration,
            playing: self.playing,
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Actions {
    pub seek: Option<f64>,
    pub playing: Option<bool>,
}
impl Actions {
    fn toggle(&mut self, transport: Transport) {
        if !transport.playing && transport.position >= transport.duration {
            self.seek = Some(0.);
        }
        self.playing = Some(!transport.playing);
    }
}
pub struct ControlledPreview {
    pub snapshot: Snapshot,
    pub actions: Actions,
    pub picture_rect: egui::Rect,
}
/// Per-shot key: two cuts of the same file can start on different frames.
#[derive(Clone, PartialEq)]
pub struct TimelineSource {
    pub segment: String,
    pub path: PathBuf,
    pub source_start: f64,
}

struct PreparedSource {
    source: TimelineSource,
    worker: Worker,
    token: u64,
}

enum Presentation<'a> {
    Standard,
    Inline(Option<&'a std::path::Path>),
    Audio,
    InlineAudio,
    Sequencer,
}

pub struct VideoPreview {
    worker: Option<Worker>,
    source: Option<PathBuf>,
    segment: Option<String>,
    pending_seek: Option<f64>,
    source_start: f64,
    prepared: Vec<PreparedSource>,
    next_token: u64,
    timeline_seen: Instant,
    timeline_playing: Option<bool>,
    token: u64,
    texture: Option<TextureHandle>,
    sequence: u64,
    snapshot: Snapshot,
    last_shown: Instant,
    hidden_paused: bool,
    user_muted: bool,
    source_suppressed: bool,
    overlay: controls::Overlay,
}
impl Default for VideoPreview {
    fn default() -> Self {
        Self {
            worker: None,
            source: None,
            segment: None,
            pending_seek: None,
            source_start: 0.,
            prepared: Vec::new(),
            next_token: 0,
            timeline_seen: Instant::now(),
            timeline_playing: None,
            token: 0,
            texture: None,
            sequence: 0,
            snapshot: Snapshot::default(),
            last_shown: Instant::now(),
            hidden_paused: false,
            user_muted: false,
            source_suppressed: false,
            overlay: controls::Overlay::default(),
        }
    }
}
impl VideoPreview {
    pub fn position_for(&self, path: &str) -> Option<f64> {
        (self.source.as_deref() == Some(std::path::Path::new(path))
            && !self.snapshot.loading
            && self.snapshot.error.is_none()
            && self.snapshot.frame.is_some())
        .then_some(self.snapshot.position)
    }
    pub fn show(&mut self, ui: &mut egui::Ui, path: &str, max_size: Vec2) {
        self.prepared.clear();
        self.show_inner(ui, path, max_size, None, None, Presentation::Standard);
    }

    pub fn show_audio(&mut self, ui: &mut egui::Ui, path: &str) {
        self.show_inner(ui, path, Vec2::new(ui.available_width(), 70.), None, None, Presentation::Audio);
    }

    pub fn show_inline_audio(&mut self, ui: &mut egui::Ui, path: &str, bounds: Vec2) {
        self.prepared.clear();
        self.show_inner(ui, path, bounds, None, None, Presentation::InlineAudio);
    }

    pub fn show_inline(&mut self, ui: &mut egui::Ui, path: &str, bounds: Vec2) -> egui::Rect {
        self.show_inline_with_poster(ui, path, bounds, None)
    }

    pub fn show_inline_with_poster(
        &mut self,
        ui: &mut egui::Ui,
        path: &str,
        bounds: Vec2,
        poster: Option<&std::path::Path>,
    ) -> egui::Rect {
        self.prepared.clear();
        self.show_inner(ui, path, bounds, None, None, Presentation::Inline(poster))
            .picture_rect
    }

    pub fn dismiss_inline(&mut self) {
        self.pause();
        self.worker = None;
        self.texture = None;
        self.snapshot.frame = None;
        self.source = None;
    }
    #[allow(dead_code)] // Retained for callers that provide source transport directly.
    pub fn show_controlled(
        &mut self,
        ui: &mut egui::Ui,
        path: &str,
        max_size: Vec2,
        control: PlaybackControl<'_>,
    ) -> Snapshot {
        self.show_inner(ui, path, max_size, Some(control), None, Presentation::Standard)
            .snapshot
    }
    pub fn show_timeline(
        &mut self,
        ui: &mut egui::Ui,
        path: &str,
        max_size: Vec2,
        control: PlaybackControl<'_>,
        transport: Transport,
    ) -> ControlledPreview {
        self.show_inner(
            ui,
            path,
            max_size,
            Some(control),
            Some(transport),
            Presentation::Sequencer,
        )
    }

    pub fn show_sequence_movie(&mut self, ui: &mut egui::Ui, path: &str, bounds: Vec2) {
        self.prepared.clear();
        self.show_inner(ui, path, bounds, None, None, Presentation::Sequencer);
    }
    /// Keep two future cuts decoded at their trim-in, paused and silent. Retain
    /// matching entries across frames; edits and scoping discard obsolete ones.
    pub fn prepare_timeline(
        &mut self,
        ctx: &egui::Context,
        upcoming: impl IntoIterator<Item = TimelineSource>,
    ) {
        self.timeline_seen = Instant::now();
        let upcoming: Vec<_> = upcoming.into_iter().take(2).collect();
        self.prepared.retain(|slot| upcoming.contains(&slot.source));
        for source in upcoming {
            if self.prepared.iter().any(|slot| slot.source == source) {
                continue;
            }
            let worker = Worker::spawn(ctx.clone(), None);
            let token = self.new_token();
            if worker
                .tx
                .send(Command::LoadAt {
                    path: source.path.clone(),
                    token,
                    position: source.source_start,
                    playing: false,
                })
                .is_ok()
            {
                self.prepared.push(PreparedSource {
                    source,
                    worker,
                    token,
                });
            }
        }
    }

    fn new_token(&mut self) -> u64 {
        self.next_token = self.next_token.max(self.token) + 1;
        self.next_token
    }

    pub fn show_timeline_bar(
        &mut self,
        ui: &mut egui::Ui,
        width: f32,
        transport: Transport,
    ) -> Actions {
        let result = self.overlay.show_bar(
            ui,
            width,
            transport,
            controls::Status {
                loading: false,
                error: None,
                muted: self.user_muted,
                audio_available: self.worker.is_some(),
                timeline: true,
            },
        );
        self.apply_mute(result.muted);
        result.actions
    }
    pub fn pause(&mut self) {
        self.timeline_playing = None;
        if let Some(worker) = &self.worker {
            let _ = worker.tx.send(Command::Pause(true));
        }
    }
    fn show_inner(
        &mut self,
        ui: &mut egui::Ui,
        path: &str,
        max_size: Vec2,
        control: Option<PlaybackControl<'_>>,
        transport: Option<Transport>,
        presentation: Presentation<'_>,
    ) -> ControlledPreview {
        if transport.is_none() {
            self.suppress_source_audio(false);
        }
        let inline = matches!(presentation, Presentation::Inline(_));
        let sequencer = matches!(presentation, Presentation::Sequencer);
        self.last_shown = Instant::now();
        self.hidden_paused = false;
        let path = PathBuf::from(path);
        if self.worker.is_none() {
            self.worker = Some(Worker::spawn(ui.ctx().clone(), None));
            self.update_worker_mute();
        }
        let source_start = control.as_ref().map_or(0., |c| c.source_start);
        let mut seek_already_routed = false;
        if self.source.as_ref() != Some(&path)
            || self.segment.as_deref() != control.as_ref().map(|c| c.segment)
            || self.source_start != source_start
        {
            let muted = self.user_muted || self.source_suppressed;
            let prepared = control
                .as_ref()
                .and_then(|c| {
                    self.prepared.iter().position(|slot| {
                        slot.source.path == path
                            && slot.source.segment == c.segment
                            && slot.source.source_start == c.source_start
                    })
                })
                .map(|index| self.prepared.swap_remove(index));
            self.token = prepared
                .as_ref()
                .map_or_else(|| self.new_token(), |slot| slot.token);
            self.source_start = source_start;
            self.timeline_playing = None;
            self.source = Some(path.clone());
            self.segment = control.as_ref().map(|c| c.segment.to_string());
            self.pending_seek = None;
            self.sequence = 0;
            self.texture = None;
            self.overlay.reset();
            self.snapshot = Snapshot {
                token: self.token,
                paused: true,
                loading: true,
                muted,
                ..Default::default()
            };
            if let (Some(slot), Some(c)) = (prepared, &control) {
                if let Some(old) = &self.worker {
                    let _ = old.tx.send(Command::Pause(true));
                }
                // Retain the ready frame: never submit LoadAt again at a clean
                // boundary. For a click deeper into this clip, explicitly seek.
                let _ = slot.worker.tx.send(Command::Mute(muted));
                self.worker = Some(slot.worker);
                if (c.position - source_start).abs() > 1e-6 {
                    self.pending_seek = Some(c.position);
                }
                seek_already_routed = true;
            } else {
                let load = if let Some(c) = &control {
                    seek_already_routed = true;
                    self.timeline_playing = Some(false);
                    Command::LoadAt {
                        path,
                        token: self.token,
                        position: c.position,
                        playing: false,
                    }
                } else {
                    if inline {
                        Command::LoadAt {
                            path,
                            token: self.token,
                            position: 0.,
                            playing: true,
                        }
                    } else if matches!(presentation, Presentation::Audio | Presentation::InlineAudio) {
                        Command::LoadAudio(path, self.token, matches!(presentation, Presentation::InlineAudio))
                    } else {
                        Command::Load(path, self.token)
                    }
                };
                if self.worker.as_ref().unwrap().tx.send(load).is_err() {
                    self.snapshot.loading = false;
                    self.snapshot.error =
                        Some("The preview player stopped. Retry preview to reload it.".into());
                }
            }
        }
        let worker = self.worker.as_ref().unwrap();
        if let Ok(snapshot) = worker.shared.try_lock() {
            if snapshot.token == self.token || snapshot.error.is_some() && snapshot.token == 0 {
                self.snapshot = snapshot.clone();
            }
        }
        if let Some(c) = &control {
            if c.seek && !seek_already_routed {
                self.pending_seek = Some(c.position);
            }
            if !self.snapshot.loading && !self.snapshot.seeking && self.snapshot.error.is_none() {
                if let Some(position) = self.pending_seek.take() {
                    if self.timeline_playing == Some(true) {
                        let _ = worker.tx.send(Command::Pause(true));
                        self.timeline_playing = Some(false);
                    }
                    let _ = worker.tx.send(Command::Seek(position));
                    self.snapshot.seeking = true;
                }
            }
            // A warmed clip is already at trim-in. Don't start its audio
            // while a scrub seek is still outstanding or a first frame is absent.
            let playing = c.playing
                && self.pending_seek.is_none()
                && !self.snapshot.loading
                && !self.snapshot.seeking
                && self.snapshot.frame.is_some()
                && self.snapshot.error.is_none();
            if self.timeline_playing != Some(playing) {
                let _ = worker.tx.send(Command::Pause(!playing));
                self.timeline_playing = Some(playing);
            }
        }
        if let Some(frame) = self
            .snapshot
            .frame
            .as_ref()
            .filter(|f| f.sequence != self.sequence)
        {
            let image = ColorImage::from_rgba_unmultiplied(frame.size, &frame.pixels);
            if let Some(texture) = self.texture.as_mut() {
                texture.set(image, egui::TextureOptions::LINEAR);
            } else {
                self.texture = Some(ui.ctx().load_texture(
                    "storycraft-video",
                    image,
                    egui::TextureOptions::LINEAR,
                ));
            }
            self.sequence = frame.sequence;
        }
        let bounds = Vec2::new(
            max_size.x.min(ui.available_width()).max(1.),
            max_size.y.max(1.),
        );
        let rect = if inline || sequencer || matches!(presentation, Presentation::InlineAudio) {
            let (rect, _) = ui.allocate_exact_size(bounds, egui::Sense::hover());
            let painter = ui.painter_at(rect);
            painter.rect_filled(rect, 4., Color32::BLACK);
            let fitted = if let Some(texture) = &self.texture {
                let source = texture.size_vec2();
                let scale = (bounds.x / source.x).min(bounds.y / source.y);
                let fitted = egui::Rect::from_center_size(rect.center(), source * scale);
                painter.image(
                    texture.id(),
                    fitted,
                    egui::Rect::from_min_max(egui::Pos2::ZERO, egui::Pos2::new(1., 1.)),
                    Color32::WHITE,
                );
                fitted
            } else {
                if let Presentation::Inline(Some(poster)) = presentation {
                    crate::video_posters::paint(ui, rect, poster);
                } else if transport.is_none() && !matches!(presentation, Presentation::InlineAudio) {
                    if let Some(path) = self.source.as_deref() {
                        paint_loading_poster(ui, rect, path);
                    }
                }
                rect
            };
            if sequencer {
                fitted
            } else {
                rect
            }
        } else if let Some(texture) = &self.texture {
            let size = texture.size_vec2();
            let scale = (bounds.x / size.x).min(bounds.y / size.y);
            ui.add(
                egui::Image::new(texture)
                    .fit_to_exact_size(size * scale)
                    .sense(egui::Sense::hover()),
            )
            .rect
        } else {
            let size = Vec2::new(bounds.x, bounds.y.min(bounds.x * 9. / 16.));
            let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
            ui.painter().rect_filled(rect, 6., Color32::BLACK);
            if matches!(presentation, Presentation::Standard) && transport.is_none() {
                if let Some(path) = self.source.as_deref() {
                    paint_loading_poster(ui, rect, path);
                }
            }
            rect
        };
        let clock = transport.unwrap_or(Transport {
            position: self.snapshot.position,
            duration: self.snapshot.duration,
            playing: !self.snapshot.paused && !self.snapshot.eof,
        });
        let status = controls::Status {
            loading: self.snapshot.loading,
            error: self.snapshot.error.as_deref(),
            muted: self.user_muted,
            audio_available: true,
            timeline: transport.is_some(),
        };
        let result = if sequencer {
            self.overlay.show_bar(ui, bounds.x, clock, status)
        } else {
            self.overlay.show(ui, rect, clock, status)
        };
        self.apply_mute(result.muted);
        let actions = self.route_actions(result.actions, transport.is_some());
        if !self.snapshot.paused || self.snapshot.loading || self.snapshot.seeking {
            ui.ctx().request_repaint_after(Duration::from_millis(33));
        }
        if result.retry {
            self.worker = None;
            self.source = None;
            ui.ctx().request_repaint();
        }
        ControlledPreview {
            snapshot: self.snapshot.clone(),
            actions,
            picture_rect: rect,
        }
    }
    fn apply_mute(&mut self, muted: Option<bool>) {
        if let Some(muted) = muted {
            self.user_muted = muted;
            self.update_worker_mute();
        }
    }

    pub fn user_muted(&self) -> bool {
        self.user_muted
    }

    pub fn suppress_source_audio(&mut self, suppressed: bool) {
        if self.source_suppressed != suppressed {
            self.source_suppressed = suppressed;
            self.update_worker_mute();
        }
    }

    fn update_worker_mute(&self) {
        if let Some(worker) = &self.worker {
            let _ = worker.tx.send(Command::Mute(self.user_muted || self.source_suppressed));
        }
    }
    fn route_actions(&mut self, mut actions: Actions, timeline: bool) -> Actions {
        if timeline {
            return actions;
        }
        // EOF can precede duration when the final decoded timestamp is shorter.
        if actions.playing == Some(true) && self.snapshot.eof && actions.seek.is_none() {
            actions.seek = Some(0.);
        }
        if let Some(worker) = &self.worker {
            if let Some(position) = actions.seek {
                let _ = worker.tx.send(Command::Seek(position));
                self.snapshot.seeking = true;
            }
            if let Some(playing) = actions.playing {
                let _ = worker.tx.send(Command::Pause(!playing));
            }
        }
        Actions::default()
    }
    pub fn finish_frame(&mut self) {
        if self.timeline_seen.elapsed() > Duration::from_millis(250) {
            self.prepared.clear();
        }
        if !self.hidden_paused && self.last_shown.elapsed() > Duration::from_millis(250) {
            if let Some(worker) = &self.worker {
                let _ = worker.tx.send(Command::Pause(true));
            }
            self.timeline_playing = None;
            self.hidden_paused = true;
            self.suppress_source_audio(false);
        }
    }
}
fn paint_loading_poster(ui: &egui::Ui, rect: egui::Rect, path: &std::path::Path) {
    if ui.is_rect_visible(rect) {
        if let Some(poster) = crate::video_posters::for_video(ui.ctx(), path) {
            crate::video_posters::paint(ui, rect, &poster);
        }
    }
}

#[cfg(test)]
pub(crate) fn sequencer_seek_rect(picture: egui::Rect, row_spacing: f32) -> egui::Rect {
    let bar = egui::Rect::from_min_size(
        picture.left_bottom() + Vec2::new(0., row_spacing),
        Vec2::new(picture.width(), controls::BAR_HEIGHT),
    );
    controls::seek_rect(bar)
}

fn clock(value: f64) -> String {
    let seconds = value.max(0.) as u64;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

#[path = "timeline_audio.rs"]
mod timeline_audio;
pub use timeline_audio::TimelineAudio;

struct Worker {
    tx: mpsc::Sender<Command>,
    shared: Arc<Mutex<Snapshot>>,
}
impl Worker {
    fn spawn(ctx: egui::Context, audio: Option<String>) -> Self {
        Self::spawn_mode(ctx, audio, false)
    }

    fn spawn_mode(ctx: egui::Context, audio: Option<String>, audio_only: bool) -> Self {
        let (tx, rx) = mpsc::channel();
        let shared = Arc::new(Mutex::new(Snapshot::default()));
        let output = shared.clone();
        std::thread::Builder::new()
            .name("storycraft-preview".into())
            .spawn(move || {
                if let Err(error) = run(rx, &output, &ctx, audio, audio_only) {
                    if let Ok(mut state) = output.lock() {
                        state.error = Some(error.to_string());
                        state.loading = false;
                    }
                    ctx.request_repaint();
                }
            })
            .expect("start preview worker");
        Self { tx, shared }
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.tx.send(Command::Stop);
    }
}

fn run(
    commands: mpsc::Receiver<Command>,
    shared: &Arc<Mutex<Snapshot>>,
    ctx: &egui::Context,
    audio: Option<String>,
    audio_only: bool,
) -> anyhow::Result<()> {
    use libmpv2::{
        events::{Event, PropertyData},
        Format, Mpv,
    };
    let mpv = Mpv::with_initializer(|options| {
        for (name, value) in [
            ("vo", if audio_only { "null" } else { "libmpv" }),
            ("hwdec", "no"),
            ("vd-lavc-threads", "2"),
            ("pause", "yes"),
            ("keep-open", "yes"),
            ("terminal", "no"),
            ("osd-level", "0"),
            ("sub-visibility", "no"),
        ] {
            options.set_option(name, value)?;
        }
        if audio_only {
            for (name, value) in [
                ("vid", "no"),
                ("config", "no"),
                ("load-scripts", "no"),
                ("ytdl", "no"),
                ("autoload-files", "no"),
            ] {
                options.set_option(name, value)?;
            }
        }
        if let Some(audio) = &audio {
            options.set_option("ao", audio.as_str())?;
        }
        Ok(())
    })?;
    for (index, (name, format)) in [
        ("time-pos", Format::Double),
        ("duration", Format::Double),
        ("pause", Format::Flag),
        ("mute", Format::Flag),
        ("eof-reached", Format::Flag),
        ("video-params/w", Format::Int64),
        ("video-params/h", Format::Int64),
    ]
    .iter()
    .enumerate()
    {
        mpv.observe_property(name, *format, index as u64)?;
    }
    let render = (!audio_only).then(|| SoftwareRenderer::new(&mpv)).transpose()?;
    let mut state = Snapshot {
        paused: true,
        ..Default::default()
    };
    let mut source_size = [960usize, 528];
    let mut size = source_size;
    let mut pixels = AlignedPixels::new(size);
    let mut loaded = false;
    let mut initial_transport = None;
    let mut sequence = 0;
    let mut buffering_since = Instant::now();
    let mut needs_video_frame = true;
    loop {
        let mut changed = false;
        loop {
            match commands.try_recv() {
                Ok(Command::Stop) | Err(mpsc::TryRecvError::Disconnected) => return Ok(()),
                Err(mpsc::TryRecvError::Empty) => break,
                Ok(load @ (Command::Load(..) | Command::LoadAudio(..) | Command::LoadAudioAt(..) | Command::LoadAt { .. })) => {
                    needs_video_frame = !matches!(load, Command::LoadAudio(..) | Command::LoadAudioAt(..));
                    let (path, token, position, playing) = match load {
                        Command::Load(path, token) => (path, token, 0., false),
                        Command::LoadAudio(path, token, playing) => (path, token, 0., playing),
                        Command::LoadAudioAt(path, token, position) => (path, token, position, false),
                        Command::LoadAt {
                            path,
                            token,
                            position,
                            playing,
                        } => (path, token, position, playing),
                        _ => unreachable!(),
                    };
                    initial_transport = Some((position, playing));
                    state = Snapshot {
                        token,
                        paused: true,
                        muted: state.muted,
                        loading: true,
                        ..Default::default()
                    };
                    loaded = false;
                    changed = true;
                    buffering_since = Instant::now();
                    command(&mpv, &["set", "pause", "yes"])?;
                    if !path.is_file() {
                        command(&mpv, &["stop"])?;
                        state.error =
                            Some("The media file is missing. Restore it and try again.".into());
                        state.loading = false;
                        continue;
                    }
                    command(&mpv, &["loadfile", &path.to_string_lossy(), "replace"])?;
                }
                Ok(Command::Pause(paused)) => {
                    if let Some((_, playing)) = initial_transport.as_mut() {
                        *playing = !paused;
                    }
                    command(&mpv, &["set", "pause", if paused { "yes" } else { "no" }])?;
                }
                Ok(Command::Seek(position))
                    if loaded && state.error.is_none() && position.is_finite() =>
                {
                    command(
                        &mpv,
                        &[
                            "seek",
                            &position.max(0.).min(state.duration.max(0.)).to_string(),
                            "absolute+exact",
                        ],
                    )?;
                    state.seeking = true;
                    buffering_since = Instant::now();
                    changed = true;
                }
                Ok(Command::Seek(_)) => {}
                Ok(Command::Mute(muted)) => {
                    command(&mpv, &["set", "mute", if muted { "yes" } else { "no" }])?;
                }
            }
        }
        // After renderer creation only the documented nonblocking client calls run here.
        while let Some(event) = mpv.wait_event(0.) {
            changed = true;
            let event = match event {
                Ok(event) => event,
                Err(error) => {
                    // Decoder and asynchronous command errors belong to this file, not the worker.
                    state.error = Some(format!("Could not preview this media: {error}. Restore the file or choose another clip."));
                    state.loading = false;
                    state.frame = None;
                    loaded = false;
                    continue;
                }
            };
            match event {
                Event::PropertyChange { name, change, .. } => match (name, change) {
                    ("time-pos", PropertyData::Double(value)) => state.position = value,
                    ("time-pos", PropertyData::None) => state.position = 0.,
                    ("duration", PropertyData::Double(value)) => state.duration = value,
                    ("duration", PropertyData::None) => state.duration = 0.,
                    ("pause", PropertyData::Flag(value)) => state.paused = value,
                    ("mute", PropertyData::Flag(value)) => state.muted = value,
                    ("eof-reached", PropertyData::Flag(value)) => state.eof = value,
                    ("video-params/w", PropertyData::Int64(value)) if value > 0 => {
                        source_size[0] = value as usize
                    }
                    ("video-params/h", PropertyData::Int64(value)) if value > 0 => {
                        source_size[1] = value as usize
                    }
                    _ => {}
                },
                Event::FileLoaded => {
                    state.position = 0.;
                    loaded = true;
                    state.loading = false;
                    state.error = None;
                    if let Some((position, playing)) = initial_transport.take() {
                        if position.is_finite() && position > 0. {
                            command(&mpv, &["seek", &position.to_string(), "absolute+exact"])?;
                            state.seeking = true;
                        }
                        command(&mpv, &["set", "pause", if playing { "no" } else { "yes" }])?;
                    }
                }
                Event::PlaybackRestart => {
                    loaded = true;
                    state.loading = false;
                    state.seeking = false;
                }
                Event::Seek => state.seeking = true,
                Event::EndFile(reason) if reason == libmpv2::mpv_end_file_reason::Error => {
                    state.error = Some("The media decoder could not open this file.".into());
                    state.loading = false;
                    loaded = false;
                }
                Event::Shutdown => return Ok(()),
                _ => {}
            }
        }
        if let Some(render) = render.as_ref().filter(|r| loaded && needs_video_frame && r.changed()) {
            let target = fit_size(source_size);
            if size != target {
                size = target;
                pixels = AlignedPixels::new(size);
            }
            render.render(size, pixels.as_mut_ptr())?;
            sequence += 1;
            state.frame = Some(Frame {
                size,
                pixels: pixels.rgba(),
                sequence,
            });
            changed = true;
        }
        if state.token != 0
            && state.error.is_none()
            && (state.loading || state.seeking || (needs_video_frame && state.frame.is_none()))
            && buffering_since.elapsed() > Duration::from_secs(8)
        {
            let _ = command(&mpv, &["stop"]);
            loaded = false;
            state.loading = false;
            state.seeking = false;
            state.error =
                Some("Media preview did not become ready. Select the clip again to retry.".into());
            changed = true;
        }
        if changed {
            if let Ok(mut target) = shared.lock() {
                *target = state.clone();
            }
            ctx.request_repaint();
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn command(mpv: &libmpv2::Mpv, args: &[&str]) -> anyhow::Result<()> {
    use std::ffi::CString;
    let arguments: Vec<_> = args
        .iter()
        .map(|arg| CString::new(*arg))
        .collect::<Result<_, _>>()?;
    let mut pointers: Vec<_> = arguments.iter().map(|arg| arg.as_ptr()).collect();
    pointers.push(std::ptr::null());
    // mpv copies arguments before this nonblocking API returns.
    let code =
        unsafe { libmpv2_sys::mpv_command_async(mpv.ctx.as_ptr(), 0, pointers.as_mut_ptr()) };
    if code < 0 {
        anyhow::bail!("Could not queue preview command ({code})");
    }
    Ok(())
}
fn fit_size(source: [usize; 2]) -> [usize; 2] {
    let scale = (960. / source[0].max(1) as f64)
        .min(540. / source[1].max(1) as f64)
        .min(1.);
    [
        ((source[0] as f64 * scale) as usize / 16 * 16).max(16),
        ((source[1] as f64 * scale) as usize).max(1),
    ]
}
#[repr(align(64))]
#[derive(Clone, Copy)]
struct PixelBlock([u8; 64]);
struct AlignedPixels {
    data: Vec<PixelBlock>,
    size: [usize; 2],
}
impl AlignedPixels {
    fn new(size: [usize; 2]) -> Self {
        Self {
            data: vec![PixelBlock([0; 64]); (size[0] * size[1] * 4).div_ceil(64)],
            size,
        }
    }
    fn as_mut_ptr(&mut self) -> *mut std::ffi::c_void {
        self.data.as_mut_ptr().cast()
    }
    fn rgba(&self) -> Arc<[u8]> {
        let mut bytes = Vec::with_capacity(self.size[0] * self.size[1] * 4);
        for block in &self.data {
            bytes.extend_from_slice(&block.0);
        }
        bytes.truncate(self.size[0] * self.size[1] * 4);
        for pixel in bytes.as_chunks_mut::<4>().0 {
            pixel[3] = 255;
        }
        bytes.into()
    }
}
struct SoftwareRenderer<'a> {
    context: *mut libmpv2_sys::mpv_render_context,
    changed: Box<std::sync::atomic::AtomicBool>,
    _owner: std::marker::PhantomData<&'a libmpv2::Mpv>,
}
impl<'a> SoftwareRenderer<'a> {
    fn new(mpv: &'a libmpv2::Mpv) -> anyhow::Result<Self> {
        use libmpv2_sys::*;
        let mut context = std::ptr::null_mut();
        let mut params = [
            mpv_render_param {
                type_: mpv_render_param_type_MPV_RENDER_PARAM_API_TYPE,
                data: c"sw".as_ptr().cast_mut().cast(),
            },
            mpv_render_param {
                type_: 0,
                data: std::ptr::null_mut(),
            },
        ];
        let result = unsafe {
            mpv_render_context_create(&mut context, mpv.ctx.as_ptr(), params.as_mut_ptr())
        };
        if result < 0 {
            anyhow::bail!("Could not initialize the embedded video renderer ({result})");
        }
        let mut changed = Box::new(std::sync::atomic::AtomicBool::new(true));
        unsafe {
            mpv_render_context_set_update_callback(
                context,
                Some(render_changed),
                (&mut *changed as *mut std::sync::atomic::AtomicBool).cast(),
            );
        }
        Ok(Self {
            context,
            changed,
            _owner: std::marker::PhantomData,
        })
    }
    fn changed(&self) -> bool {
        if !self
            .changed
            .swap(false, std::sync::atomic::Ordering::AcqRel)
        {
            return false;
        }
        unsafe {
            libmpv2_sys::mpv_render_context_update(self.context)
                & libmpv2_sys::mpv_render_update_flag_MPV_RENDER_UPDATE_FRAME as u64
                != 0
        }
    }
    fn render(&self, size: [usize; 2], pixels: *mut std::ffi::c_void) -> anyhow::Result<()> {
        use libmpv2_sys::*;
        let mut dimensions = [size[0] as i32, size[1] as i32];
        let mut stride = size[0] * 4;
        let mut block = 0i32;
        let mut params = [
            mpv_render_param {
                type_: mpv_render_param_type_MPV_RENDER_PARAM_SW_SIZE,
                data: dimensions.as_mut_ptr().cast(),
            },
            mpv_render_param {
                type_: mpv_render_param_type_MPV_RENDER_PARAM_SW_FORMAT,
                data: c"rgb0".as_ptr().cast_mut().cast(),
            },
            mpv_render_param {
                type_: mpv_render_param_type_MPV_RENDER_PARAM_SW_STRIDE,
                data: (&mut stride as *mut usize).cast(),
            },
            mpv_render_param {
                type_: mpv_render_param_type_MPV_RENDER_PARAM_SW_POINTER,
                data: pixels,
            },
            mpv_render_param {
                type_: mpv_render_param_type_MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME,
                data: (&mut block as *mut i32).cast(),
            },
            mpv_render_param {
                type_: 0,
                data: std::ptr::null_mut(),
            },
        ];
        let result = unsafe { mpv_render_context_render(self.context, params.as_mut_ptr()) };
        if result < 0 {
            anyhow::bail!("Video frame rendering failed ({result})");
        }
        Ok(())
    }
}
unsafe extern "C" fn render_changed(data: *mut std::ffi::c_void) {
    // Callback data is owned until the renderer is freed; it never calls back into mpv.
    let changed = unsafe { &*data.cast::<std::sync::atomic::AtomicBool>() };
    changed.store(true, std::sync::atomic::Ordering::Release);
}
impl Drop for SoftwareRenderer<'_> {
    fn drop(&mut self) {
        unsafe {
            libmpv2_sys::mpv_render_context_set_update_callback(
                self.context,
                None,
                std::ptr::null_mut(),
            );
            libmpv2_sys::mpv_render_context_free(self.context);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ready_preview() -> (VideoPreview, mpsc::Receiver<Command>) {
        let (tx, rx) = mpsc::channel();
        let snapshot = Snapshot {
            token: 1,
            frame: Some(Frame {
                size: [320, 180],
                pixels: vec![100; 320 * 180 * 4].into(),
                sequence: 1,
            }),
            position: 4.,
            duration: 12.,
            paused: true,
            ..Default::default()
        };
        (
            VideoPreview {
                worker: Some(Worker {
                    tx,
                    shared: Arc::new(Mutex::new(snapshot.clone())),
                }),
                source: Some(PathBuf::from("fixture.mp4")),
                token: 1,
                snapshot,
                ..Default::default()
            },
            rx,
        )
    }

    #[test]
    fn library_preview_requests_autoplay_once_and_dismiss_pauses_it() {
        let (mut preview, commands) = ready_preview();
        let ctx = egui::Context::default();
        for _ in 0..3 {
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    preview.show_inline(ui, "library-clip.mp4", Vec2::new(320., 180.));
                });
            });
        }
        let cmd = commands.try_recv().unwrap();
        assert!(
            matches!(cmd, Command::LoadAt { path, position: 0., playing: true, .. }
            if path == PathBuf::from("library-clip.mp4"))
        );
        assert!(
            commands.try_recv().is_err(),
            "card repaint must not restart playback"
        );
        preview.dismiss_inline();
        assert!(matches!(commands.try_recv().unwrap(), Command::Pause(true)));
        assert!(matches!(commands.try_recv().unwrap(), Command::Stop));
        assert!(preview.worker.is_none());
    }

    #[test]
    fn inline_preview_decodes_and_advances_video_within_fixed_card() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("portrait.mp4");
        assert!(std::process::Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=blue:size=72x128:rate=24",
                "-t",
                "1.2",
                "-threads",
                "1",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p"
            ])
            .arg(&path)
            .status()
            .unwrap()
            .success());
        let path = path.to_str().unwrap();
        let mut preview = VideoPreview::default();
        let ctx = egui::Context::default();
        let started = Instant::now();
        loop {
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let rect = preview.show_inline(ui, path, Vec2::new(320., 180.));
                    assert!(
                        (rect.height() - 180.).abs() < 1.,
                        "portrait playback changed the card height"
                    );
                });
            });
            if preview
                .position_for(path)
                .is_some_and(|position| position > 0.12)
            {
                break;
            }
            assert!(
                preview.snapshot.error.is_none(),
                "{:?}",
                preview.snapshot.error
            );
            assert!(
                started.elapsed() < Duration::from_secs(6),
                "video did not advance"
            );
            std::thread::sleep(Duration::from_millis(16));
        }
        preview.dismiss_inline();
        assert!(preview.source.is_none());
    }

    #[test]
    fn prepared_cuts_reuse_the_decoded_frame_and_only_seek_on_a_midclip_jump() {
        let (mut preview, original) = ready_preview();
        for (index, (segment, start, offset)) in [
            ("second", 0.5, 0.),
            ("third", 1.25, 0.),
            ("fourth", 0.75, 0.25),
        ]
        .into_iter()
        .enumerate()
        {
            let token = index as u64 + 2;
            let (tx, queued) = mpsc::channel();
            preview.prepared.push(PreparedSource {
                source: TimelineSource {
                    segment: segment.into(),
                    path: "fixture.mp4".into(),
                    source_start: start,
                },
                worker: Worker {
                    tx,
                    shared: Arc::new(Mutex::new(Snapshot {
                        token,
                        position: start,
                        paused: true,
                        ..preview.snapshot.clone()
                    })),
                },
                token,
            });
            let ctx = egui::Context::default();
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let state = preview
                        .show_timeline(
                            ui,
                            "fixture.mp4",
                            Vec2::new(320., 180.),
                            PlaybackControl {
                                segment,
                                source_start: start,
                                position: start + offset,
                                playing: true,
                                seek: offset > 0.,
                            },
                            Transport {
                                position: 0.,
                                duration: 2.,
                                playing: true,
                            },
                        )
                        .snapshot;
                    assert_eq!(state.token, token);
                    assert!(state.frame.is_some() && !state.loading);
                    assert_eq!(state.seeking, offset > 0.);
                });
            });
            assert!(matches!(queued.try_recv().unwrap(), Command::Mute(_)));
            if offset > 0. {
                assert!(
                    matches!(queued.try_recv().unwrap(), Command::Seek(t) if t == start + offset)
                );
                assert!(matches!(queued.try_recv().unwrap(), Command::Pause(true)));
            } else {
                assert!(matches!(queued.try_recv().unwrap(), Command::Pause(false)));
            }
            assert!(
                queued.try_recv().is_err(),
                "warm hand-off must not queue a second load"
            );
        }
        assert!(matches!(original.try_recv().unwrap(), Command::Pause(true)));
    }

    #[test]
    fn sequencer_keeps_the_clock_below_the_picture_during_initial_load_and_clip_changes() {
        let (mut preview, _commands) = ready_preview();
        let ctx = egui::Context::default();
        for segment in ["first", "second"] {
            let mut picture = egui::Rect::NOTHING;
            let output = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let view = preview.show_timeline(
                        ui,
                        "new.mp4",
                        Vec2::new(320., 180.),
                        PlaybackControl {
                            segment,
                            source_start: 0.,
                            position: 0.,
                            playing: true,
                            seek: false,
                        },
                        Transport {
                            duration: 6.,
                            playing: true,
                            ..Default::default()
                        },
                    );
                    assert!(view.snapshot.loading);
                    picture = view.picture_rect;
                });
            });
            let mut clock = None;
            for shape in output.shapes {
                match shape.shape {
                    egui::Shape::Text(text) => {
                        if text.galley.text() == "0:00 / 0:06" {
                            clock = Some(text.visual_bounding_rect());
                        }
                        assert_ne!(text.galley.text(), "Loading preview...");
                    }
                    egui::Shape::Path(path) => assert!(
                        path.points.iter().all(|point| !picture.contains(*point)),
                        "loading must leave the picture clear of spinner strokes"
                    ),
                    _ => {}
                }
            }
            assert!(clock.unwrap().top() >= picture.bottom());
        }
    }

    #[test]
    fn transport_consumes_only_the_displayed_image_height() {
        for size in [Vec2::new(640., 360.), Vec2::new(320., 180.)] {
            let (mut preview, _commands) = ready_preview();
            let ctx = egui::Context::default();
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let before = ui.next_widget_position().y;
                    preview.show(ui, "fixture.mp4", size);
                    let consumed = ui.next_widget_position().y - before;
                    assert!(
                        consumed <= size.y + ui.spacing().item_spacing.y + 0.1,
                        "transport must stay inside the image: {consumed} > {}",
                        size.y
                    );
                });
            });
        }
    }

    #[test]
    fn standalone_replay_rewinds_when_eof_precedes_duration() {
        let (mut preview, commands) = ready_preview();
        preview.snapshot.position = 11.25;
        preview.snapshot.eof = true;
        preview.route_actions(
            Actions {
                playing: Some(true),
                seek: None,
            },
            false,
        );
        assert!(matches!(commands.try_recv().unwrap(), Command::Seek(0.)));
        assert!(matches!(
            commands.try_recv().unwrap(),
            Command::Pause(false)
        ));
    }

    #[test]
    fn timeline_actions_return_to_the_host_without_seeking_the_source_decoder() {
        let (mut preview, commands) = ready_preview();
        let actions = Actions {
            seek: Some(120.),
            playing: Some(true),
        };
        assert_eq!(preview.route_actions(actions, true), actions);
        assert!(
            commands.try_recv().is_err(),
            "whole-cut seconds must never reach the source decoder"
        );
        assert_eq!(
            preview.route_actions(
                Actions {
                    seek: Some(8.),
                    playing: Some(true)
                },
                false
            ),
            Actions::default()
        );
        assert!(matches!(commands.try_recv().unwrap(), Command::Seek(position) if position == 8.));
        assert!(matches!(
            commands.try_recv().unwrap(),
            Command::Pause(false)
        ));
    }

    #[test]
    fn timeline_and_standalone_seek_clicks_reach_the_correct_clock() {
        for timeline in [true, false] {
            let (mut preview, commands) = ready_preview();
            if timeline {
                preview.segment = Some("scene".into());
                preview.timeline_playing = Some(false);
            }
            let ctx = egui::Context::default();
            let seek = std::cell::Cell::new(egui::Rect::NOTHING);
            let mut frame = |events| {
                let mut actions = Actions::default();
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            Vec2::new(800., 600.),
                        )),
                        events,
                        focused: true,
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            if timeline {
                                let result = preview.show_timeline(
                                    ui,
                                    "fixture.mp4",
                                    Vec2::new(320., 180.),
                                    PlaybackControl {
                                        segment: "scene",
                                        source_start: 0.,
                                        position: 4.,
                                        playing: false,
                                        seek: false,
                                    },
                                    Transport {
                                        position: 4.,
                                        duration: 180.,
                                        playing: false,
                                    },
                                );
                                actions = result.actions;
                                seek.set(sequencer_seek_rect(result.picture_rect, ui.spacing().item_spacing.y));
                            } else {
                                let result = preview.show_inner(
                                    ui,
                                    "fixture.mp4",
                                    Vec2::new(320., 180.),
                                    None,
                                    None,
                                    Presentation::Standard,
                                );
                                seek.set(controls::seek_rect(result.picture_rect));
                            }
                        });
                    },
                );
                actions
            };
            frame(vec![]);
            let track = seek.get();
            let pos = egui::Pos2::new(track.left() + track.width() * 0.75, track.center().y);
            let actions = frame(vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
            if timeline {
                assert!(actions
                    .seek
                    .is_some_and(|position| position > 120. && position < 150.));
                assert!(
                    commands.try_recv().is_err(),
                    "whole-cut UI seeks must return to the host without a decoder command"
                );
            } else {
                assert_eq!(actions, Actions::default());
                assert!(
                    matches!(commands.try_recv().unwrap(), Command::Seek(position) if position > 8. && position < 10.)
                );
            }
        }
    }

    #[test]
    fn a_still_transport_does_not_start_a_decoder() {
        let mut preview = VideoPreview::default();
        let ctx = egui::Context::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.allocate_exact_size(Vec2::new(320., 180.), egui::Sense::hover());
                assert_eq!(
                    preview.show_timeline_bar(
                        ui,
                        320.,
                        Transport {
                            position: 4.,
                            duration: 180.,
                            playing: false
                        }
                    ),
                    Actions::default()
                );
            });
        });
        assert!(preview.worker.is_none());
        assert!(preview.source.is_none());
    }

    fn wait(worker: &Worker, predicate: impl Fn(&Snapshot) -> bool) -> Snapshot {
        let start = Instant::now();
        loop {
            let state = worker.shared.lock().unwrap().clone();
            assert!(state.error.is_none(), "{:?}", state.error);
            if predicate(&state) {
                return state;
            }
            assert!(
                start.elapsed() < Duration::from_secs(8),
                "preview timed out: {} / {}",
                state.position,
                state.duration
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    #[test]
    fn concept_audio_audition_loads_and_plays_without_a_video_frame() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("audition.wav");
        assert!(std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-f", "lavfi", "-i", "sine=duration=1.0"])
            .arg(&path)
            .status().unwrap().success());
        let worker = Worker::spawn(egui::Context::default(), Some("null".into()));
        worker.tx.send(Command::LoadAudio(path.clone(), 1, false)).unwrap();
        let loaded = wait(&worker, |s| s.token == 1 && !s.loading && s.duration > 0.9);
        assert!(loaded.paused && loaded.frame.is_none());
        worker.tx.send(Command::Pause(false)).unwrap();
        let playing = wait(&worker, |s| s.token == 1 && s.position > 0.1);
        assert!(playing.frame.is_none());
        worker.tx.send(Command::LoadAudio(path, 2, true)).unwrap();
        let inline = wait(&worker, |s| s.token == 2 && !s.paused && s.position > 0.1);
        assert!(inline.frame.is_none());
        worker.tx.send(Command::Pause(true)).unwrap();
        wait(&worker, |s| s.token == 2 && s.paused);
    }

    #[test]
    fn real_video_decodes_plays_seeks_and_switches_without_blocking_the_ui() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sample.mp4");
        assert!(std::process::Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=320x176:rate=24",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:sample_rate=44100",
                "-t",
                "3",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac"
            ])
            .arg(&path)
            .status()
            .unwrap()
            .success());
        let worker = Worker::spawn(egui::Context::default(), Some("null".into()));
        worker.tx.send(Command::Load(path.clone(), 1)).unwrap();
        let loaded = wait(&worker, |s| {
            s.token == 1 && s.frame.is_some() && s.duration > 2.9
        });
        assert!(loaded.paused);
        let frame = loaded.frame.unwrap();
        assert_eq!(frame.pixels.len(), frame.size[0] * frame.size[1] * 4);
        assert!(frame
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[0] > 30 || p[1] > 30 || p[2] > 30));
        worker.tx.send(Command::Pause(false)).unwrap();
        let playing = wait(&worker, |s| {
            s.position > 0.25
                && !s.paused
                && s.frame
                    .as_ref()
                    .is_some_and(|f| f.sequence > frame.sequence + 2)
        });
        assert_ne!(
            &*playing.frame.unwrap().pixels,
            &*frame.pixels,
            "playback must advance decoded pictures, not just its clock"
        );
        worker.tx.send(Command::Pause(true)).unwrap();
        wait(&worker, |s| s.paused);
        worker.tx.send(Command::Seek(1.8)).unwrap();
        wait(&worker, |s| (s.position - 1.8).abs() < 0.2);
        worker.tx.send(Command::Mute(true)).unwrap();
        wait(&worker, |s| s.muted);
        worker.tx.send(Command::Load(path, 2)).unwrap();
        let switched = wait(&worker, |s| s.token == 2 && s.frame.is_some() && s.paused);
        assert!(switched.position < 0.2);
    }
    #[test]
    fn missing_media_reports_an_error_instead_of_waiting_on_the_ui() {
        let worker = Worker::spawn(egui::Context::default(), Some("null".into()));
        worker
            .tx
            .send(Command::Load(
                PathBuf::from("/missing/storycraft-clip.mp4"),
                9,
            ))
            .unwrap();
        let start = Instant::now();
        while worker.shared.lock().unwrap().error.is_none() {
            assert!(start.elapsed() < Duration::from_secs(4));
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(worker
            .shared
            .lock()
            .unwrap()
            .error
            .as_ref()
            .unwrap()
            .contains("missing"));
    }
    #[test]
    fn a_missing_source_stops_the_previous_clip_and_can_be_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sample.mp4");
        assert!(std::process::Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=320x176:rate=24",
                "-t",
                "3",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p"
            ])
            .arg(&path)
            .status()
            .unwrap()
            .success());
        let worker = Worker::spawn(egui::Context::default(), Some("null".into()));
        worker.tx.send(Command::Load(path.clone(), 1)).unwrap();
        wait(&worker, |s| s.token == 1 && s.frame.is_some());
        worker.tx.send(Command::Mute(true)).unwrap();
        wait(&worker, |s| s.muted);
        worker.tx.send(Command::Pause(false)).unwrap();
        wait(&worker, |s| s.position > 0.2 && !s.paused);
        worker
            .tx
            .send(Command::Load(dir.path().join("missing.mp4"), 2))
            .unwrap();
        let started = Instant::now();
        while worker.shared.lock().unwrap().error.is_none() {
            assert!(started.elapsed() < Duration::from_secs(4));
            std::thread::sleep(Duration::from_millis(10));
        }
        std::thread::sleep(Duration::from_millis(400));
        let missing = worker.shared.lock().unwrap().clone();
        assert_eq!(missing.token, 2);
        assert!(missing.frame.is_none());
        assert!(
            missing.position < 0.05,
            "the old clip must not continue playing after source failure: {}",
            missing.position
        );
        worker.tx.send(Command::Load(path, 3)).unwrap();
        let started = Instant::now();
        while worker.shared.lock().unwrap().token != 3 {
            assert!(started.elapsed() < Duration::from_secs(4));
            std::thread::sleep(Duration::from_millis(10));
        }
        let recovered = wait(&worker, |s| s.token == 3 && s.frame.is_some() && s.paused);
        assert!(
            recovered.muted,
            "source changes must preserve the audio preference"
        );
    }
    #[test]
    fn a_corrupt_video_does_not_prevent_previewing_the_next_clip() {
        let dir = tempfile::tempdir().unwrap();
        let corrupt = dir.path().join("truncated.mp4");
        std::fs::write(&corrupt, b"not a valid mp4 file").unwrap();
        let valid = dir.path().join("valid.mp4");
        assert!(std::process::Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=red:size=320x176:rate=24",
                "-t",
                "1",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p"
            ])
            .arg(&valid)
            .status()
            .unwrap()
            .success());
        let worker = Worker::spawn(egui::Context::default(), Some("null".into()));
        worker.tx.send(Command::Load(corrupt, 1)).unwrap();
        let started = Instant::now();
        while worker.shared.lock().unwrap().error.is_none() {
            assert!(started.elapsed() < Duration::from_secs(4));
            std::thread::sleep(Duration::from_millis(10));
        }
        worker
            .tx
            .send(Command::Load(valid, 2))
            .expect("a per-file decoder error must keep the preview worker available");
        let started = Instant::now();
        while worker.shared.lock().unwrap().token != 2 {
            assert!(started.elapsed() < Duration::from_secs(4));
            std::thread::sleep(Duration::from_millis(10));
        }
        let recovered = wait(&worker, |s| s.token == 2 && s.frame.is_some() && s.paused);
        assert!(recovered.duration > 0.9);
    }

    #[test]
    fn scene_transport_loads_at_the_requested_time_and_preserves_pause_intent() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.mp4");
        assert!(std::process::Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=320x176:rate=24",
                "-t",
                "3",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p"
            ])
            .arg(&path)
            .status()
            .unwrap()
            .success());
        let worker = Worker::spawn(egui::Context::default(), Some("null".into()));
        worker
            .tx
            .send(Command::LoadAt {
                path: path.clone(),
                token: 1,
                position: 0.7,
                playing: true,
            })
            .unwrap();
        let playing = wait(&worker, |s| {
            s.token == 1 && !s.paused && s.position >= 0.7 && s.frame.is_some()
        });
        worker
            .tx
            .send(Command::LoadAt {
                path,
                token: 2,
                position: 1.8,
                playing: false,
            })
            .unwrap();
        let paused = wait(&worker, |s| {
            s.token == 2 && s.paused && (s.position - 1.8).abs() < 0.1 && s.frame.is_some()
        });
        assert!(paused.frame.unwrap().sequence > playing.frame.unwrap().sequence);
        std::thread::sleep(Duration::from_millis(120));
        assert!(worker.shared.lock().unwrap().paused);
    }

    #[test]
    fn pausing_during_load_prevents_delayed_autoplay() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.mp4");
        assert!(std::process::Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=red:size=320x176:rate=24",
                "-t",
                "2",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p"
            ])
            .arg(&path)
            .status()
            .unwrap()
            .success());
        let worker = Worker::spawn(egui::Context::default(), Some("null".into()));
        worker
            .tx
            .send(Command::LoadAt {
                path,
                token: 1,
                position: 0.,
                playing: true,
            })
            .unwrap();
        worker.tx.send(Command::Pause(true)).unwrap();
        wait(&worker, |s| s.token == 1 && s.frame.is_some());
        std::thread::sleep(Duration::from_millis(150));
        let state = worker.shared.lock().unwrap().clone();
        assert!(
            state.paused,
            "an explicit pause while loading must override the original autoplay request"
        );
        assert!(state.position < 0.05);
    }
}
