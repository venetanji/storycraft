use crate::model::{Asset, Kind, Shot};

pub const FPS: f64 = 24.;
pub const MAX_EDIT_FRAME: u64 = 24 * 60 * 60 * 24;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum AudioRole {
    Voice,
    Effect,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum AudioScope {
    Scene(String),
    Collection(String),
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AudioPlacement {
    pub id: String,
    pub scope: AudioScope,
    pub asset_id: String,
    pub sha256: String,
    pub role: AudioRole,
    pub start: u64,
    pub source_frames: u64,
    pub frames: u64,
}

impl AudioPlacement {
    pub fn end(&self) -> u64 {
        self.start + self.frames
    }
}

pub fn validate_audio(project: &crate::model::Project) -> anyhow::Result<()> {
    let mut ids = std::collections::HashSet::new();
    let mut revisions = std::collections::HashMap::new();
    for clip in &project.edit_audio {
        if clip.id.is_empty()
            || !ids.insert(&clip.id)
            || revisions
                .insert(&clip.asset_id, &clip.sha256)
                .is_some_and(|prior| prior != &clip.sha256)
            || clip.start >= MAX_EDIT_FRAME
            || !(1..=MAX_EDIT_FRAME).contains(&clip.source_frames)
            || !(1..=clip.source_frames).contains(&clip.frames)
            || clip.sha256.len() != 64
            || !clip.sha256.bytes().all(|byte| byte.is_ascii_hexdigit())
            || !project
                .assets
                .iter()
                .any(|asset| asset.id == clip.asset_id && asset.kind == Kind::Audio)
            || matches!(&clip.scope, AudioScope::Scene(id) if !project.scenes.iter().any(|scene| &scene.id == id))
        {
            anyhow::bail!("Invalid saved audio placement");
        }
    }
    Ok(())
}

pub fn cut_frames(cut: &Timeline) -> u64 {
    cut.clips
        .last()
        .map_or(0, |clip| clip.start_frame + clip.frames)
}

/// Use the closest picture boundary, choosing the earlier one on a tie.
pub fn nearest_boundary(cut: &Timeline, at: f64) -> usize {
    cut.clips
        .iter()
        .map(|clip| clip.start_frame)
        .chain(std::iter::once(cut_frames(cut)))
        .enumerate()
        .min_by(|(_, a), (_, b)| (*a as f64 - at).abs().total_cmp(&(*b as f64 - at).abs()))
        .map_or(0, |(index, _)| index)
}

pub fn snapped_audio_start(cut: &Timeline, at: f64, within: f64) -> u64 {
    let boundary = nearest_boundary(cut, at);
    let end = cut_frames(cut);
    let cut_frame = cut.clips.get(boundary).map_or(end, |clip| clip.start_frame);
    let frame = if cut_frame < end && (cut_frame as f64 - at).abs() <= within {
        cut_frame
    } else {
        at.round().max(0.) as u64
    };
    frame.min(end.saturating_sub(1)).min(MAX_EDIT_FRAME - 1)
}

pub fn frames(seconds: f64) -> u64 {
    // Match Python's per-clip export rounding, including exact half-frame ties.
    (seconds * FPS).round_ties_even().max(0.) as u64
}

pub struct Clip {
    pub shot_id: String,
    pub title: String,
    pub description: String,
    pub start: f64,
    pub duration: f64,
    pub source_start: f64,
    pub black_gap: bool,
    pub start_frame: u64,
    pub frames: u64,
    pub video: Option<Asset>,
    pub anchor: Option<Asset>,
}

impl Clip {
    pub fn timeline_duration(&self) -> f64 {
        self.frames as f64 / FPS
    }

    pub fn end(&self) -> f64 {
        // Use the exact same frame index as the next clip's start. Adding
        // two floating-point times can straddle that boundary by one ulp.
        (self.start_frame + self.frames) as f64 / FPS
    }
}

pub struct Timeline {
    pub clips: Vec<Clip>,
    pub duration: f64,
}

impl Timeline {
    pub fn new(shots: &[Shot], assets: &[Asset]) -> Self {
        let mut start_frame = 0;
        let clips = shots
            .iter()
            .map(|shot| {
                let planned = if shot.duration.is_finite() && shot.duration > 0. {
                    shot.duration as f64
                } else {
                    1.
                };
                let media = |slot: &Option<String>, kind: Kind| {
                    if shot.black_gap {
                        return None;
                    }
                    assets
                        .iter()
                        .find(|a| Some(&a.id) == slot.as_ref() && a.kind == kind)
                        .cloned()
                };
                let video = media(&shot.video_asset, Kind::Video)
                    .or_else(|| media(&shot.asset, Kind::Video));
                let edit = shot.edit.as_ref().filter(|e| {
                    video.as_ref().is_some_and(|a| a.id == e.asset_id)
                        && e.in_frame < e.out_frame
                        && e.fps_num > 0
                        && e.fps_den > 0
                });
                let duration = edit.map_or(planned, |e| e.duration());
                let frames = frames(duration);
                let clip = Clip {
                    shot_id: shot.id.clone(),
                    title: if shot.black_gap {
                        "Black gap".into()
                    } else {
                        shot.title.clone()
                    },
                    description: shot.description.clone(),
                    start: start_frame as f64 / FPS,
                    duration,
                    source_start: edit.map_or(0., |e| e.start()),
                    black_gap: shot.black_gap,
                    start_frame,
                    frames,
                    video,
                    anchor: media(&shot.anchor_asset, Kind::Image)
                        .or_else(|| media(&shot.asset, Kind::Image)),
                };
                start_frame += frames;
                clip
            })
            .collect();
        Self {
            clips,
            duration: start_frame as f64 / FPS,
        }
    }

    pub fn at(&self, time: f64) -> Option<(&Clip, f64)> {
        let time = if time.is_finite() {
            time.clamp(0., self.duration)
        } else {
            0.
        };
        self.clips
            .iter()
            .find(|clip| time < clip.end())
            .or_else(|| self.clips.last())
            .map(|clip| (clip, (time - clip.start).clamp(0., clip.duration)))
    }

    pub fn video_position(&self, index: usize, source_position: f64, eof: bool) -> f64 {
        let clip = &self.clips[index];
        let position = if source_position.is_finite() {
            (source_position - clip.source_start).max(0.)
        } else {
            0.
        };
        if eof || position >= clip.duration.min(clip.timeline_duration()) {
            clip.end()
        } else {
            (clip.start + position).min(clip.end())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Asset, Kind, Shot};

    #[test]
    fn trims_seek_the_retained_source_and_do_not_follow_replacement_takes() {
        let mut shot = Shot {
            id: "a".into(),
            duration: 18.,
            video_asset: Some("take-a".into()),
            edit: Some(crate::continuity::ShotEdit {
                asset_id: "take-a".into(),
                in_frame: 24,
                out_frame: 72,
                fps_num: 24,
                fps_den: 1,
            }),
            ..Default::default()
        };
        let assets = vec![
            Asset {
                id: "take-a".into(),
                kind: Kind::Video,
                ..Default::default()
            },
            Asset {
                id: "take-b".into(),
                kind: Kind::Video,
                ..Default::default()
            },
        ];
        let cut = Timeline::new(
            &[
                shot.clone(),
                Shot {
                    id: "b".into(),
                    duration: 3.,
                    ..Default::default()
                },
            ],
            &assets,
        );
        assert_eq!(cut.clips[0].source_start, 1.);
        assert_eq!(cut.clips[0].duration, 2.);
        assert_eq!(cut.video_position(0, 1.5, false), 0.5);
        assert_eq!(
            cut.at(cut.video_position(0, 3., false)).unwrap().0.shot_id,
            "b"
        );
        shot.video_asset = Some("take-b".into());
        let replacement = Timeline::new(&[shot], &assets);
        assert_eq!(replacement.duration, 18.);
        assert_eq!(replacement.clips[0].source_start, 0.);
    }

    #[test]
    fn scene_cut_uses_editorial_order_and_keeps_ungenerated_shots() {
        let shots = vec![
            Shot {
                id: "first".into(),
                duration: 2.,
                video_asset: Some("video".into()),
                ..Default::default()
            },
            Shot {
                id: "gap".into(),
                duration: 3.,
                anchor_asset: Some("anchor".into()),
                ..Default::default()
            },
            Shot {
                id: "last".into(),
                duration: 4.,
                ..Default::default()
            },
        ];
        let assets = vec![
            Asset {
                id: "video".into(),
                kind: Kind::Video,
                path: "first.mp4".into(),
                ..Default::default()
            },
            Asset {
                id: "anchor".into(),
                kind: Kind::Image,
                path: "gap.png".into(),
                ..Default::default()
            },
        ];
        let cut = Timeline::new(&shots, &assets);
        assert_eq!(cut.duration, 9.);
        assert_eq!(cut.clips.len(), 3);
        assert_eq!(cut.at(1.5).unwrap().0.shot_id, "first");
        let (gap, offset) = cut.at(2.).unwrap();
        assert_eq!(gap.shot_id, "gap");
        assert_eq!(offset, 0.);
        assert!(gap.video.is_none());
        assert_eq!(gap.anchor.as_ref().unwrap().id, "anchor");
        let (last, offset) = cut.at(9.).unwrap();
        assert_eq!(last.shot_id, "last");
        assert_eq!(offset, 4.);
    }

    #[test]
    fn each_fractional_cut_uses_the_next_clips_exact_start_frame() {
        // Use non-binary fractions for both clip starts and durations. The
        // old start + duration arithmetic could leave at(end) on the old shot.
        let shots: Vec<_> = [1, 5, 8, 2, 7, 11, 1, 2, 3, 4, 9, 5]
            .into_iter()
            .enumerate()
            .map(|(i, frames)| Shot {
                id: i.to_string(),
                duration: frames as f32 / FPS as f32,
                ..Default::default()
            })
            .collect();
        let cut = Timeline::new(&shots, &[]);
        for i in 0..cut.clips.len() - 1 {
            let next = &cut.clips[i + 1];
            for eof in [true, false] {
                let time = cut.video_position(i, cut.clips[i].timeline_duration(), eof);
                assert_eq!(time, next.start);
                let (clip, local) = cut.at(time).unwrap();
                assert_eq!(clip.shot_id, next.shot_id);
                assert_eq!(local, 0.);
            }
        }
    }

    #[test]
    fn video_end_advances_to_the_next_shot_without_losing_editorial_timing() {
        let cut = Timeline::new(
            &[
                Shot {
                    id: "a".into(),
                    duration: 18.,
                    ..Default::default()
                },
                Shot {
                    id: "b".into(),
                    duration: 17.,
                    ..Default::default()
                },
            ],
            &[],
        );
        assert_eq!(cut.video_position(0, 17.8, false), 17.8);
        assert_eq!(cut.video_position(0, 18.04, false), 18.);
        assert_eq!(
            cut.at(cut.video_position(0, 18.04, false))
                .unwrap()
                .0
                .shot_id,
            "b"
        );
        assert_eq!(cut.video_position(1, 12., true), 35.);
        assert_eq!(cut.at(35.).unwrap().0.shot_id, "b");
    }

    #[test]
    fn invalid_durations_cannot_stall_the_cut_and_video_slots_stay_distinct() {
        let shots = vec![Shot {
            id: "a".into(),
            duration: f32::NAN,
            asset: Some("legacy-image".into()),
            video_asset: Some("movie".into()),
            ..Default::default()
        }];
        let assets = vec![
            Asset {
                id: "legacy-image".into(),
                kind: Kind::Image,
                ..Default::default()
            },
            Asset {
                id: "movie".into(),
                kind: Kind::Video,
                ..Default::default()
            },
        ];
        let cut = Timeline::new(&shots, &assets);
        assert!(cut.duration.is_finite() && cut.duration > 0.);
        assert_eq!(cut.clips[0].video.as_ref().unwrap().id, "movie");
        assert_eq!(cut.clips[0].anchor.as_ref().unwrap().id, "legacy-image");
        assert!(Timeline::new(&[], &[]).at(0.).is_none());
    }
}
