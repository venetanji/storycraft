//! Native, non-destructive picture cut and a per-shot dialogue alternate.
use super::*;
use serde_json::{json, Value};
use std::hash::{DefaultHasher, Hash, Hasher};

const FPS: f64 = sequence::FPS;

#[path = "timeline_ui.rs"]
mod timeline_ui;

#[derive(Default)]
pub(super) struct Editor {
    clip: Option<String>,
    trim: Option<Trim>,
    dialogue: Option<Dialogue>,
    export: Option<String>,
    movie: Option<String>,
    history: CutHistory,
    tracks: timeline_ui::Tracks,
    pub(super) mixer: preview::TimelineAudio,
    pub(super) filmcraft_result: Option<PathBuf>,
}

#[derive(Default)]
struct CutHistory {
    project: String,
    undo: Vec<CutChange>,
    redo: Vec<CutChange>,
}

#[derive(Clone)]
struct CutSnapshot {
    shots: Vec<Shot>,
    nodes: Vec<Node>,
    edges: Vec<(String, String)>,
    audio: Vec<sequence::AudioPlacement>,
}

impl CutSnapshot {
    fn capture(project: &Project) -> Self {
        Self {
            shots: project.shots.clone(),
            nodes: project.nodes.clone(),
            edges: project.edges.clone(),
            audio: project.edit_audio.clone(),
        }
    }

    fn same_structure(&self, other: &Self) -> bool {
        self.shots.len() == other.shots.len()
            && self
                .shots
                .iter()
                .all(|s| other.shots.iter().any(|a| a.id == s.id))
            && self.nodes.len() == other.nodes.len()
            && self
                .nodes
                .iter()
                .all(|n| other.nodes.iter().any(|a| a.id == n.id))
    }
}

#[derive(Clone)]
struct CutChange {
    before: CutSnapshot,
    after: CutSnapshot,
    selected: Option<String>,
}

fn restore_cut(
    project: &mut Project,
    expected: &CutSnapshot,
    desired: &CutSnapshot,
) -> Result<(), String> {
    let conflict = "The cut changed outside this edit. Undo the newer change first.";
    if expected.audio != desired.audio {
        if project.edit_audio != expected.audio {
            return Err(conflict.into());
        }
        project.edit_audio.clone_from(&desired.audio);
    }
    let common = |shots: &[Shot]| {
        shots
            .iter()
            .filter(|s| {
                expected.shots.iter().any(|a| a.id == s.id)
                    && desired.shots.iter().any(|a| a.id == s.id)
            })
            .map(|s| s.id.clone())
            .collect::<Vec<_>>()
    };
    let expected_order = common(&expected.shots);
    let desired_order = common(&desired.shots);
    if expected_order != desired_order && common(&project.shots) != expected_order {
        return Err(conflict.into());
    }
    for old in &expected.shots {
        let next = desired.shots.iter().find(|s| s.id == old.id);
        if let Some(next) = next {
            let old_id = old.id.clone();
            let old = serde_json::to_value(old).map_err(|e| e.to_string())?;
            let next = serde_json::to_value(next).map_err(|e| e.to_string())?;
            let keys = old
                .as_object()
                .unwrap()
                .keys()
                .chain(next.as_object().unwrap().keys())
                .filter(|key| key.as_str() != "output_assets" && old.get(*key) != next.get(*key))
                .collect::<std::collections::BTreeSet<_>>();
            if keys.is_empty() {
                continue;
            }
            let index = project
                .shots
                .iter()
                .position(|s| s.id == old_id)
                .ok_or(conflict)?;
            let mut current =
                serde_json::to_value(&project.shots[index]).map_err(|e| e.to_string())?;
            for key in keys {
                if current.get(key) != old.get(key) {
                    return Err(conflict.into());
                }
                if let Some(value) = next.get(key) {
                    current[key] = value.clone();
                } else {
                    current.as_object_mut().unwrap().remove(key);
                }
            }
            // Both the outgoing and restored take stay associated with the shot.
            project.remember_shot_outputs(&project.shots[index].id.clone());
            let history = project.shots[index].output_assets.clone();
            project.shots[index] = serde_json::from_value(current).map_err(|e| e.to_string())?;
            project.shots[index].output_assets = history;
            project.remember_shot_outputs(&project.shots[index].id.clone());
        } else {
            let index = project
                .shots
                .iter()
                .position(|s| s.id == old.id)
                .ok_or(conflict)?;
            if project
                .jobs
                .iter()
                .any(|job| job.shot.as_deref() == Some(&old.id))
            {
                return Err("This split shot has generation receipts. Keep it and adjust its source range instead.".into());
            }
            if serde_json::to_value(&project.shots[index]).ok() != serde_json::to_value(old).ok() {
                return Err("The split shot was edited after this cut. Undo those edits before removing it.".into());
            }
            project.shots.remove(index);
        }
    }
    for (index, shot) in desired.shots.iter().enumerate() {
        if expected.shots.iter().any(|s| s.id == shot.id) {
            continue;
        }
        if project.shots.iter().any(|s| s.id == shot.id) {
            return Err(conflict.into());
        }
        let position = desired.shots[..index]
            .iter()
            .rev()
            .find_map(|s| {
                project
                    .shots
                    .iter()
                    .position(|a| a.id == s.id)
                    .map(|i| i + 1)
            })
            .or_else(|| {
                desired.shots[index + 1..]
                    .iter()
                    .find_map(|s| project.shots.iter().position(|a| a.id == s.id))
            })
            .unwrap_or(project.shots.len());
        project.shots.insert(position, shot.clone());
    }
    if expected_order != desired_order {
        let mut ordered = desired_order
            .iter()
            .map(|id| project.shots.iter().find(|s| &s.id == id).unwrap().clone())
            .collect::<Vec<_>>()
            .into_iter();
        for shot in &mut project.shots {
            if desired_order.contains(&shot.id) {
                *shot = ordered.next().unwrap();
            }
        }
    }
    for node in &expected.nodes {
        if desired.nodes.iter().any(|n| n.id == node.id) {
            continue;
        }
        let current = project
            .nodes
            .iter()
            .find(|n| n.id == node.id)
            .ok_or(conflict)?;
        if serde_json::to_value(current).ok() != serde_json::to_value(node).ok()
            || project
                .edges
                .iter()
                .any(|e| (e.0 == node.id || e.1 == node.id) && !expected.edges.contains(e))
        {
            return Err(conflict.into());
        }
        project.nodes.retain(|n| n.id != node.id);
    }
    for node in &desired.nodes {
        if !expected.nodes.iter().any(|n| n.id == node.id) {
            if project.nodes.iter().any(|n| n.id == node.id) {
                return Err(conflict.into());
            }
            project.nodes.push(node.clone());
        }
    }
    for edge in expected.edges.iter().filter(|e| !desired.edges.contains(e)) {
        if !project.edges.contains(edge) {
            return Err(conflict.into());
        }
        project.edges.retain(|e| e != edge);
    }
    for edge in desired.edges.iter().filter(|e| !expected.edges.contains(e)) {
        if project.edges.contains(edge) {
            return Err(conflict.into());
        }
        project.edges.push(edge.clone());
    }
    Ok(())
}

#[derive(Clone)]
struct Trim {
    revision: String,
    edit: continuity::ShotEdit,
    limit: u64,
}

#[derive(Clone)]
struct Dialogue {
    project: String,
    shot: String,
    revision: String,
    audio: String,
    render: Option<String>,
}

fn frame(time: f64) -> u64 {
    sequence::frames(time)
}

fn revision(scope: &str, cut: &sequence::Timeline) -> String {
    let mut hash = DefaultHasher::new();
    scope.hash(&mut hash);
    for clip in &cut.clips {
        clip.shot_id.hash(&mut hash);
        clip.description.hash(&mut hash);
        clip.black_gap.hash(&mut hash);
        clip.title.hash(&mut hash);
        clip.start.to_bits().hash(&mut hash);
        clip.duration.to_bits().hash(&mut hash);
        clip.source_start.to_bits().hash(&mut hash);
        clip.video
            .as_ref()
            .map(|a| (&a.id, &a.path))
            .hash(&mut hash);
        clip.anchor.as_ref().map(|a| &a.id).hash(&mut hash);
    }
    format!("{:016x}", hash.finish())
}

fn adjacent_clip(clip: &sequence::Clip) -> Value {
    json!({
        "shot_id": clip.shot_id,
        "title": clip.title,
        "black_gap": clip.black_gap,
        "take_asset_id": clip.video.as_ref().map(|a| &a.id),
        "timeline_frames_half_open": [clip.start_frame, clip.start_frame + clip.frames]
    })
}

fn source_edit(shot: &Shot, asset: &Asset, clip: &sequence::Clip) -> (continuity::ShotEdit, u64) {
    let info = asset.video_info.as_ref();
    let mut edit = shot
        .edit
        .clone()
        .filter(|e| e.asset_id == asset.id)
        .unwrap_or_else(|| {
            let (fps_num, fps_den) = info.map_or((24, 1), |i| (i.fps_num.max(1), i.fps_den.max(1)));
            let frames = (clip.duration * fps_num as f64 / fps_den as f64)
                .round()
                .max(1.) as u64;
            continuity::ShotEdit {
                asset_id: asset.id.clone(),
                in_frame: 0,
                out_frame: frames,
                fps_num,
                fps_den,
            }
        });
    let limit = info.map_or(edit.out_frame, |i| i.frames).max(1);
    edit.out_frame = edit.out_frame.clamp(1, limit);
    edit.in_frame = edit.in_frame.min(edit.out_frame - 1);
    (edit, limit)
}

fn split_take(
    edit: &continuity::ShotEdit,
    offset: f64,
) -> Option<(continuity::ShotEdit, continuity::ShotEdit)> {
    let source_frame =
        edit.in_frame + (offset * edit.fps_num as f64 / edit.fps_den as f64).round() as u64;
    if source_frame <= edit.in_frame || source_frame >= edit.out_frame {
        return None;
    }
    let mut first = edit.clone();
    let mut second = edit.clone();
    first.out_frame = source_frame;
    second.in_frame = source_frame;
    Some((first, second))
}

fn selection(
    project: &str,
    scope: &str,
    cut: &sequence::Timeline,
    selected: &str,
) -> Result<Value, String> {
    let index = cut
        .clips
        .iter()
        .position(|c| c.shot_id == selected)
        .ok_or("Select a clip first")?;
    let clip = &cut.clips[index];
    Ok(json!({
        "project_id": project,
        "shot_id": selected,
        "track": "picture",
        "fps": 24,
        "revision": revision(scope, cut),
        "selected": adjacent_clip(clip),
        "source_seconds_half_open": [clip.source_start, clip.source_start + clip.duration],
        "dialogue_instruction": clip.description.chars().take(2000).collect::<String>(),
        "previous": index.checked_sub(1).map(|i| adjacent_clip(&cut.clips[i])),
        "next": cut.clips.get(index + 1).map(adjacent_clip),
    }))
}

impl App {
    pub(super) fn sequence_select_shot(&mut self, shot: &str) -> Result<(), String> {
        let cut = sequence::Timeline::new(&self.visible_cut(), &self.p().assets);
        let clip = cut
            .clips
            .iter()
            .find(|c| c.shot_id == shot)
            .ok_or("Shot is not in the visible cut")?;
        self.sync_sequence_scope();
        if self.sequence_editor.clip.as_deref() != Some(shot) {
            self.sequence_editor.dialogue = None;
        }
        self.sequence_editor.tracks.selected_audio = None;
        self.sequence_editor.clip = Some(shot.into());
        if !clip.black_gap {
            self.selected_shot = Some(shot.into());
        }
        self.sequence_editor.trim = None;
        self.sequence_editor.movie = None;
        self.play = false;
        self.preview.pause();
        self.seek_sequence(clip.start);
        Ok(())
    }

    fn select_picture(&mut self, clip: &sequence::Clip) {
        self.sequence_editor.tracks.selected_audio = None;
        if self.sequence_editor.clip.as_deref() != Some(&clip.shot_id) {
            self.sequence_editor.trim = None;
            self.sequence_editor.dialogue = None;
        }
        self.sequence_editor.clip = Some(clip.shot_id.clone());
        if !clip.black_gap {
            self.selected_shot = Some(clip.shot_id.clone());
        }
    }

    fn sync_sequence_scope(&mut self) {
        let scope = self.editor_scope();
        if scope != self.sequence_scope {
            let history = std::mem::take(&mut self.sequence_editor.history);
            self.sequence_editor = Editor::default();
            if history.project == self.p().id {
                self.sequence_editor.history = history;
            }
            self.sequence_scope = scope;
            self.play = false;
            self.seek_sequence(0.);
            self.preview.pause();
        }
    }

    fn editor_scope(&self) -> String {
        serde_json::to_string(&(
            self.p().id.as_str(),
            self.collection.as_str(),
            &self.selected_scene,
        ))
        .unwrap_or_default()
    }

    pub(super) fn sequence_selection(&self) -> Result<Value, String> {
        if self.page != Page::Sequencer {
            return Err("Open Sequencer and select a clip first".into());
        }
        let selected = self
            .sequence_editor
            .clip
            .as_deref()
            .ok_or("Select a clip first")?;
        let cut = sequence::Timeline::new(&self.visible_cut(), &self.p().assets);
        selection(&self.p().id, &self.editor_scope(), &cut, selected)
    }

    pub(super) fn sequence_stage_dialogue(&mut self, params: &Value) -> Result<Value, String> {
        let current = self.sequence_selection()?;
        if ["project_id", "shot_id", "revision"]
            .iter()
            .any(|key| params[*key].as_str().is_none() || params[*key] != current[*key])
        {
            return Err("The selected clip or cut changed. Read timeline.selection again.".into());
        }
        if current["selected"]["take_asset_id"].is_null() {
            return Err("Select a clip with a video take first".into());
        }
        let audio = params["audio_asset_id"]
            .as_str()
            .ok_or("audio_asset_id required")?;
        if !self
            .p()
            .assets
            .iter()
            .any(|a| a.id == audio && a.kind == Kind::Audio)
        {
            return Err("Import the alternate as an audio asset in this project first".into());
        }
        let proposed = Dialogue {
            project: self.p().id.clone(),
            shot: current["shot_id"].as_str().unwrap().into(),
            revision: current["revision"].as_str().unwrap().into(),
            audio: audio.into(),
            render: None,
        };
        if !self.sequence_editor.dialogue.as_ref().is_some_and(|d| {
            d.project == proposed.project
                && d.shot == proposed.shot
                && d.revision == proposed.revision
                && d.audio == proposed.audio
        }) {
            self.sequence_editor.dialogue = Some(proposed);
        }
        Ok(
            json!({"status":"staged_for_review","shot_id": current["shot_id"],"audio_asset_id":audio}),
        )
    }

    fn seek_sequence(&mut self, seconds: f64) {
        self.playhead = seconds;
        self.sequence_seek = true;
        self.sequence_editor.mixer.stop();
    }

    pub(super) fn edit_cut(&mut self, change: impl FnOnce(&mut Project)) -> bool {
        let before = self.p().clone();
        change(self.pm());
        if let Err(error) = self.p().validate() {
            *self.pm() = before;
            self.notice = error.to_string();
            return false;
        }
        if self.save() {
            let prior = CutSnapshot::capture(&before);
            let after = CutSnapshot::capture(self.p());
            // Canvas snapshots replace whole graphs and cannot cross a structural cut.
            if !prior.same_structure(&after) {
                self.undo.clear();
                self.redo.clear();
            }
            let project = self.p().id.clone();
            let history = &mut self.sequence_editor.history;
            if history.project != project {
                *history = CutHistory {
                    project,
                    ..Default::default()
                };
            }
            history.undo.push(CutChange {
                before: prior,
                after,
                selected: self.sequence_editor.clip.clone(),
            });
            if history.undo.len() > 50 {
                history.undo.remove(0);
            }
            history.redo.clear();
            self.sequence_editor.trim = None;
            self.sequence_editor.dialogue = None;
            self.play = false;
            self.preview.pause();
            self.sequence_editor.mixer.stop();
            self.sequence_seek = true;
            true
        } else {
            *self.pm() = before;
            false
        }
    }

    fn sequence_history(&mut self, redo: bool) -> bool {
        let history = &self.sequence_editor.history;
        if history.project != self.p().id {
            return false;
        }
        let Some(change) = (if redo { &history.redo } else { &history.undo })
            .last()
            .cloned()
        else {
            return false;
        };
        let before = self.p().clone();
        let (expected, desired) = if redo {
            (&change.before, &change.after)
        } else {
            (&change.after, &change.before)
        };
        for shot in expected
            .shots
            .iter()
            .filter(|s| !desired.shots.iter().any(|a| a.id == s.id))
        {
            if self.control_shot_has_work(&before.id, &shot.id)
                || self
                    .prepared
                    .as_ref()
                    .is_some_and(|p| p.project == before.id && p.shot.as_deref() == Some(&shot.id))
                || self.preparing.is_some() && self.generation_shot.as_deref() == Some(&shot.id)
                || self.busy.contains(&format!("boundary:{}", shot.id))
            {
                self.notice = "This split shot has recorded generation work. Keep it and adjust its range, or resolve the work first.".into();
                return false;
            }
        }
        let result = restore_cut(self.pm(), expected, desired)
            .and_then(|_| self.p().validate().map_err(|e| e.to_string()));
        if let Err(error) = result {
            *self.pm() = before;
            self.notice = error;
            return false;
        }
        if !self.save() {
            *self.pm() = before;
            return false;
        }
        if !expected.same_structure(desired) {
            self.undo.clear();
            self.redo.clear();
        }
        let history = &mut self.sequence_editor.history;
        if redo {
            history.redo.pop();
            history.undo.push(change.clone());
        } else {
            history.undo.pop();
            history.redo.push(change.clone());
        }
        self.sequence_editor.trim = None;
        self.sequence_editor.dialogue = None;
        self.sequence_editor.movie = None;
        self.sequence_editor.tracks.drag = None;
        self.sequence_editor.tracks.gap_edit = None;
        self.sequence_editor.tracks.audio_edit = None;
        if let Some(selected) = change.selected {
            let cut = sequence::Timeline::new(&self.visible_cut(), &self.p().assets);
            if let Some(clip) = cut.clips.iter().find(|clip| clip.shot_id == selected) {
                let audio = self.sequence_editor.tracks.selected_audio.take();
                self.select_picture(clip);
                self.sequence_editor.tracks.selected_audio = audio;
            }
        }
        self.play = false;
        self.preview.pause();
        self.sequence_editor.mixer.stop();
        self.sequence_seek = true;
        true
    }

    fn render_record(&mut self, export: &str) -> Option<Value> {
        self.control_generation("timeline.status", json!({"export_id":export}))
            .ok()
            .filter(|record| record["project"].as_str() == Some(&self.p().id))
    }

    pub(super) fn sequencer(&mut self, ui: &mut egui::Ui, dt: f64) {
        self.sync_sequence_scope();
        ui.horizontal_wrapped(|ui| {
            ui.heading("Sequencer");
            self.collection_picker(ui);
            ui.menu_button("Cut history", |ui| {
                if ui
                    .add_enabled(
                        !self.sequence_editor.history.undo.is_empty(),
                        egui::Button::new("Undo cut"),
                    )
                    .clicked()
                {
                    self.sequence_history(false);
                    ui.close_menu();
                }
                if ui
                    .add_enabled(
                        !self.sequence_editor.history.redo.is_empty(),
                        egui::Button::new("Redo cut"),
                    )
                    .clicked()
                {
                    self.sequence_history(true);
                    ui.close_menu();
                }
            });
            let scene = self
                .selected_scene
                .as_deref()
                .map(|id| self.p().scene_title(id))
                .unwrap_or("All scenes")
                .to_string();
            egui::ComboBox::from_id_salt("sequence_scene")
                .width(170.)
                .truncate()
                .selected_text(scene)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.selected_scene, None, "All scenes");
                    for scene in self.visible_scenes() {
                        ui.selectable_value(&mut self.selected_scene, Some(scene.id), scene.title);
                    }
                });
        });

        self.sync_sequence_scope();
        let scope = self.editor_scope();
        let cut = sequence::Timeline::new(&self.visible_cut(), &self.p().assets);
        if cut.clips.is_empty() {
            self.play = false;
            self.preview.pause();
            self.sequence_editor.mixer.stop();
            ui.label("Add a shot in Storyboard or start this scene’s cut with a black gap.");
            if self.sequence_tracks(ui, &cut) {
                ui.ctx().request_repaint();
            }
            return;
        }
        self.playhead = self.playhead.clamp(0., cut.duration);
        if self
            .sequence_editor
            .clip
            .as_ref()
            .is_none_or(|id| !cut.clips.iter().any(|c| &c.shot_id == id))
            || self.selected_shot.as_ref().is_some_and(|id| {
                // When a gap is selected in the timeline, don't bounce back
                // to the last real shot on the next frame.
                let gap_selected = cut
                    .clips
                    .iter()
                    .any(|c| c.black_gap && self.sequence_editor.clip.as_ref() == Some(&c.shot_id));
                !gap_selected
                    && self.sequence_editor.clip.as_ref() != Some(id)
                    && cut.clips.iter().any(|c| &c.shot_id == id)
            })
        {
            let at_playhead = cut.at(self.playhead).unwrap().0;
            let clip = if at_playhead.black_gap {
                // A conform can open on black before the first real shot.
                at_playhead
            } else {
                self.selected_shot
                    .as_ref()
                    .and_then(|id| cut.clips.iter().find(|c| &c.shot_id == id))
                    .unwrap_or(at_playhead)
            };
            self.select_picture(clip);
        }
        // The viewer stays in place while the timeline and editing tools scroll.
        let locators = scene_locator::cues(self.p(), &cut);
        self.sequence_viewer(ui, dt, &cut, &locators);
        egui::ScrollArea::vertical()
            .id_salt("sequencer_workspace")
            .show(ui, |ui| {
                if self.sequence_tracks(ui, &cut) {
                    ui.ctx().request_repaint();
                    return;
                }
                if !self.sequence_audio_inspector(ui, &cut) {
                    let index = cut.clips.iter()
                        .position(|c| Some(&c.shot_id) == self.sequence_editor.clip.as_ref())
                        .unwrap_or(0);
                    let clip = &cut.clips[index];
                    if !clip.black_gap {
                        self.sequence_locator_tools(ui, &clip.shot_id);
                    }
                    self.sequence_clip_tools(ui, &scope, &cut, index);
                    if !clip.black_gap {
                        ui.separator();
                        egui::CollapsingHeader::new("Dialogue alternate")
                            .id_salt(("dialogue", &clip.shot_id))
                            .default_open(self.sequence_editor.dialogue.as_ref()
                                .is_some_and(|d| d.shot == clip.shot_id))
                            .show(ui, |ui| self.sequence_dialogue_tools(ui, &scope, &cut, clip));
                    }
                }
                self.sequence_export_tools(ui);
                self.filmcraft_export_tools(ui);
            });
    }

    fn sequence_locator_tools(&mut self, ui: &mut egui::Ui, shot_id: &str) {
        let Some(index) = self.p().shots.iter().find(|shot| shot.id == shot_id)
            .and_then(|shot| self.p().scenes.iter().position(|scene| scene.id == shot.scene))
        else { return; };
        let scene = &self.p().scenes[index];
        let mut enabled = scene.locator.is_some();
        let mut locator = scene.locator.clone().unwrap_or_default();
        let mut changed = false;
        ui.push_id(&scene.id, |ui| {
            ui.horizontal_wrapped(|ui| {
                changed |= ui.checkbox(&mut enabled, "Scene locator").changed();
                if enabled {
                    ui.label("Place");
                    changed |= ui.add(interface::line_edit(&mut locator.place)
                        .desired_width(150.).char_limit(42).hint_text("Stockholm")).changed();
                    ui.label("Date");
                    changed |= ui.add(interface::line_edit(&mut locator.date)
                        .desired_width(120.).char_limit(32).hint_text("Winter 1393–94")).changed();
                }
            });
            if enabled { ui.weak("First 3 seconds on entering this scene. Leave Place blank to hide."); }
        });
        if changed {
            let previous = self.p().scenes[index].locator.clone();
            self.pm().scenes[index].locator = enabled.then_some(locator);
            if !self.save() {
                self.pm().scenes[index].locator = previous;
            }
        }
    }

    fn sequence_viewer(&mut self, ui: &mut egui::Ui, dt: f64, cut: &sequence::Timeline,
        locators: &[Option<scene_locator::Cue>]) {
        let placement_assets: Vec<_> = self.scoped_audio().filter_map(|clip| {
            let asset = self.p().assets.iter().find(|asset| asset.id == clip.asset_id)?;
            Some((clip.clone(), asset.clone()))
        }).collect();
        let mut audio_ready = false;
        egui::Frame::new()
            .fill(Color32::from_gray(19))
            .corner_radius(9)
            .inner_margin(10)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.visuals_mut().image_loading_spinners = false;
                let max_height = (ui.ctx().screen_rect().height() * 0.42).clamp(100., 410.);
                let width = ui.available_width().min(max_height * 16. / 9.);
                let bounds = Vec2::new(width, width * 9. / 16.);
                if let Some(path) = self.sequence_editor.movie.clone() {
                    self.sequence_editor.mixer.stop();
                    if ui.small_button("Back to live cut").clicked() {
                        self.sequence_editor.movie = None;
                        self.preview.pause();
                        self.sequence_seek = true;
                        return;
                    }
                    ui.vertical_centered(|ui| self.preview.show_sequence_movie(ui, &path, bounds));
                    return;
                }
                if let Some((clip, offset)) = cut.at(self.playhead) {
                    let transport = preview::Transport {
                        position: self.playhead,
                        duration: cut.duration,
                        playing: self.play,
                    };
                    let mut actions = preview::Actions::default();
                    let locator = locators.iter().zip(&cut.clips).find(|(_, c)| c.shot_id == clip.shot_id)
                        .and_then(|(cue, _)| cue.as_ref());
                    let cue_frame = (offset.max(0.) * FPS).floor() as u64;
                    // Keep the seek widget's identity across video, still and empty clips.
                    ui.vertical_centered(|ui| {
                        if let Some(asset) = &clip.video {
                            let suppress = self.play && self.sequence_editor.mixer.suppresses_source(
                                &self.root, clip, &placement_assets,
                            );
                            self.preview.suppress_source_audio(suppress);
                            let seek = std::mem::take(&mut self.sequence_seek);
                            let controlled = self.preview.show_timeline(
                                ui,
                                &asset.path,
                                bounds,
                                preview::PlaybackControl {
                                    segment: &clip.shot_id,
                                    source_start: clip.source_start,
                                    position: clip.source_start + offset,
                                    playing: self.play,
                                    seek,
                                },
                                transport,
                            );
                            if let Some(cue) = locator {
                                scene_locator::paint(ui, controlled.picture_rect, cue, cue_frame);
                            }
                            let state = controlled.snapshot;
                            audio_ready = !seek && (state.error.is_some()
                                || !state.loading && !state.seeking && state.frame.is_some());
                            actions = controlled.actions;
                            if self.play && !seek && actions.seek.is_none() {
                                let next = if state.error.is_some() {
                                    // A broken take is a picture gap, not a stop
                                    // command. Keep the cut clock and later takes usable.
                                    (self.playhead + dt.min(0.25)).min(clip.end())
                                } else if !state.loading && !state.seeking && state.frame.is_some()
                                {
                                    let index = cut
                                        .clips
                                        .iter()
                                        .position(|c| c.shot_id == clip.shot_id)
                                        .unwrap();
                                    cut.video_position(index, state.position, state.eof)
                                } else {
                                    self.playhead
                                };
                                self.playhead = self.playhead.max(next);
                                if self.playhead >= clip.end() {
                                    // Don't let the outgoing clip play past its trim
                                    // while waiting for the next UI/frame update.
                                    self.preview.pause();
                                }
                            }
                        } else {
                            self.preview.pause();
                            self.preview.suppress_source_audio(false);
                            audio_ready = true;
                            let (frame, _) = ui.allocate_exact_size(bounds, egui::Sense::hover());
                            ui.painter().rect_filled(frame, 4., Color32::BLACK);
                            let rect = if let Some(asset) = &clip.anchor {
                                let still = egui::Image::from_uri(format!("file://{}", asset.path))
                                    .fit_to_exact_size(bounds);
                                let size = still.load_and_calc_size(ui, bounds).unwrap_or(bounds);
                                let fitted = Rect::from_center_size(frame.center(), size);
                                still.paint_at(ui, fitted);
                                fitted
                            } else {
                                if !clip.black_gap {
                                    ui.painter().text(
                                        frame.center(),
                                        egui::Align2::CENTER_CENTER,
                                        "No media for this shot",
                                        egui::FontId::proportional(14.),
                                        Color32::LIGHT_GRAY,
                                    );
                                }
                                frame
                            };
                            if let Some(cue) = locator {
                                scene_locator::paint(ui, rect, cue, cue_frame);
                            }
                            actions = self.preview.show_timeline_bar(ui, bounds.x, transport);
                            if self.play {
                                self.playhead = (self.playhead + dt.min(0.25)).min(clip.end());
                            }
                        }
                        ui.weak(&clip.title);
                    });
                    self.preview.prepare_timeline(
                        ui.ctx(),
                        cut.clips
                            .iter()
                            .skip_while(|future| future.shot_id != clip.shot_id)
                            .skip(1)
                            .filter(|future| future.frames > 0)
                            .filter_map(|future| {
                                let asset = future.video.as_ref()?;
                                Some(preview::TimelineSource {
                                    segment: future.shot_id.clone(),
                                    path: asset.path.clone().into(),
                                    source_start: future.source_start,
                                })
                            }),
                    );
                    if let Some(position) = actions.seek {
                        self.seek_sequence((frame(position) as f64 / FPS).clamp(0., cut.duration));
                    }
                    if let Some(playing) = actions.playing {
                        self.play = playing;
                    }
                }
                if self.playhead >= cut.duration {
                    self.play = false;
                    self.preview.pause();
                }
            });
        let clock = preview::Transport {
            position: self.playhead,
            duration: cut.duration,
            playing: self.play && self.sequence_editor.movie.is_none(),
        };
        self.sequence_editor.mixer.update(ui.ctx(), &self.root, &placement_assets, clock,
            audio_ready, self.preview.user_muted());
        if let Some(issue) = self.sequence_editor.mixer.issue.as_ref() {
            ui.label(issue);
        }
        if self.play {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(30));
        }
    }

    fn sequence_clip_tools(
        &mut self,
        ui: &mut egui::Ui,
        scope: &str,
        cut: &sequence::Timeline,
        index: usize,
    ) {
        let clip = &cut.clips[index];
        let key = clip.shot_id.clone();
        let shot = self.p().shots.iter().find(|s| s.id == key).unwrap().clone();
        let mut move_to = None;
        ui.horizontal_wrapped(|ui| {
            ui.strong(&clip.title);
            for (label, neighbor) in [
                ("Move earlier", index.checked_sub(1)),
                (
                    "Move later",
                    (index + 1 < cut.clips.len()).then_some(index + 1),
                ),
            ] {
                if ui
                    .add_enabled(neighbor.is_some(), egui::Button::new(label))
                    .clicked()
                {
                    move_to = neighbor.map(|n| cut.clips[n].shot_id.clone());
                }
            }
        });
        if let Some(neighbor) = move_to {
            let target = cut.clips.iter().position(|clip| clip.shot_id == neighbor).unwrap();
            self.move_picture(cut, index, target);
            ui.ctx().request_repaint();
            return;
        }
        if clip.black_gap {
            self.sequence_gap_inspector(ui, clip);
            return;
        }
        let Some(asset) = &clip.video else {
            ui.weak("This shot has no selected video take to trim.");
            return;
        };
        let stamp = format!("{}:{}", revision(scope, cut), key);
        if self
            .sequence_editor
            .trim
            .as_ref()
            .is_none_or(|t| t.revision != stamp)
        {
            let (edit, limit) = source_edit(&shot, asset, clip);
            self.sequence_editor.trim = Some(Trim {
                revision: stamp,
                edit,
                limit,
            });
        }
        let mut apply = false;
        let mut split = false;
        let trim = self.sequence_editor.trim.as_mut().unwrap();
        let source_clock = trim.edit.fps_num as f64 / trim.edit.fps_den as f64;
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("Source frames ({source_clock:.2} fps)"));
            ui.add(
                egui::DragValue::new(&mut trim.edit.in_frame)
                    .range(0..=trim.edit.out_frame - 1)
                    .prefix("In "),
            );
            ui.add(
                egui::DragValue::new(&mut trim.edit.out_frame)
                    .range(trim.edit.in_frame + 1..=trim.limit)
                    .prefix("Out "),
            );
            apply = ui.button("Apply trim").clicked();
            split = ui
                .add_enabled(
                    self.playhead > clip.start && self.playhead < clip.end(),
                    egui::Button::new("Split at playhead"),
                )
                .clicked();
        });
        let next = trim.edit.clone();
        if apply {
            self.edit_cut(|p| {
                let shot = p.shots.iter_mut().find(|s| s.id == key).unwrap();
                shot.duration = next.duration() as f32;
                shot.edit = Some(next);
            });
            self.seek_sequence(clip.start);
        } else if split {
            let (current, _) = source_edit(&shot, asset, clip);
            if let Some((left, right)) = split_take(&current, self.playhead - clip.start) {
                self.edit_cut(|p| {
                    let index = p.shots.iter().position(|s| s.id == key).unwrap();
                    p.shots[index].duration = left.duration() as f32;
                    p.shots[index].edit = Some(left);
                    let mut tail = shot.clone();
                    tail.output_assets =
                        p.shot_outputs(&key).iter().map(|a| a.id.clone()).collect();
                    tail.id = id();
                    tail.title = format!("{} (part 2)", tail.title);
                    tail.duration = right.duration() as f32;
                    tail.edit = Some(right);
                    tail.continuity = None;
                    // A shot's concept bindings live on its canvas node, not its variant map.
                    if let Some(mut node) = p
                        .nodes
                        .iter()
                        .find(|n| n.shot_id.as_deref() == Some(&key))
                        .cloned()
                    {
                        let original = node.id.clone();
                        node.id = id();
                        node.shot_id = Some(tail.id.clone());
                        node.title = tail.title.clone();
                        node.y += 100.;
                        let edges: Vec<_> = p
                            .edges
                            .iter()
                            .filter(|(from, to)| {
                                to == &original
                                    && p.nodes
                                        .iter()
                                        .any(|n| &n.id == from && n.concept_kind.is_some())
                            })
                            .map(|(from, _)| (from.clone(), node.id.clone()))
                            .collect();
                        p.nodes.push(node);
                        p.edges.extend(edges);
                    }
                    p.shots.insert(index + 1, tail);
                });
            }
        }
    }

    fn sequence_dialogue_tools(
        &mut self,
        ui: &mut egui::Ui,
        scope: &str,
        cut: &sequence::Timeline,
        clip: &sequence::Clip,
    ) {
        if clip.black_gap {
            return;
        }
        let choices: Vec<_> = self
            .p()
            .assets
            .iter()
            .filter(|a| a.kind == Kind::Audio)
            .map(|a| (a.id.clone(), a.name.clone()))
            .collect();
        let retained = self
            .sequence_editor
            .dialogue
            .clone()
            .filter(|d| d.project == self.p().id && d.shot == clip.shot_id);
        let stamp = revision(scope, cut);
        let live = retained.clone().filter(|d| d.revision == stamp);
        if retained.is_some() && live.is_none() {
            ui.weak("The cut changed. Reselect the audio to start a new audition.");
        }
        if clip.video.is_none() {
            ui.weak("Select a video take before adding a dialogue alternate.");
            return;
        }
        let mut picked = live.as_ref().map(|d| d.audio.clone());
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("sequence_dialogue_audio")
                .width(240.)
                .truncate()
                .selected_text(
                    picked
                        .as_ref()
                        .and_then(|id| choices.iter().find(|(a, _)| a == id))
                        .map(|(_, title)| title.as_str())
                        .unwrap_or("Choose imported audio"),
                )
                .show_ui(ui, |ui| {
                    for (audio, title) in &choices {
                        ui.selectable_value(&mut picked, Some(audio.clone()), title);
                    }
                });
            if ui
                .add_enabled(self.file_task.is_none(), egui::Button::new("Import media"))
                .clicked()
            {
                self.import();
            }
            if ui.small_button("Copy agent context").clicked() {
                if let Ok(context) = self.sequence_selection() {
                    ui.ctx()
                        .copy_text(serde_json::to_string_pretty(&context).unwrap_or_default());
                }
            }
        });
        if let Some(picked) = picked
            .as_ref()
            .filter(|a| live.as_ref().map(|d| &d.audio) != Some(*a))
        {
            let selected = json!({"project_id":self.p().id, "shot_id":clip.shot_id, "revision":stamp, "audio_asset_id":picked});
            if let Err(error) = self.sequence_stage_dialogue(&selected) {
                self.notice = error;
            }
        }
        let Some(candidate) =
            self.sequence_editor.dialogue.clone().filter(|d| {
                d.project == self.p().id && d.shot == clip.shot_id && d.revision == stamp
            })
        else {
            ui.weak("The agent can stage imported audio here. The original take stays untouched until you accept.");
            return;
        };
        if let Some(render) = &candidate.render {
            if let Some(record) = self.render_record(render) {
                match record["status"].as_str() {
                    Some("completed") => {
                        ui.horizontal_wrapped(|ui| {
                            if ui.button("Audition in viewer").clicked() {
                                self.sequence_editor.movie =
                                    record["result"]["output"].as_str().map(str::to_owned);
                                self.play = false;
                                self.preview.pause();
                            }
                            if ui.button("Accept as new take").clicked() {
                                let Some(asset_id) = record["result"]["asset_id"].as_str() else {
                                    return;
                                };
                                if !self
                                    .p()
                                    .assets
                                    .iter()
                                    .any(|a| a.id == asset_id && a.kind == Kind::Video)
                                {
                                    return;
                                }
                                let key = clip.shot_id.clone();
                                let frames = clip.frames.max(1);
                                let old = clip.video.as_ref().unwrap().id.clone();
                                if self.edit_cut(|project| {
                                    project.remember_shot_outputs(&key);
                                    let s = project.shots.iter_mut().find(|s| s.id == key).unwrap();
                                    if !s.output_assets.contains(&old) {
                                        s.output_assets.push(old);
                                    }
                                    s.video_asset = Some(asset_id.to_owned());
                                    s.edit = Some(continuity::ShotEdit {
                                        asset_id: asset_id.to_owned(),
                                        in_frame: 0,
                                        out_frame: frames,
                                        fps_num: 24,
                                        fps_den: 1,
                                    });
                                }) {
                                    self.sequence_editor.dialogue = None;
                                    self.sequence_editor.movie = None;
                                    self.seek_sequence(clip.start);
                                }
                            }
                        });
                    }
                    Some("failed") => {
                        ui.label(record["error"].as_str().unwrap_or("Audition failed"));
                    }
                    _ => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("Preparing synced audition…");
                        });
                        return;
                    }
                }
            }
        }
        if ui.button("Render dialogue audition").clicked() {
            let args = json!({"project_id": self.p().id, "operation_id": id()});
            match self.control_export_with_dialogue(args, Some((&candidate.shot, &candidate.audio)))
            {
                Ok(record) => {
                    if let Some(slot) = self.sequence_editor.dialogue.as_mut() {
                        slot.render = record["id"].as_str().map(str::to_owned);
                    }
                }
                Err(error) => self.notice = error,
            }
        }
        ui.weak("The audition replaces this clip’s original audio; the audio file stays in the library.");
    }

    fn filmcraft_export_tools(&mut self, ui: &mut egui::Ui) {
        egui::CollapsingHeader::new("FilmCraft export").show(ui, |ui| {
            ui.label("Exports the current cut and its saved Voice and SFX clips as editable tracks.");
            if ui.add_enabled(self.file_task.is_none(), egui::Button::new("Export to FilmCraft…")).clicked() {
                match self.filmcraft_export_request() {
                    Ok(request) => self.begin_file_task("FilmCraft export", file_ui::Target::FilmCraft, request),
                    Err(error) => self.notice = error,
                }
            }
            if let Some(path) = &self.sequence_editor.filmcraft_result {
                ui.label(path.display().to_string());
            }
        });
    }

    fn filmcraft_export_request(&self) -> Result<file_tasks::Request, String> {
        let project = self.p();
        let audio = self.scoped_audio().map(|placement| {
            let asset = project.assets.iter()
                .find(|asset| asset.id == placement.asset_id && asset.kind == Kind::Audio)
                .ok_or("An audio take is unavailable. Remove its placement or choose another take.")?;
            Ok::<_, String>((placement.clone(), asset.clone()))
        }).collect::<Result<Vec<_>, _>>()?;
        let cut = sequence::Timeline::new(&self.visible_cut(), &project.assets);
        Ok(file_tasks::Request::ExportFilmCraft(filmcraft::Export {
            root: self.root.clone(), name: project.name.clone(), cut, audio,
        }))
    }

    fn sequence_export_tools(&mut self, ui: &mut egui::Ui) {
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            let prior = self
                .sequence_editor
                .export
                .clone()
                .and_then(|export| self.render_record(&export));
            let exporting = prior.as_ref().is_some_and(|r| r["status"] == "exporting");
            if ui
                .add_enabled(!exporting, egui::Button::new("Export MP4"))
                .clicked()
            {
                let mut params = json!({"project_id":self.p().id,"operation_id":id()});
                if let Some(scene) = &self.selected_scene {
                    params["scene_id"] = json!(scene);
                } else if !self.collection.is_empty() {
                    params["collection"] = json!(self.collection);
                } else {
                    params["all_scenes"] = json!(true);
                }
                match self.control_export(params) {
                    Ok(record) => {
                        self.sequence_editor.export = record["id"].as_str().map(str::to_owned)
                    }
                    Err(error) => self.notice = error,
                }
            }
            if let Some(record) = prior {
                match record["status"].as_str() {
                    Some("completed") => {
                        if ui.button("Play exported cut").clicked() {
                            self.sequence_editor.movie =
                                record["result"]["output"].as_str().map(str::to_owned);
                            self.play = false;
                            self.preview.pause();
                        }
                        if ui.button("Save MP4 as…").clicked() {
                            if let Some(asset) = record["result"]["asset_id"]
                                .as_str()
                                .and_then(|id| self.p().assets.iter().find(|a| a.id == id))
                                .cloned()
                            {
                                self.export_original(&asset);
                            }
                        }
                    }
                    Some("failed") => {
                        ui.label(record["error"].as_str().unwrap_or("Export failed"));
                    }
                    _ => {
                        ui.spinner();
                        ui.label("Exporting…");
                    }
                }
            }
            if ui.small_button("Export edit list (JSON)").clicked() {
                self.export_edit_list();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app_fixture() -> (tempfile::TempDir, App) {
        let directory = tempfile::tempdir().unwrap();
        let store = store::Store::open(&directory.path().join("workspace.sqlite")).unwrap();
        let mut workspace = Workspace::default();
        let project = &mut workspace.projects[0];
        project.scenes = vec![Scene {
            id: "scene".into(),
            title: "Scene".into(),
            collection: "Cut".into(),
            ..Default::default()
        }];
        let (mut shots, assets) = fixture();
        for shot in &mut shots {
            shot.scene = "scene".into();
        }
        project.shots = shots;
        project.assets = assets;
        let mut app = App::with_context(
            &egui::Context::default(),
            directory.path().into(),
            store,
            workspace,
        );
        app.page = Page::Sequencer;
        app.collection = "Cut".into();
        app.sequence_scope = app.editor_scope();
        app.sequence_editor.clip = Some("first".into());
        (directory, app)
    }

    #[test]
    fn live_cut_keeps_playing_across_short_videos_a_missing_take_and_a_gap() {
        let (directory, mut app) = app_fixture();
        let make_video = |name: &str, color: &str| {
            let path = directory.path().join(name);
            assert!(std::process::Command::new("ffmpeg")
                .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i"])
                .arg(format!("color={color}:size=160x96:rate=24"))
                .args(["-t", "1.5", "-threads", "1", "-c:v", "libx264", "-pix_fmt", "yuv420p"])
                .arg(&path)
                .status()
                .unwrap()
                .success());
            path
        };
        let assets: Vec<_> = [
            (make_video("one.mp4", "red"), "first-video"),
            (make_video("two.mp4", "blue"), "second-video"),
            (directory.path().join("missing.mp4"), "missing-video"),
            (make_video("three.mp4", "green"), "last-video"),
        ]
        .into_iter()
        .map(|(path, id)| Asset {
            id: id.into(),
            kind: Kind::Video,
            path: path.to_string_lossy().into_owned(),
            ..Default::default()
        })
        .collect();
        let shots: Vec<_> = [
            ("first", 0.75, Some("first-video")),
            ("short", 0.125, Some("second-video")),
            ("offline", 0.25, Some("missing-video")),
            ("gap", 0.125, None),
            ("last", 0.25, Some("last-video")),
        ]
        .into_iter()
        .map(|(id, duration, video)| Shot {
            id: id.into(),
            title: id.into(),
            duration,
            video_asset: video.map(str::to_string),
            ..Default::default()
        })
        .collect();
        let cut = sequence::Timeline::new(&shots, &assets);
        let ctx = egui::Context::default();
        let mut previous = std::time::Instant::now();
        let started = previous;
        let mut visited = std::collections::BTreeSet::new();
        let mut displayed_videos = std::collections::BTreeSet::new();
        let locators = scene_locator::cues(app.p(), &cut);
        app.play = true;
        while app.play {
            let (clip, _) = cut.at(app.playhead).unwrap();
            visited.insert(clip.shot_id.clone());
            let now = std::time::Instant::now();
            let dt = now.duration_since(previous).as_secs_f64();
            previous = now;
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| app.sequence_viewer(ui, dt, &cut, &locators));
            });
            if clip
                .video
                .as_ref()
                .is_some_and(|asset| app.preview.position_for(&asset.path).is_some())
            {
                displayed_videos.insert(clip.shot_id.clone());
            }
            assert!(
                started.elapsed() < std::time::Duration::from_secs(6),
                "stalled on {} at {:.3}s",
                clip.shot_id,
                app.playhead,
            );
            std::thread::sleep(std::time::Duration::from_millis(12));
        }
        assert_eq!(app.playhead, cut.duration);
        assert_eq!(visited.len(), shots.len());
        assert_eq!(
            displayed_videos,
            ["first", "last", "short"].map(str::to_string).into()
        );
    }

    #[test]
    fn a_leading_black_gap_plays_without_becoming_a_production_shot() {
        let (_directory, mut app) = app_fixture();
        let scene = app.p().shots[0].scene.clone();
        app.pm().shots.insert(
            0,
            Shot {
                id: "native-gap".into(),
                scene,
                title: "Black".into(),
                duration: 0.375,
                black_gap: true,
                ..Default::default()
            },
        );
        app.reset_selection();
        app.sequence_scope.clear();
        assert!(app.visible_shots().iter().all(|s| s.id != "native-gap"));
        let cut = sequence::Timeline::new(&app.visible_cut(), &app.p().assets);
        assert!(cut.clips[0].black_gap);
        assert!(cut.clips[0].video.is_none());
        assert_eq!(cut.clips[1].start_frame, 9);
        let ctx = egui::Context::default();
        let out = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| app.sequencer(ui, 0.));
        });
        assert_eq!(app.playhead, 0.);
        assert_eq!(app.sequence_editor.clip.as_deref(), Some("native-gap"));
        assert_eq!(app.selected_shot.as_deref(), Some("first"));
        assert!(!out.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::epaint::Shape::Text(text) if text.galley.text() == "No media for this shot")));
        assert_eq!(
            app.sequence_selection().unwrap()["selected"]["black_gap"],
            true
        );
        assert_eq!(
            app.sequence_selection().unwrap()["selected"]["timeline_frames_half_open"],
            json!([0, 9])
        );
    }

    fn clip_tools_frame(
        app: &mut App,
        ctx: &egui::Context,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        let cut = sequence::Timeline::new(&app.visible_cut(), &app.p().assets);
        let scope = app.editor_scope();
        ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1100., 600.))),
                events,
                focused: true,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    app.sequence_clip_tools(ui, &scope, &cut, 0);
                });
            },
        )
    }

    fn text_position(output: &egui::FullOutput, label: &str) -> Pos2 {
        output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::epaint::Shape::Text(text) if text.galley.text() == label => {
                    Some(text.pos + text.galley.size() * 0.5)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("Missing control: {label}"))
    }


    fn timeline_frame(
        app: &mut App,
        ctx: &egui::Context,
        width: f32,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(width, 720.))),
                events,
                focused: true,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| app.sequencer(ui, 0.));
            },
        )
    }

    fn press(pos: Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos, button: egui::PointerButton::Primary, pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    fn timeline_click(app: &mut App, ctx: &egui::Context, width: f32, pos: Pos2) {
        timeline_frame(app, ctx, width, vec![egui::Event::PointerMoved(pos), press(pos, true)]);
        timeline_frame(app, ctx, width, vec![press(pos, false)]);
    }

    fn timeline_drag(app: &mut App, ctx: &egui::Context, width: f32, from: Pos2, to: Pos2) {
        timeline_frame(app, ctx, width, vec![egui::Event::PointerMoved(from), press(from, true)]);
        timeline_frame(app, ctx, width, vec![egui::Event::PointerMoved(from.lerp(to, 0.5))]);
        timeline_frame(app, ctx, width, vec![egui::Event::PointerMoved(to)]);
        timeline_frame(app, ctx, width, vec![press(to, false)]);
    }

    fn plot_origin(output: &egui::FullOutput) -> Pos2 {
        output.shapes.iter().find_map(|shape| match &shape.shape {
            egui::epaint::Shape::Text(text) if text.galley.text() == "0:00" => {
                Some(Pos2::new(text.pos.x - 3., text.pos.y + text.galley.size().y / 2.))
            }
            _ => None,
        }).unwrap()
    }

    #[test]
    fn picture_drag_gap_handle_and_ruler_work_at_desktop_and_compact_widths() {
        for width in [1040., 535.] {
            let (_dir, mut app) = app_fixture();
            for shot in &mut app.pm().shots {
                shot.video_asset = None;
            }
            let ctx = egui::Context::default();
            let output = timeline_frame(&mut app, &ctx, width, vec![]);
            let origin = plot_origin(&output);
            let row = text_position(&output, "V1 Picture").y;
            timeline_click(&mut app, &ctx, width, origin + Vec2::new(60., 0.));
            assert_eq!(frame(app.playhead), 24);
            let origin = plot_origin(&timeline_frame(&mut app, &ctx, width, vec![]));
            timeline_drag(&mut app, &ctx, width,
                Pos2::new(origin.x + 55., row), Pos2::new(origin.x + 330., row));
            let titles = |app: &App| app.visible_cut().into_iter().map(|s| s.title).collect::<Vec<_>>();
            assert_eq!(titles(&app), ["second", "third", "first"]);
            assert_eq!(app.sequence_editor.clip.as_deref(), Some("first"));
            assert_eq!(frame(app.playhead), 24);

            let output = timeline_frame(&mut app, &ctx, width, vec![]);
            timeline_click(&mut app, &ctx, width, text_position(&output, "Add black gap"));
            let key = app.sequence_editor.clip.clone().unwrap();
            assert_eq!(titles(&app), ["Black gap", "second", "third", "first"]);
            assert_eq!(app.visible_shots().len(), 3);
            assert!(app.p().nodes.is_empty());
            let output = timeline_frame(&mut app, &ctx, width, vec![]);
            let origin = plot_origin(&output);
            let row = text_position(&output, "V1 Picture").y;
            timeline_drag(&mut app, &ctx, width,
                Pos2::new(origin.x + 57., row), Pos2::new(origin.x + 87., row));
            let cut = sequence::Timeline::new(&app.visible_cut(), &app.p().assets);
            assert_eq!(cut.clips[0].frames, 36);
            assert_eq!(cut.clips[0].shot_id, key);
            assert!(app.sequence_history(false));
            assert_eq!(frame(f64::from(app.visible_cut()[0].duration)), 24);
            assert!(app.sequence_history(true));
            assert_eq!(frame(f64::from(app.visible_cut()[0].duration)), 36);
            timeline_click(&mut app, &ctx, width, Pos2::new(origin.x + 90., origin.y));
            assert_eq!(frame(app.playhead), 36);
            assert_eq!(cut.at(app.playhead).unwrap().0.shot_id, "second");
            assert_eq!(app.sequence_editor.clip.as_ref(), Some(&key));
        }
    }

    #[test]
    fn add_audio_from_menu_drag_overlap_and_reopen_the_saved_cut() {
        let (dir, mut app) = app_fixture();
        for shot in &mut app.pm().shots {
            shot.video_asset = None;
        }
        let assets = dir.path().join("assets");
        std::fs::create_dir(&assets).unwrap();
        let path = assets.join("take.wav");
        assert!(std::process::Command::new("ffmpeg")
            .args(["-nostdin", "-v", "error", "-f", "lavfi", "-i", "sine=duration=2", "-c:a", "pcm_s16le"])
            .arg(&path).status().unwrap().success());
        app.pm().assets.push(Asset {
            id: "managed-take".into(), name: "Reusable tone".into(), kind: Kind::Audio,
            path: path.to_string_lossy().into_owned(), ..Default::default()
        });

        let ctx = egui::Context::default();
        let width = 535.;
        for (label, at) in [("Add Voice…", 12), ("Add SFX…", 18)] {
            app.seek_sequence(at as f64 / FPS);
            let output = timeline_frame(&mut app, &ctx, width, vec![]);
            timeline_click(&mut app, &ctx, width, text_position(&output, label));
            let output = timeline_frame(&mut app, &ctx, width, vec![]);
            let choice = output.shapes.iter().rev().find_map(|shape| match &shape.shape {
                egui::epaint::Shape::Text(text) if text.galley.text() == "Reusable tone" => {
                    Some(text.pos + text.galley.size() * 0.5)
                }
                _ => None,
            }).unwrap();
            if label == "Add SFX…" {
                let origin = plot_origin(&output);
                let row = text_position(&output, "SFX").y;
                timeline_drag(&mut app, &ctx, width, choice, Pos2::new(origin.x + 45., row));
            } else {
                timeline_click(&mut app, &ctx, width, choice);
            }
        }
        assert_eq!(app.p().edit_audio.len(), 2);
        let [voice, effect] = app.p().edit_audio.as_slice() else { panic!("expected two audio clips"); };
        assert_eq!((voice.role, voice.start, voice.frames), (sequence::AudioRole::Voice, 12, 48));
        assert_eq!((effect.role, effect.start), (sequence::AudioRole::Effect, 18));
        let effect_id = effect.id.clone();

        let output = timeline_frame(&mut app, &ctx, width, vec![]);
        let origin = plot_origin(&output);
        let row = text_position(&output, "SFX").y;
        timeline_drag(&mut app, &ctx, width,
            Pos2::new(origin.x + 63., row), Pos2::new(origin.x + 137., row));
        assert_eq!(app.p().edit_audio[1].start, 48);
        assert_eq!(frame(app.playhead), 18);
        assert_eq!(app.sequence_editor.tracks.selected_audio.as_ref(), Some(&effect_id));
        assert!(app.sequence_history(false));
        assert_eq!(app.p().edit_audio[1].start, 18);
        assert!(app.sequence_history(true));
        assert_eq!(app.p().edit_audio[1].start, 48);

        let mut reopened = App::with_context(&ctx, dir.path().into(),
            store::Store::open(&dir.path().join("workspace.sqlite")).unwrap(),
            app.store.load().unwrap());
        reopened.collection = "Cut".into();
        let file_tasks::Request::ExportFilmCraft(snapshot) = reopened.filmcraft_export_request().unwrap() else {
            panic!("expected FilmCraft export");
        };
        assert_eq!(snapshot.audio.iter().map(|(clip, _)| clip.clone()).collect::<Vec<_>>(), app.p().edit_audio);
        reopened.selected_scene = Some("scene".into());
        let file_tasks::Request::ExportFilmCraft(scene) = reopened.filmcraft_export_request().unwrap() else {
            panic!("expected FilmCraft export");
        };
        assert!(scene.audio.is_empty());
        assert_eq!(snapshot.audio.len(), 2);
        assert_eq!(snapshot.audio[0].1.id, "managed-take");
    }

    fn click_clip_tool(app: &mut App, label: &str) {
        let ctx = egui::Context::default();
        let position = text_position(&clip_tools_frame(app, &ctx, vec![]), label);
        for pressed in [true, false] {
            clip_tools_frame(
                app,
                &ctx,
                vec![
                    egui::Event::PointerMoved(position),
                    egui::Event::PointerButton {
                        pos: position,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
    }

    fn click_canvas_tool(app: &mut App, label: &str) {
        app.design.view = design_library::DesignView::Project;
        let ctx = egui::Context::default();
        let mut frame = |events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1100., 600.))),
                    events,
                    focused: true,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| app.canvas(ui));
                },
            )
        };
        let position = text_position(&frame(vec![]), label);
        for pressed in [true, false] {
            frame(vec![
                egui::Event::PointerMoved(position),
                egui::Event::PointerButton {
                    pos: position,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
        }
    }

    #[test]
    fn structural_cut_invalidates_older_canvas_history_before_canvas_undo_can_drop_its_tail() {
        let (_directory, mut app) = app_fixture();
        app.pm().add_shot_node("first").unwrap();
        app.checkpoint();
        app.pm().nodes[0].x += 10.;
        app.checkpoint();
        app.pm().nodes[0].x += 10.;
        click_canvas_tool(&mut app, "Undo");
        assert_eq!((app.undo.len(), app.redo.len()), (1, 1));
        let canvas_x = app.p().nodes[0].x;
        app.playhead = 0.5;
        click_clip_tool(&mut app, "Split at playhead");
        let tail = app.p().shots[1].id.clone();
        click_canvas_tool(&mut app, "Undo");
        assert!(
            app.p()
                .nodes
                .iter()
                .any(|n| n.shot_id.as_deref() == Some(&tail)),
            "canvas Undo must not remove the split tail graph"
        );
        assert_eq!((app.undo.len(), app.redo.len()), (0, 0));
        assert_eq!(
            app.p().nodes[0].x,
            canvas_x,
            "invalidation preserves the current canvas edit"
        );
        assert!(app.sequence_history(false));
        assert_eq!(app.p().shots.len(), 3);
        app.p().validate().unwrap();
    }

    #[test]
    fn structural_cut_undo_and_redo_invalidate_newer_canvas_snapshots_without_restoring_them() {
        let (_directory, mut app) = app_fixture();
        app.pm().add_shot_node("first").unwrap();
        app.playhead = 0.5;
        click_clip_tool(&mut app, "Split at playhead");
        let tail = app.p().shots[1].id.clone();
        app.checkpoint();
        app.pm().nodes[0].x += 17.;
        let canvas_x = app.p().nodes[0].x;
        assert!(app.sequence_history(false));
        click_canvas_tool(&mut app, "Undo");
        assert!(
            !app.p()
                .nodes
                .iter()
                .any(|n| n.shot_id.as_deref() == Some(&tail)),
            "canvas Undo must not resurrect a deleted tail node"
        );
        assert_eq!((app.undo.len(), app.redo.len()), (0, 0));
        assert_eq!(app.p().nodes[0].x, canvas_x);
        app.checkpoint();
        app.pm().nodes[0].x += 19.;
        let canvas_x = app.p().nodes[0].x;
        assert!(app.sequence_history(true));
        click_canvas_tool(&mut app, "Undo");
        assert!(app
            .p()
            .nodes
            .iter()
            .any(|n| n.shot_id.as_deref() == Some(&tail)));
        assert_eq!((app.undo.len(), app.redo.len()), (0, 0));
        assert_eq!(app.p().nodes[0].x, canvas_x);
        assert!(app.sequence_history(false));
        app.p().validate().unwrap();
    }

    #[test]
    fn split_control_preserves_the_tail_bindings_variants_and_source_ranges() {
        let (_directory, mut app) = app_fixture();
        let p = app.pm();
        p.assets.push(Asset {
            id: "appearance".into(),
            kind: Kind::Image,
            ..Default::default()
        });
        for kind in [ConceptKind::Character, ConceptKind::Location] {
            let concept = p.add_concept(kind);
            p.nodes.iter_mut().find(|n| n.id == concept).unwrap().asset = Some("appearance".into());
            if kind == ConceptKind::Character {
                p.bind_concept_variant(&concept, "first", "appearance")
                    .unwrap();
            } else {
                p.bind_concept(&concept, "first").unwrap();
            }
        }
        p.shots[0].edit = Some(continuity::ShotEdit {
            asset_id: "take".into(),
            in_frame: 12,
            out_frame: 48,
            fps_num: 24,
            fps_den: 1,
        });
        let variants = p.shots[0].concept_variants.clone();
        app.playhead = 0.5;
        click_clip_tool(&mut app, "Split at playhead");
        let p = app.p();
        assert_eq!(p.shots.len(), 4);
        let tail = &p.shots[1];
        assert_eq!(
            p.concepts_for_shot(&tail.id).len(),
            2,
            "both actual graph bindings must follow the tail"
        );
        assert_eq!(tail.concept_variants, variants);
        assert_eq!(
            (
                p.shots[0].edit.as_ref().unwrap().in_frame,
                p.shots[0].edit.as_ref().unwrap().out_frame
            ),
            (12, 24)
        );
        assert_eq!(
            (
                tail.edit.as_ref().unwrap().in_frame,
                tail.edit.as_ref().unwrap().out_frame
            ),
            (24, 48)
        );
        assert_eq!(tail.video_asset, p.shots[0].video_asset);
        p.validate().unwrap();
        let tail_id = tail.id.clone();
        let p = app.pm();
        p.notes = "Authored after the split".into();
        p.shots[2].description = "A later unrelated edit".into();
        p.assets.push(Asset {
            id: "late-asset".into(),
            kind: Kind::Video,
            ..Default::default()
        });
        p.jobs.push(Job {
            id: "late-receipt".into(),
            status: "completed".into(),
            ..Default::default()
        });
        assert!(app.sequence_history(false));
        assert_eq!(app.p().shots.len(), 3);
        assert_eq!(app.p().shots[0].edit.as_ref().unwrap().out_frame, 48);
        assert!(!app
            .p()
            .nodes
            .iter()
            .any(|n| n.shot_id.as_deref() == Some(&tail_id)));
        assert!(app.sequence_history(true));
        assert_eq!(app.p().shots[1].id, tail_id);
        assert_eq!(app.p().concepts_for_shot(&tail_id).len(), 2);
        assert_eq!(app.p().shots[0].edit.as_ref().unwrap().out_frame, 24);
        assert_eq!(app.p().shots[2].description, "A later unrelated edit");
        assert_eq!(app.p().notes, "Authored after the split");
        assert!(app.p().assets.iter().any(|a| a.id == "late-asset"));
        assert!(app.p().jobs.iter().any(|j| j.id == "late-receipt"));
        app.p().validate().unwrap();
    }

    #[test]
    fn cut_edits_do_not_enter_the_canvas_only_undo_stack() {
        let (_directory, mut app) = app_fixture();
        click_clip_tool(&mut app, "Move later");
        assert_eq!(app.p().shots[0].id, "second");
        assert!(
            app.undo.is_empty(),
            "cut edits need their own restoration path"
        );
        app.pm().shots.insert(
            1,
            Shot {
                id: "later-shot".into(),
                scene: "scene".into(),
                duration: 1.,
                ..Default::default()
            },
        );
        assert!(app.sequence_history(false));
        assert_eq!(
            app.p()
                .shots
                .iter()
                .map(|s| s.id.as_str())
                .collect::<Vec<_>>(),
            ["first", "later-shot", "second", "third"]
        );
        assert!(app.sequence_history(true));
        assert_eq!(
            app.p()
                .shots
                .iter()
                .map(|s| s.id.as_str())
                .collect::<Vec<_>>(),
            ["second", "later-shot", "first", "third"]
        );
    }

    #[test]
    fn trim_undo_redo_restores_only_its_range_and_rejects_a_conflicting_new_cut() {
        let (_directory, mut app) = app_fixture();
        clip_tools_frame(&mut app, &egui::Context::default(), vec![]);
        let trim = app.sequence_editor.trim.as_mut().unwrap();
        trim.edit.in_frame = 12;
        trim.edit.out_frame = 36;
        click_clip_tool(&mut app, "Apply trim");
        assert_eq!(app.p().shots[0].edit.as_ref().unwrap().in_frame, 12);
        app.pm().shots[0].description = "New authored prompt".into();
        assert!(app.sequence_history(false));
        assert!(app.p().shots[0].edit.is_none());
        assert_eq!(app.p().shots[0].duration, 2.);
        assert_eq!(app.p().shots[0].description, "New authored prompt");
        assert!(app.sequence_history(true));
        assert_eq!(app.p().shots[0].duration, 1.);
        app.pm().shots[0].edit.as_mut().unwrap().in_frame = 14;
        let current = serde_json::to_value(app.p()).unwrap();
        assert!(!app.sequence_history(false));
        assert_eq!(serde_json::to_value(app.p()).unwrap(), current);
        assert_eq!(app.sequence_editor.history.undo.len(), 1);
    }

    #[test]
    fn undo_refuses_to_delete_a_tail_with_later_authorship_or_a_job() {
        for receipt in [false, true] {
            let (_directory, mut app) = app_fixture();
            app.playhead = 0.5;
            click_clip_tool(&mut app, "Split at playhead");
            let tail = app.p().shots[1].id.clone();
            if receipt {
                app.pm().jobs.push(Job {
                    id: "new-work".into(),
                    shot: Some(tail),
                    status: "submission_unknown".into(),
                    ..Default::default()
                });
            } else {
                app.pm().shots[1].description = "New authored tail".into();
            }
            let current = serde_json::to_value(app.p()).unwrap();
            assert!(!app.sequence_history(false));
            assert_eq!(serde_json::to_value(app.p()).unwrap(), current);
            assert_eq!(app.sequence_editor.history.undo.len(), 1);
            assert!(!app.notice.is_empty());
        }
    }

    #[test]
    fn undo_refuses_to_orphan_a_ready_preparation_or_recorded_scene_task() {
        for batch in [false, true] {
            let (_directory, mut app) = app_fixture();
            app.playhead = 0.5;
            click_clip_tool(&mut app, "Split at playhead");
            let tail = app.p().shots[1].id.clone();
            let project = app.p().id.clone();
            let preparation = json!({"id":"ready","operation_id":"prepare","params":{"shot_id":tail},
                "project":project,"status":"ready","error":null,"prepared":null,"auto_submit":false});
            let task = json!({"id":"batch","operation_id":"scene","params":{},"project":project,"status":"completed",
                "tasks":[{"shot":tail,"kind":"Video","preparation":null,"attempt":0}],"error":null});
            app.control_generations = serde_json::from_value(json!({
                "preparations":if batch {vec![]} else {vec![preparation]},
                "batches":if batch {vec![task]} else {vec![]},"exports":[]
            }))
            .unwrap();
            let current = serde_json::to_value(app.p()).unwrap();
            let work = serde_json::to_value(&app.control_generations).unwrap();
            assert!(!app.sequence_history(false));
            assert_eq!(serde_json::to_value(app.p()).unwrap(), current);
            assert_eq!(
                serde_json::to_value(&app.control_generations).unwrap(),
                work
            );
            assert_eq!(app.sequence_editor.history.undo.len(), 1);
            assert!(app.notice.contains("recorded generation work"));
        }
    }

    fn dialogue_tools_frame(
        app: &mut App,
        ctx: &egui::Context,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        let cut = sequence::Timeline::new(&app.visible_cut(), &app.p().assets);
        let scope = app.editor_scope();
        ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1100., 600.))),
                events,
                focused: true,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    app.sequence_dialogue_tools(ui, &scope, &cut, &cut.clips[0])
                });
            },
        )
    }

    #[test]
    fn accepted_dialogue_take_undo_redo_keeps_the_render_and_late_receipts() {
        let (_directory, mut app) = app_fixture();
        app.pm().assets.extend([
            Asset {
                id: "audio".into(),
                kind: Kind::Audio,
                ..Default::default()
            },
            Asset {
                id: "audition-video".into(),
                kind: Kind::Video,
                origin: "storycraft:timeline-export".into(),
                ..Default::default()
            },
        ]);
        app.pm().shots[0].edit = Some(continuity::ShotEdit {
            asset_id: "take".into(),
            in_frame: 12,
            out_frame: 48,
            fps_num: 24,
            fps_den: 1,
        });
        let cut = sequence::Timeline::new(&app.visible_cut(), &app.p().assets);
        app.sequence_editor.dialogue = Some(Dialogue {
            project: app.p().id.clone(),
            shot: "first".into(),
            revision: revision(&app.editor_scope(), &cut),
            audio: "audio".into(),
            render: Some("audition".into()),
        });
        app.control_generations = serde_json::from_value(json!({"preparations":[],"batches":[],"exports":[{
            "id":"audition","operation_id":"audition-operation","params":{},"project":app.p().id,
            "status":"completed","result":{"asset_id":"audition-video","output":"unused.mp4"},"error":null
        }]})).unwrap();
        let ctx = egui::Context::default();
        let position = text_position(
            &dialogue_tools_frame(&mut app, &ctx, vec![]),
            "Accept as new take",
        );
        for pressed in [true, false] {
            dialogue_tools_frame(
                &mut app,
                &ctx,
                vec![
                    egui::Event::PointerMoved(position),
                    egui::Event::PointerButton {
                        pos: position,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        assert_eq!(
            app.p().shots[0].video_asset.as_deref(),
            Some("audition-video")
        );
        assert_eq!(app.p().shots[0].edit.as_ref().unwrap().out_frame, 36);
        app.pm().jobs.push(Job {
            id: "late-receipt".into(),
            shot: Some("second".into()),
            ..Default::default()
        });
        let receipts = serde_json::to_value(&app.p().jobs).unwrap();
        let renders = serde_json::to_value(&app.control_generations).unwrap();
        assert!(app.sequence_history(false));
        assert_eq!(app.p().shots[0].video_asset.as_deref(), Some("take"));
        assert_eq!(app.p().shots[0].edit.as_ref().unwrap().in_frame, 12);
        assert_eq!(app.p().shots[0].edit.as_ref().unwrap().out_frame, 48);
        assert!(app
            .p()
            .shot_outputs("first")
            .iter()
            .any(|a| a.id == "audition-video"));
        assert!(app.sequence_history(true));
        assert_eq!(
            app.p().shots[0].video_asset.as_deref(),
            Some("audition-video")
        );
        assert_eq!(serde_json::to_value(&app.p().jobs).unwrap(), receipts);
        assert_eq!(
            serde_json::to_value(&app.control_generations).unwrap(),
            renders
        );
        assert!(app.p().assets.iter().any(|a| a.id == "audition-video"));
    }

    #[test]
    fn scope_changes_keep_cut_history_only_within_its_project() {
        let (_directory, mut app) = app_fixture();
        click_clip_tool(&mut app, "Move later");
        app.selected_scene = Some("scene".into());
        app.sync_sequence_scope();
        assert_eq!(app.sequence_editor.history.undo.len(), 1);
        app.w.projects.push(Project::new("Other project"));
        app.w.active = 1;
        app.sync_sequence_scope();
        assert!(app.sequence_editor.history.undo.is_empty());
        assert!(!app.sequence_history(false));
    }

    #[test]
    fn held_seek_below_picture_crosses_empty_and_still_clips_without_changing_the_edit_target() {
        let (_directory, mut app) = app_fixture();
        for shot in &mut app.pm().shots {
            shot.video_asset = None;
        }
        app.pm().assets.push(Asset {
            id: "still".into(),
            kind: Kind::Image,
            path: "unavailable-fixture.png".into(),
            ..Default::default()
        });
        app.pm().shots[1].anchor_asset = Some("still".into());
        let cut = sequence::Timeline::new(&app.visible_cut(), &app.p().assets);
        let ctx = egui::Context::default();
        let mut frame = |events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800., 600.))),
                    events,
                    focused: true,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| app.sequence_viewer(ui, 0., &cut, &[]));
                },
            )
        };
        let output = frame(vec![]);
        let rect = output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::epaint::Shape::Rect(r)
                    if r.fill == Color32::BLACK && r.rect.height() > 100. =>
                {
                    Some(r.rect)
                }
                _ => None,
            })
            .unwrap();
        let track = preview::sequencer_seek_rect(rect, ctx.style().spacing.item_spacing.y);
        let seek = |fraction| Pos2::new(track.left() + track.width() * fraction, track.center().y);
        let first = seek(0.4);
        frame(vec![
            egui::Event::PointerMoved(first),
            egui::Event::PointerButton {
                pos: first,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        frame(vec![egui::Event::PointerMoved(seek(0.8))]);
        frame(vec![egui::Event::PointerButton {
            pos: seek(0.8),
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        assert!(
            app.playhead > 4. && app.playhead < 5.5,
            "held seek must continue into the third clip: {}",
            app.playhead
        );
        assert_eq!(app.sequence_editor.clip.as_deref(), Some("first"));
        assert_eq!(app.selected_shot.as_deref(), Some("first"));
    }

    #[test]
    fn explicit_navigation_changes_the_editor_target_while_playback_does_not() {
        let (_directory, mut app) = app_fixture();
        app.seek_sequence(2.5);
        assert_eq!(app.sequence_selection().unwrap()["shot_id"], "first");
        app.control_command(
            "ui.navigate",
            json!({"page":"sequencer","shot_id":"second"}),
        )
        .unwrap();
        assert_eq!(app.sequence_selection().unwrap()["shot_id"], "second");
        assert_eq!(app.playhead, 2.);
    }

    #[test]
    fn fractional_source_ranges_use_the_same_per_clip_24fps_slots_as_export() {
        let (mut shots, assets) = fixture();
        for shot in &mut shots {
            shot.edit = Some(continuity::ShotEdit {
                asset_id: "take".into(),
                in_frame: 7,
                out_frame: 39,
                fps_num: 30,
                fps_den: 1,
            });
        }
        let cut = sequence::Timeline::new(&shots, &assets);
        for (index, shot) in shots.iter().enumerate() {
            let context = selection("project", "cut", &cut, &shot.id).unwrap();
            assert_eq!(
                context["selected"]["timeline_frames_half_open"],
                json!([index * 26, (index + 1) * 26])
            );
            assert_eq!(
                context["source_seconds_half_open"],
                json!([7. / 30., 39. / 30.])
            );
        }
        assert_eq!(frame(cut.duration), 78);
    }

    fn fixture() -> (Vec<Shot>, Vec<Asset>) {
        let asset = Asset {
            id: "take".into(),
            kind: Kind::Video,
            ..Default::default()
        };
        let shots = ["first", "second", "third"]
            .into_iter()
            .map(|id| Shot {
                id: id.into(),
                title: id.into(),
                duration: 2.,
                video_asset: Some(asset.id.clone()),
                ..Default::default()
            })
            .collect();
        (shots, vec![asset])
    }

    #[test]
    fn selected_clip_context_reads_adjacent_shots_and_detects_a_reorder_or_trim() {
        let (mut shots, assets) = fixture();
        let first_cut = sequence::Timeline::new(&shots, &assets);
        let prior = selection("project", "cut", &first_cut, "second").unwrap();
        assert_eq!(
            prior["selected"]["timeline_frames_half_open"],
            json!([48, 96])
        );
        assert_eq!(prior["previous"]["shot_id"], "first");
        assert_eq!(prior["next"]["shot_id"], "third");
        shots.swap(0, 1);
        let revised = sequence::Timeline::new(&shots, &assets);
        assert_ne!(
            prior["revision"],
            selection("project", "cut", &revised, "second").unwrap()["revision"]
        );
        let (edit, _) = source_edit(&shots[0], &assets[0], &revised.clips[0]);
        let (before, after) = split_take(&edit, 0.75).unwrap();
        assert_eq!(
            (
                before.in_frame,
                before.out_frame,
                after.in_frame,
                after.out_frame
            ),
            (0, 18, 18, 48)
        );
        assert_eq!(before.asset_id, after.asset_id);
        assert!(split_take(&edit, 0.).is_none());
        assert!(split_take(&edit, 2.).is_none());
        shots[0].edit = Some(before);
        let shortened = sequence::Timeline::new(&shots, &assets);
        assert_ne!(revision("cut", &revised), revision("cut", &shortened));
    }
}
