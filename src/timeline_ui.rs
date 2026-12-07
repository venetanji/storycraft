use super::*;
use crate::sequence::{AudioPlacement, AudioRole, AudioScope};

const PX_PER_FRAME: f32 = 2.5;
const HEADER: f32 = 27.;
const ROW: f32 = 32.;
const LABEL: f32 = 89.;
const MIN_HIT_WIDTH: f32 = 14.;
const ORANGE: Color32 = Color32::from_rgb(255, 186, 106);

#[derive(Default)]
pub(super) struct Tracks {
    pub(super) selected_audio: Option<String>,
    pub(super) drag: Option<Drag>,
    pub(super) gap_edit: Option<(String, u64, u64)>,
    pub(super) audio_edit: Option<AudioDraft>,
}

pub(super) struct AudioDraft {
    placement: AudioPlacement,
    start: u64,
    frames: u64,
}

impl AudioDraft {
    fn new(placement: AudioPlacement) -> Self {
        Self {
            start: placement.start,
            frames: placement.frames,
            placement,
        }
    }
}

#[derive(Clone)]
enum Target {
    Picture(usize),
    ResizeGap(usize),
    Audio(AudioPlacement),
    Ruler,
}

pub(super) struct Drag {
    target: Target,
    revision: String,
    grab: f64,
}

enum Edit {
    AddGap,
    AddAudio(Asset, AudioRole, Option<u64>),
    MovePicture(usize, usize),
    ResizeGap(usize, u64),
    MoveAudio(AudioPlacement, u64),
}

struct TakeDrag {
    asset: String,
    scope: String,
}

struct AudioRow<'a> {
    clip: &'a AudioPlacement,
    name: &'a str,
    row: usize,
}

fn pack_audio<'a>(
    audio: &'a [(&AudioPlacement, &str)],
    role: AudioRole,
) -> (Vec<AudioRow<'a>>, usize) {
    let mut ends = Vec::new();
    let mut clips: Vec<_> = audio.iter().filter(|(c, _)| c.role == role).collect();
    clips.sort_by_key(|(clip, _)| (clip.start, &clip.id));
    let rows = clips
        .into_iter()
        .map(|&(clip, name)| {
            let row = ends
                .iter()
                .position(|&end| end <= clip.start)
                .unwrap_or(ends.len());
            let end = clip
                .end()
                .max(clip.start + (MIN_HIT_WIDTH / PX_PER_FRAME).ceil() as u64);
            if row == ends.len() {
                ends.push(end);
            } else {
                ends[row] = end;
            }
            AudioRow { clip, name, row }
        })
        .collect();
    (rows, ends.len().max(1))
}

fn audio_button(
    ui: &mut egui::Ui,
    scope: &str,
    assets: &[Asset],
    role: AudioRole,
    enabled: bool,
) -> Option<Edit> {
    let label = match role {
        AudioRole::Voice => "Add Voice…",
        AudioRole::Effect => "Add SFX…",
    };
    let mut edit = None;
    ui.add_enabled_ui(enabled, |ui| {
        ui.menu_button(label, |ui| {
            if assets.is_empty() {
                ui.label("Import a WAV, MP3 or FLAC file, or make a take in Concepts.");
            }
            egui::ScrollArea::vertical()
                .max_height(220.)
                .show(ui, |ui| {
                    for asset in assets {
                        ui.push_id(&asset.id, |ui| {
                            let take = ui
                                .add(
                                    egui::Button::new(&asset.name)
                                        .sense(egui::Sense::click_and_drag()),
                                )
                                .on_hover_text(
                                    "Click to place at the playhead, or drag to an audio lane",
                                );
                            take.dnd_set_drag_payload(TakeDrag {
                                asset: asset.id.clone(),
                                scope: scope.into(),
                            });
                            if take.clicked() {
                                edit = Some(Edit::AddAudio(asset.clone(), role, None));
                                ui.close_menu();
                            }
                        });
                    }
                });
        })
        .response
        .on_hover_text("Place a saved take at the playhead");
    });
    edit
}

impl App {
    fn audio_scope(&self) -> AudioScope {
        match &self.selected_scene {
            Some(scene) => AudioScope::Scene(scene.clone()),
            None => AudioScope::Collection(self.collection.clone()),
        }
    }

    pub(super) fn scoped_audio(&self) -> impl Iterator<Item = &AudioPlacement> {
        let scope = self.audio_scope();
        self.p()
            .edit_audio
            .iter()
            .filter(move |clip| clip.scope == scope)
    }

    pub(super) fn move_picture(
        &mut self,
        cut: &sequence::Timeline,
        from: usize,
        to: usize,
    ) -> bool {
        if from == to {
            return false;
        }
        self.select_picture(&cut.clips[from]);
        let visible: HashSet<_> = cut.clips.iter().map(|clip| clip.shot_id.as_str()).collect();
        self.edit_cut(|project| {
            // Permute only the visible slots so that a scene filter leaves
            // every hidden shot at its original index.
            let mut slots: Vec<_> = project
                .shots
                .iter_mut()
                .filter(|shot| visible.contains(shot.id.as_str()))
                .collect();
            let mut ordered: Vec<_> = slots.iter().map(|s| (**s).clone()).collect();
            let clip = ordered.remove(from);
            ordered.insert(to, clip);
            for (slot, shot) in slots.iter_mut().zip(ordered) {
                **slot = shot;
            }
        })
    }

    fn add_gap(&mut self, cut: &sequence::Timeline) -> bool {
        let boundary = sequence::nearest_boundary(cut, self.playhead * FPS);
        let next = cut.clips.get(boundary);
        let anchor = next.or_else(|| cut.clips.last());
        let scene = self.selected_scene.clone().or_else(|| {
            self.visible_scenes()
                .into_iter()
                .next()
                .map(|scene| scene.id)
        });
        if anchor.is_none() && scene.is_none() {
            return false;
        }
        let key = id();
        let changed = self.edit_cut(|project| {
            let index = anchor.and_then(|clip| {
                project
                    .shots
                    .iter()
                    .position(|shot| shot.id == clip.shot_id)
            });
            let gap = Shot {
                id: key.clone(),
                scene: index.map_or_else(
                    || scene.unwrap(),
                    |index| project.shots[index].scene.clone(),
                ),
                title: "Black gap".into(),
                duration: 1.,
                black_gap: true,
                ..Default::default()
            };
            let position = index.map_or(project.shots.len(), |i| i + usize::from(next.is_none()));
            project.shots.insert(position, gap);
        });
        if changed {
            self.sequence_editor.clip = Some(key);
            self.sequence_editor.tracks.selected_audio = None;
            self.seek_sequence(next.map_or(cut.duration, |clip| clip.start));
        }
        changed
    }

    fn resize_gap(&mut self, clip: &sequence::Clip, frames: u64) -> bool {
        if frames == clip.frames {
            return false;
        }
        self.edit_cut(|p| {
            let shot = p
                .shots
                .iter_mut()
                .find(|shot| shot.id == clip.shot_id)
                .unwrap();
            shot.duration = (frames as f64 / FPS) as f32;
        })
    }

    fn add_timeline_audio(&mut self, asset: &Asset, role: AudioRole, start: u64) -> bool {
        self.add_audio_in_scope(asset, role, start, self.audio_scope())
    }

    pub(crate) fn add_scene_audio(&mut self, scene: &str, asset: &Asset, role: AudioRole) -> bool {
        if !self.p().scenes.iter().any(|s| s.id == scene) {
            return false;
        }
        self.add_audio_in_scope(asset, role, 0, AudioScope::Scene(scene.into()))
    }

    fn add_audio_in_scope(
        &mut self, asset: &Asset, role: AudioRole, start: u64, scope: AudioScope,
    ) -> bool {
        let media = filmcraft::managed_audio(&self.root, asset).and_then(|path| {
            let sha = filmcraft::verify_audio(&path, asset, asset.sha256.as_deref())?;
            Ok((sha, filmcraft::audio_frames(&path, asset)?))
        });
        let (sha256, frames) = match media {
            Ok(verified) => verified,
            Err(error) => {
                self.notice = error.to_string();
                return false;
            }
        };
        let clip = AudioPlacement {
            id: id(),
            scope,
            asset_id: asset.id.clone(),
            sha256,
            role,
            start,
            frames,
            source_frames: frames,
        };
        let key = clip.id.clone();
        if self.edit_cut(|p| p.edit_audio.push(clip)) {
            self.sequence_editor.tracks.selected_audio = Some(key);
            true
        } else {
            false
        }
    }

    fn move_timeline_audio(&mut self, clip: &AudioPlacement, start: u64) -> bool {
        self.update_timeline_audio(clip, start, clip.frames)
    }

    fn update_timeline_audio(&mut self, clip: &AudioPlacement, start: u64, frames: u64) -> bool {
        if start == clip.start && frames == clip.frames {
            return false;
        }
        if !self.scoped_audio().any(|current| current == clip) {
            self.notice = "This audio clip changed. Select it again.".into();
            return false;
        }
        self.edit_cut(|p| {
            let saved = p.edit_audio.iter_mut().find(|c| c.id == clip.id).unwrap();
            saved.start = start;
            saved.frames = frames;
        })
    }

    pub(super) fn sequence_audio_inspector(
        &mut self,
        ui: &mut egui::Ui,
        cut: &sequence::Timeline,
    ) -> bool {
        let Some(key) = self.sequence_editor.tracks.selected_audio.clone() else {
            return false;
        };
        let Some(clip) = self.scoped_audio().find(|c| c.id == key).cloned() else {
            self.sequence_editor.tracks.selected_audio = None;
            return false;
        };
        let max = sequence::cut_frames(cut)
            .saturating_sub(1)
            .min(sequence::MAX_EDIT_FRAME - 1);
        let name = self
            .p()
            .assets
            .iter()
            .find(|asset| asset.id == clip.asset_id)
            .map_or("Unavailable take", |asset| asset.name.as_str())
            .to_owned();
        let entry = self
            .sequence_editor
            .tracks
            .audio_edit
            .get_or_insert_with(|| AudioDraft::new(clip.clone()));
        if entry.placement != clip {
            *entry = AudioDraft::new(clip.clone());
        }
        let mut apply = false;
        let mut remove = false;
        ui.horizontal_wrapped(|ui| {
            ui.strong(name);
            ui.add(
                egui::DragValue::new(&mut entry.start)
                    .range(0..=max)
                    .clamp_existing_to_range(false)
                    .prefix("Start frame "),
            );
            ui.add(
                egui::DragValue::new(&mut entry.frames)
                    .range(1..=clip.source_frames)
                    .prefix("Length ")
                    .suffix(" frames"),
            );
            apply = ui
                .add_enabled(
                    entry.start != clip.start || entry.frames != clip.frames,
                    egui::Button::new("Apply audio edit"),
                )
                .clicked();
            remove = ui.button("Remove audio clip").clicked();
        });
        let start = entry.start;
        let frames = entry.frames;
        if apply {
            self.update_timeline_audio(&clip, start, frames);
        }
        if remove && self.edit_cut(|p| p.edit_audio.retain(|c| c.id != key)) {
            self.sequence_editor.tracks.selected_audio = None;
        }
        true
    }

    pub(super) fn sequence_gap_inspector(&mut self, ui: &mut egui::Ui, clip: &sequence::Clip) {
        let field = self
            .sequence_editor
            .tracks
            .gap_edit
            .get_or_insert_with(|| (clip.shot_id.clone(), clip.frames, clip.frames));
        if field.0 != clip.shot_id || field.1 != clip.frames {
            *field = (clip.shot_id.clone(), clip.frames, clip.frames);
        }
        let mut apply = false;
        let mut remove = false;
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::DragValue::new(&mut field.2)
                    .range(1..=sequence::MAX_EDIT_FRAME)
                    .suffix(" frames"),
            );
            apply = ui
                .add_enabled(field.2 != clip.frames, egui::Button::new("Set duration"))
                .clicked();
            remove = ui.button("Remove gap").clicked();
        });
        let frames = field.2;
        if apply {
            self.resize_gap(clip, frames);
        }
        if remove && self.edit_cut(|p| p.shots.retain(|s| s.id != clip.shot_id)) {
            self.sequence_editor.clip = None;
        }
    }

    pub(super) fn sequence_tracks(&mut self, ui: &mut egui::Ui, cut: &sequence::Timeline) -> bool {
        ui.separator();
        let last = sequence::cut_frames(cut);
        let mut edit = None;
        let audio: Vec<_> = self.scoped_audio().cloned().collect();
        let assets: Vec<_> = self
            .p()
            .assets
            .iter()
            .filter(|asset| asset.kind == Kind::Audio)
            .cloned()
            .collect();
        ui.horizontal_wrapped(|ui| {
            let has_scene = !cut.clips.is_empty()
                || self.visible_scenes().into_iter().any(|scene| {
                    self.selected_scene
                        .as_ref()
                        .is_none_or(|id| *id == scene.id)
                });
            if ui
                .add_enabled(has_scene, egui::Button::new("Add black gap"))
                .on_hover_text("Insert one second at the cut nearest the playhead")
                .clicked()
            {
                edit = Some(Edit::AddGap);
            }
            for role in [AudioRole::Voice, AudioRole::Effect] {
                if let Some(add) = audio_button(ui, &self.sequence_scope, &assets, role, last > 0) {
                    edit = Some(add);
                }
            }
            for (label, delta) in [("−1 frame", -1.), ("+1 frame", 1.)] {
                if ui.small_button(label).clicked() {
                    self.play = false;
                    self.seek_sequence(
                        ((frame(self.playhead) as f64 + delta) / FPS).clamp(0., cut.duration),
                    );
                }
            }
            ui.monospace(format!(
                "F{:05} / F{last:05} · 24 fps",
                frame(self.playhead)
            ));
        });
        ui.weak(if self.selected_scene.is_some() {
            "Scene audio stays at its frame when picture moves."
        } else {
            "Collection audio stays at its frame when picture moves."
        });
        if audio.iter().any(|c| c.end() > last) {
            ui.weak("Audio beyond picture end is held in the cut for later edits.");
        }
        let audio: Vec<_> = audio
            .iter()
            .map(|clip| {
                let label = assets
                    .iter()
                    .find(|asset| asset.id == clip.asset_id)
                    .map_or("Unavailable take", |asset| asset.name.as_str());
                (clip, label)
            })
            .collect();
        let (voice, voice_rows) = pack_audio(&audio, AudioRole::Voice);
        let (effects, effect_rows) = pack_audio(&audio, AudioRole::Effect);
        let height = HEADER + ROW * (1 + voice_rows + effect_rows) as f32;
        let total_frames = audio
            .iter()
            .map(|(clip, _)| clip.end())
            .max()
            .unwrap_or(0)
            .max(last);
        let revision = revision(&self.sequence_scope, cut);
        ui.horizontal_top(|ui| {
            let (labels, _) =
                ui.allocate_exact_size(Vec2::new(LABEL, height), egui::Sense::hover());
            ui.painter().rect_filled(labels, 4., Color32::from_gray(34));
            for (label, index) in [("V1 Picture", 0), ("Voice", 1), ("SFX", 1 + voice_rows)] {
                ui.painter().text(
                    labels.left_top() + Vec2::new(8., HEADER + (index as f32 + 0.5) * ROW),
                    egui::Align2::LEFT_CENTER,
                    label,
                    egui::FontId::proportional(12.),
                    Color32::LIGHT_GRAY,
                );
            }
            let viewport_width = ui.available_width().max(36.);
            egui::ScrollArea::horizontal()
                .id_salt(("tracks", &self.sequence_scope))
                .max_width(viewport_width)
                .auto_shrink([false, true])
                .drag_to_scroll(false)
                .show(ui, |ui| {
                    let width = (total_frames as f32 * PX_PER_FRAME + 24.).max(viewport_width - 1.);
                    let (plot, _) =
                        ui.allocate_exact_size(Vec2::new(width, height), egui::Sense::hover());
                    let row_top = |row| plot.top() + HEADER + ROW * row as f32;
                    let x = |frame: u64| plot.left() + frame as f32 * PX_PER_FRAME;
                    let at = |pos: Pos2| f64::from((pos.x - plot.left()) / PX_PER_FRAME);
                    let paint = ui.painter_at(plot);
                    paint.rect_filled(plot, 4., Color32::from_gray(25));
                    let visible = ui.clip_rect().intersect(plot);
                    let ruler = Rect::from_min_max(plot.min, Pos2::new(plot.right(), row_top(0)));
                    paint.rect_filled(ruler, 0., Color32::from_gray(40));
                    for row in [0, 1, 1 + voice_rows, 1 + voice_rows + effect_rows] {
                        paint.hline(
                            plot.x_range(),
                            row_top(row),
                            egui::Stroke::new(1.0f32, Color32::from_gray(53)),
                        );
                    }
                    let first_tick = ((visible.left() - plot.left()).max(0.)
                        / (FPS as f32 * PX_PER_FRAME)) as u64;
                    let last_tick = ((visible.right() - plot.left()).max(0.)
                        / (FPS as f32 * PX_PER_FRAME)) as u64;
                    for second in first_tick..=last_tick {
                        let tick = x(second * FPS as u64);
                        paint.line_segment(
                            [
                                Pos2::new(tick, ruler.bottom() - 6.),
                                Pos2::new(tick, ruler.bottom()),
                            ],
                            egui::Stroke::new(1.0f32, Color32::GRAY),
                        );
                        paint.text(
                            Pos2::new(tick + 3., ruler.center().y),
                            egui::Align2::LEFT_CENTER,
                            format!("{}:{:02}", second / 60, second % 60),
                            egui::FontId::monospace(10.),
                            Color32::LIGHT_GRAY,
                        );
                    }
                    let ruler_hit =
                        ui.interact(ruler, ui.id().with("ruler"), egui::Sense::click_and_drag());
                    if ruler_hit.clicked() {
                        if let Some(pos) = ruler_hit.interact_pointer_pos() {
                            self.play = false;
                            self.seek_sequence(at(pos).round().clamp(0., last as f64) / FPS);
                        }
                    }
                    if ruler_hit.drag_started() {
                        self.sequence_editor.tracks.drag = Some(Drag {
                            target: Target::Ruler,
                            revision: revision.clone(),
                            grab: 0.,
                        });
                    }
                    for (index, clip) in cut.clips.iter().enumerate() {
                        let rect = Rect::from_min_max(
                            Pos2::new(x(clip.start_frame), row_top(0) + 3.),
                            Pos2::new(x(clip.start_frame + clip.frames), row_top(1) - 3.),
                        );
                        let hit = paint_clip(
                            ui,
                            rect,
                            ("picture", &clip.shot_id),
                            &clip.title,
                            if clip.black_gap {
                                Color32::from_gray(10)
                            } else {
                                Color32::from_rgb(49, 78, 112)
                            },
                            self.sequence_editor.tracks.selected_audio.is_none()
                                && self.sequence_editor.clip.as_deref() == Some(&clip.shot_id),
                        );
                        if hit.clicked() || hit.drag_started() {
                            self.select_picture(clip);
                        }
                        if hit.drag_started() {
                            let grab = pointer_start(ui, &hit)
                                .map_or(0., |p| at(p) - clip.start_frame as f64);
                            self.sequence_editor.tracks.drag = Some(Drag {
                                target: Target::Picture(index),
                                revision: revision.clone(),
                                grab,
                            });
                        }
                        if clip.black_gap {
                            let handle = Rect::from_center_size(
                                rect.right_center() - Vec2::new(3., 0.),
                                Vec2::new(10., ROW - 6.),
                            );
                            let handle_hit = ui
                                .interact(
                                    handle,
                                    ui.id().with(("resize-gap", &clip.shot_id)),
                                    egui::Sense::drag(),
                                )
                                .on_hover_cursor(egui::CursorIcon::ResizeHorizontal)
                                .on_hover_text("Resize gap");
                            paint.vline(
                                handle.center().x,
                                handle.y_range().shrink(6.),
                                egui::Stroke::new(2.0f32, Color32::GRAY),
                            );
                            if handle_hit.drag_started() {
                                self.select_picture(clip);
                                let grab = pointer_start(ui, &handle_hit).map_or(0., |p| {
                                    at(p) - (clip.start_frame + clip.frames) as f64
                                });
                                self.sequence_editor.tracks.drag = Some(Drag {
                                    target: Target::ResizeGap(index),
                                    revision: revision.clone(),
                                    grab,
                                });
                            }
                        }
                    }
                    for (rows, base, fill) in [
                        (&voice, 1, Color32::from_rgb(87, 58, 120)),
                        (&effects, 1 + voice_rows, Color32::from_rgb(37, 97, 80)),
                    ] {
                        for row in rows {
                            let top = row_top(base + row.row);
                            let rect = Rect::from_min_max(
                                Pos2::new(x(row.clip.start), top + 3.),
                                Pos2::new(x(row.clip.end()), top + ROW - 3.),
                            );
                            let hit = paint_clip(
                                ui,
                                rect,
                                ("audio", &row.clip.id),
                                row.name,
                                fill,
                                self.sequence_editor.tracks.selected_audio.as_ref()
                                    == Some(&row.clip.id),
                            );
                            if hit.clicked() || hit.drag_started() {
                                self.sequence_editor.tracks.selected_audio =
                                    Some(row.clip.id.clone());
                            }
                            if hit.drag_started() {
                                let grab = pointer_start(ui, &hit)
                                    .map_or(0., |p| at(p) - row.clip.start as f64);
                                self.sequence_editor.tracks.drag = Some(Drag {
                                    target: Target::Audio(row.clip.clone()),
                                    revision: revision.clone(),
                                    grab,
                                });
                            }
                        }
                    }
                    if let Some(take) = egui::DragAndDrop::payload::<TakeDrag>(ui.ctx()) {
                        if take.scope == self.sequence_scope && last > 0 {
                            let pos = ui.input(|i| i.pointer.interact_pos());
                            if let Some(pos) =
                                pos.filter(|p| visible.contains(*p) && p.y >= row_top(1))
                            {
                                let role = if pos.y < row_top(1 + voice_rows) {
                                    AudioRole::Voice
                                } else {
                                    AudioRole::Effect
                                };
                                let start = sequence::snapped_audio_start(cut, at(pos), 2.);
                                paint.vline(
                                    x(start),
                                    row_top(1)..=plot.bottom(),
                                    egui::Stroke::new(2.0f32, ORANGE),
                                );
                                if ui.input(|i| i.pointer.primary_released()) {
                                    let _ = egui::DragAndDrop::take_payload::<TakeDrag>(ui.ctx());
                                    if let Some(asset) =
                                        assets.iter().find(|asset| asset.id == take.asset)
                                    {
                                        edit =
                                            Some(Edit::AddAudio(asset.clone(), role, Some(start)));
                                    }
                                }
                            }
                        }
                    }
                    paint.vline(
                        x(last),
                        plot.y_range(),
                        egui::Stroke::new(1.0f32, Color32::from_gray(99)),
                    );
                    paint.vline(
                        x(frame(self.playhead)),
                        plot.y_range(),
                        egui::Stroke::new(1.5f32, ORANGE),
                    );
                    let pointer = ui.input(|i| {
                        (
                            i.pointer.interact_pos(),
                            i.pointer.primary_down(),
                            i.key_pressed(egui::Key::Escape),
                        )
                    });
                    if let Some(drag) = self.sequence_editor.tracks.drag.take() {
                        if drag.revision != revision {
                            self.notice =
                                "The cut changed during this drag. Try the edit again.".into();
                        } else if let (Some(pos), _, false) = pointer {
                            let position = at(pos);
                            let proposed = match &drag.target {
                                Target::Picture(from) => {
                                    let clip = &cut.clips[*from];
                                    let center = position - drag.grab + clip.frames as f64 * 0.5;
                                    let boundary = sequence::nearest_boundary(cut, center);
                                    let to = boundary - usize::from(*from < boundary);
                                    let mark =
                                        cut.clips.get(boundary).map_or(last, |c| c.start_frame);
                                    paint.vline(
                                        x(mark),
                                        row_top(0)..=row_top(1),
                                        egui::Stroke::new(3.0f32, ORANGE),
                                    );
                                    Some(Edit::MovePicture(*from, to))
                                }
                                Target::ResizeGap(index) => {
                                    let clip = &cut.clips[*index];
                                    let frames = ((position - drag.grab).round()
                                        - clip.start_frame as f64)
                                        .clamp(1., sequence::MAX_EDIT_FRAME as f64)
                                        as u64;
                                    ghost(
                                        &paint,
                                        x(clip.start_frame),
                                        x(clip.start_frame + frames),
                                        row_top(0),
                                    );
                                    Some(Edit::ResizeGap(*index, frames))
                                }
                                Target::Audio(clip) => {
                                    let start = sequence::snapped_audio_start(
                                        cut,
                                        position - drag.grab,
                                        2.,
                                    );
                                    let (rows, base) = match clip.role {
                                        AudioRole::Voice => (&voice, 1),
                                        AudioRole::Effect => (&effects, 1 + voice_rows),
                                    };
                                    if let Some(row) = rows.iter().find(|r| r.clip.id == clip.id) {
                                        ghost(
                                            &paint,
                                            x(start),
                                            x(start + clip.frames),
                                            row_top(base + row.row),
                                        );
                                    }
                                    Some(Edit::MoveAudio(clip.clone(), start))
                                }
                                Target::Ruler => {
                                    self.play = false;
                                    self.seek_sequence(
                                        position.round().clamp(0., last as f64) / FPS,
                                    );
                                    None
                                }
                            };
                            if pointer.1 {
                                if pos.x > visible.right() - 15. || pos.x < visible.left() + 15. {
                                    let delta = if pos.x > visible.right() - 15. {
                                        22.
                                    } else {
                                        -22.
                                    };
                                    let target = Pos2::new(
                                        (pos.x + delta).clamp(plot.left(), plot.right()),
                                        ruler.center().y,
                                    );
                                    ui.scroll_to_rect_animation(
                                        Rect::from_center_size(target, Vec2::splat(1.)),
                                        None,
                                        egui::style::ScrollAnimation::none(),
                                    );
                                    ui.ctx().request_repaint_after(
                                        std::time::Duration::from_millis(30),
                                    );
                                }
                                self.sequence_editor.tracks.drag = Some(drag);
                            } else if pos.y >= plot.top() && pos.y <= plot.bottom() {
                                edit = proposed.or_else(|| edit.take());
                            }
                        }
                    }
                });
        });
        match edit {
            Some(Edit::AddGap) => self.add_gap(cut),
            Some(Edit::AddAudio(asset, role, start)) => {
                let start = start
                    .unwrap_or_else(|| sequence::snapped_audio_start(cut, self.playhead * FPS, 0.));
                self.add_timeline_audio(&asset, role, start)
            }
            Some(Edit::MovePicture(from, to)) => self.move_picture(cut, from, to),
            Some(Edit::ResizeGap(index, frames)) => self.resize_gap(&cut.clips[index], frames),
            Some(Edit::MoveAudio(clip, start)) => self.move_timeline_audio(&clip, start),
            None => false,
        }
    }
}

fn pointer_start(ui: &egui::Ui, response: &egui::Response) -> Option<Pos2> {
    ui.input(|i| i.pointer.press_origin())
        .or(response.interact_pointer_pos())
}

fn paint_clip(
    ui: &egui::Ui,
    rect: Rect,
    id: impl Hash,
    text: &str,
    fill: Color32,
    selected: bool,
) -> egui::Response {
    let hit = Rect::from_center_size(
        rect.center(),
        Vec2::new(rect.width().max(MIN_HIT_WIDTH), rect.height()),
    );
    let response = ui
        .interact(hit, ui.id().with(id), egui::Sense::click_and_drag())
        .on_hover_cursor(egui::CursorIcon::Grab)
        .on_hover_text(text);
    let painter = ui.painter_at(rect);
    painter.rect_filled(
        rect,
        3.,
        if response.hovered() {
            fill.gamma_multiply(1.2)
        } else {
            fill
        },
    );
    if selected {
        painter.rect_stroke(
            rect,
            3.,
            egui::Stroke::new(1.5f32, ORANGE),
            egui::StrokeKind::Inside,
        );
    }
    if rect.width() >= 22. && ui.is_rect_visible(rect) {
        painter.text(
            rect.left_center() + Vec2::new(5., 0.),
            egui::Align2::LEFT_CENTER,
            text,
            egui::FontId::proportional(11.),
            Color32::WHITE,
        );
    }
    response
}

fn ghost(paint: &egui::Painter, from: f32, to: f32, y: f32) {
    let rect = Rect::from_min_max(Pos2::new(from, y + 3.), Pos2::new(to, y + ROW - 3.));
    paint.rect_stroke(
        rect,
        3.,
        egui::Stroke::new(2.0f32, ORANGE),
        egui::StrokeKind::Inside,
    );
}
