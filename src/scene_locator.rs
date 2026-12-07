//! Optional editorial location cards. Run timing is shared by preview and export.
use crate::{model::Project, sequence::Timeline};
use eframe::egui::{self, Align2, Color32, FontFamily, FontId, Pos2, Rect, Vec2};
use serde::{Deserialize, Serialize};

pub const CARD_FRAMES: u64 = 72;

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct SceneLocator {
    #[serde(default)]
    pub place: String,
    #[serde(default)]
    pub date: String,
}

impl SceneLocator {
    pub fn normalized(&self) -> Self {
        fn line(value: &str, max: usize) -> String {
            value.split_whitespace().collect::<Vec<_>>().join(" ").chars()
                .filter(|c| !c.is_control()).take(max).collect()
        }
        Self { place: line(&self.place, 42), date: line(&self.date, 32) }
    }
}

#[derive(Clone, Serialize)]
pub struct Cue {
    pub place: String,
    pub date: String,
    pub offset_frames: u64,
    pub show_frames: u64,
}

pub fn cues(project: &Project, cut: &Timeline) -> Vec<Option<Cue>> {
    let shots: std::collections::HashMap<_, _> = project.shots.iter()
        .map(|s| (s.id.as_str(), s.scene.as_str())).collect();
    let scenes: std::collections::HashMap<_, _> = project.scenes.iter()
        .map(|s| (s.id.as_str(), &s.locator)).collect();
    let mut previous = None;
    let mut entry_frame = 0;
    cut.clips.iter().map(|clip| {
        if clip.frames == 0 || clip.black_gap { return None; }
        let scene = shots.get(clip.shot_id.as_str()).copied();
        if scene != previous {
            entry_frame = clip.start_frame;
            previous = scene;
        }
        let locator = scenes.get(scene?).and_then(|l| l.as_ref())?.normalized();
        let offset_frames = clip.start_frame - entry_frame;
        if locator.place.is_empty() || offset_frames >= CARD_FRAMES { return None; }
        Some(Cue {
            place: locator.place,
            date: locator.date,
            offset_frames,
            show_frames: clip.frames.min(CARD_FRAMES - offset_frames),
        })
    }).collect()
}

// Same safe area, ivory/oxblood palette and type hierarchy as the exported card.
pub fn paint(ui: &egui::Ui, picture: Rect, cue: &Cue, frame: u64) {
    if frame >= cue.show_frames || picture.width() < 80. { return; }
    let w = picture.width();
    let h = picture.height();
    let unit = h.min(w * 9. / 16.);
    let x = picture.left() + w * 0.065;
    let y = picture.bottom() - h * 0.285;
    let panel = Rect::from_min_size(Pos2::new(x, y), Vec2::new(w * 0.53, unit * 0.139));
    let p = ui.painter().with_clip_rect(picture.intersect(ui.clip_rect()));
    p.rect_filled(panel, 0., Color32::from_black_alpha(197));
    p.rect_filled(
        Rect::from_min_size(panel.min, Vec2::new((unit * 0.004).max(1.), panel.height())),
        0., Color32::from_rgb(159, 50, 56),
    );
    let left = x + unit * 0.022;
    let ivory = Color32::from_rgb(232, 218, 190);
    let label_size = (unit * 0.048).min(w * 0.47 / cue.place.chars().count().max(12) as f32);
    p.text(Pos2::new(left, y + unit * if cue.date.is_empty() { 0.044 } else { 0.024 }),
        Align2::LEFT_TOP, &cue.place, FontId::new(label_size, FontFamily::Proportional), ivory);
    if !cue.date.is_empty() {
        let date_size = (unit * 0.025).min(w * 0.47 / cue.date.chars().count().max(12) as f32);
        p.text(Pos2::new(left, y + unit * 0.091), Align2::LEFT_TOP, &cue.date,
            FontId::monospace(date_size), Color32::from_rgb(201, 180, 150));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Scene, Shot};
    #[test]
    fn follows_consecutive_shots_and_reappears_only_on_scene_reentry() {
        let mut project = Project::new("Klaus");
        project.scenes.push(Scene { id: "stockholm".into(),
            locator: Some(SceneLocator { place: "  Stockholm\n".into(), date: "Winter 1393–94".into() }),
            ..Default::default() });
        for (i, (scene, duration)) in [("stockholm", 1.), ("stockholm", 4.),
            ("stockholm", 2.), ("other", 1.), ("stockholm", 1.)].into_iter().enumerate() {
            project.shots.push(Shot { id: i.to_string(), scene: scene.into(), duration, ..Default::default() });
        }
        let rows = cues(&project, &Timeline::new(&project.shots, &[]));
        let bounds: Vec<_> = rows.iter().map(|c| c.as_ref()
            .map(|c| (c.offset_frames, c.show_frames))).collect();
        assert_eq!(bounds, [Some((0, 24)), Some((24, 48)), None, None, Some((0, 24))]);
        assert_eq!(rows[1].as_ref().unwrap().place, "Stockholm");
        assert!(serde_json::from_str::<Scene>(
            r#"{"id":"old","title":"Old","description":"","collection":"Cut"}"#
        ).unwrap().locator.is_none());
    }
}
