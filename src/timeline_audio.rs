use super::*;
use crate::{
    filmcraft,
    model::Asset,
    sequence::{AudioPlacement, AudioRole, Clip, FPS},
};
use std::{collections::HashMap, path::Path};

const MAX_PLAYERS: usize = 8;
const WARMUP_FRAMES: f64 = FPS * 0.35;

struct Cue {
    placement: AudioPlacement,
    worker: Worker,
    playing: bool,
}

#[derive(Default)]
pub struct TimelineAudio {
    cues: Vec<Cue>,
    checked: HashMap<(PathBuf, String), Result<PathBuf, String>>,
    seen: bool,
    pub issue: Option<String>,
    #[cfg(test)]
    null_output: bool,
}

impl TimelineAudio {
    pub fn stop(&mut self) {
        self.cues.clear();
        self.checked.clear();
        self.issue = None;
    }

    pub fn finish_frame(&mut self) {
        if !std::mem::take(&mut self.seen) {
            self.stop();
        }
    }

    fn path(
        &mut self,
        root: &Path,
        clip: &AudioPlacement,
        asset: &Asset,
    ) -> Result<PathBuf, String> {
        self.checked
            .entry((PathBuf::from(&asset.path), clip.sha256.clone()))
            .or_insert_with(|| {
                let path = filmcraft::managed_audio(root, asset).map_err(|err| err.to_string())?;
                filmcraft::verify_audio(&path, asset, Some(&clip.sha256))
                    .map_err(|err| err.to_string())?;
                filmcraft::audio_frames(&path, asset).map_err(|err| err.to_string())?;
                Ok(path)
            })
            .clone()
    }

    pub fn suppresses_source(
        &mut self,
        root: &Path,
        picture: &Clip,
        audio: &[(AudioPlacement, Asset)],
    ) -> bool {
        audio.iter().any(|(clip, asset)| {
            clip.role == AudioRole::Voice
                && clip.start < picture.start_frame + picture.frames
                && clip.end() > picture.start_frame
                && self.path(root, clip, asset).is_ok()
        })
    }

    pub fn update(
        &mut self,
        ctx: &egui::Context,
        root: &Path,
        audio: &[(AudioPlacement, Asset)],
        clock: Transport,
        ready: bool,
        muted: bool,
    ) {
        self.seen = true;
        if !clock.playing || muted || clock.position >= clock.duration {
            self.stop();
            return;
        }

        let at = clock.position * FPS;
        let mut upcoming: Vec<_> = audio
            .iter()
            .filter(|(clip, _)| {
                clip.start as f64 <= at + WARMUP_FRAMES
                    && clip.end() as f64 > at
                    && (clip.start as f64) < clock.duration * FPS
            })
            .collect();
        upcoming.sort_by_key(|(clip, _)| (clip.start, &clip.id));
        self.issue = (upcoming.len() > MAX_PLAYERS).then(|| format!(
            "Preview plays up to {MAX_PLAYERS} overlapping audio clips. FilmCraft includes all placements."
        ));
        upcoming.truncate(MAX_PLAYERS);
        self.cues
            .retain(|cue| upcoming.iter().any(|(clip, _)| cue.placement == *clip));
        for (clip, asset) in upcoming {
            let source_time = (clock.position - clip.start as f64 / FPS).max(0.);
            if let Some(cue) = self.cues.iter_mut().find(|cue| cue.placement == *clip) {
                let Ok(snapshot) = cue.worker.shared.try_lock() else {
                    continue;
                };
                if let Some(error) = &snapshot.error {
                    self.issue = Some(format!("{}: {error}", asset.name));
                }
                if snapshot.token == 0
                    || snapshot.loading
                    || snapshot.seeking
                    || snapshot.error.is_some()
                {
                    if cue.playing && !ready {
                        let _ = cue.worker.tx.send(Command::Pause(true));
                        cue.playing = false;
                    }
                    continue;
                }
                let active = ready && clip.start as f64 <= at;
                let drift = (snapshot.position - source_time).abs();
                if active && drift > if cue.playing { 0.18 } else { 0.08 } {
                    let _ = cue.worker.tx.send(Command::Pause(true));
                    let _ = cue.worker.tx.send(Command::Seek(source_time));
                    cue.playing = false;
                } else if cue.playing != active {
                    let _ = cue.worker.tx.send(Command::Pause(!active));
                    cue.playing = active;
                }
            } else {
                match self.path(root, clip, asset) {
                    Ok(path) => {
                        #[cfg(test)]
                        let device = self.null_output.then(|| "null".into());
                        #[cfg(not(test))]
                        let device = None;
                        let worker = Worker::spawn_mode(ctx.clone(), device, true);
                        let _ = worker.tx.send(Command::LoadAudioAt(path, 1, source_time));
                        self.cues.push(Cue {
                            placement: clip.clone(),
                            worker,
                            playing: false,
                        });
                    }
                    Err(error) => self.issue = Some(error),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layered_local_audio_follows_the_cut_clock_and_preserves_unvoiced_source() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("assets");
        std::fs::create_dir(&folder).unwrap();
        let path = folder.join("tone.wav");
        assert!(std::process::Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "sine=duration=2",
                "-c:a",
                "pcm_s16le"
            ])
            .arg(&path)
            .status()
            .unwrap()
            .success());
        let asset = Asset {
            id: "a".into(),
            name: "Synthetic tone".into(),
            path: path.to_string_lossy().into_owned(),
            kind: crate::model::Kind::Audio,
            ..Default::default()
        };
        let sha = filmcraft::verify_audio(&path, &asset, None).unwrap();
        let placement = |id, start, role| {
            (
                AudioPlacement {
                    id: String::from(id),
                    asset_id: asset.id.clone(),
                    sha256: sha.clone(),
                    scope: crate::sequence::AudioScope::Collection("test".into()),
                    start,
                    frames: 48,
                    source_frames: 48,
                    role,
                },
                asset.clone(),
            )
        };
        let audio = [
            placement("voice", 12, AudioRole::Voice),
            placement("fx", 18, AudioRole::Effect),
        ];
        let picture = crate::sequence::Timeline::new(
            &[
                crate::model::Shot {
                    duration: 1.,
                    ..Default::default()
                },
                crate::model::Shot {
                    duration: 1.,
                    ..Default::default()
                },
                crate::model::Shot {
                    duration: 1.,
                    ..Default::default()
                },
                crate::model::Shot {
                    duration: 1.,
                    ..Default::default()
                },
            ],
            &[],
        );
        let mut mixer = TimelineAudio {
            null_output: true,
            ..Default::default()
        };
        assert!(mixer.suppresses_source(root.path(), &picture.clips[0], &audio));
        assert!(!mixer.suppresses_source(root.path(), &picture.clips[0], &audio[1..]));
        assert!(!mixer.suppresses_source(root.path(), &picture.clips[3], &audio));

        let ctx = egui::Context::default();
        let clock = Transport {
            position: 1.25,
            duration: 4.,
            playing: true,
        };
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            mixer.update(&ctx, root.path(), &audio, clock, true, false);
            assert!(mixer.issue.is_none(), "{:?}", mixer.issue);
            if mixer.cues.len() == 2
                && mixer.cues.iter().all(|cue| {
                    let state = cue.worker.shared.lock().unwrap();
                    cue.playing && !state.paused && (0.35..=1.0).contains(&state.position)
                })
            {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "audio streams did not start at their offsets"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        mixer.update(&ctx, root.path(), &audio, clock, false, false);
        assert!(mixer.cues.iter().all(|cue| !cue.playing));
        mixer.update(
            &ctx,
            root.path(),
            &audio,
            Transport {
                position: 2.5,
                ..clock
            },
            true,
            false,
        );
        assert_eq!(mixer.cues.len(), 1);
        assert_eq!(mixer.cues[0].placement.role, AudioRole::Effect);
        mixer.update(
            &ctx,
            root.path(),
            &audio,
            Transport {
                playing: false,
                ..clock
            },
            true,
            false,
        );
        assert!(mixer.cues.is_empty());

        std::fs::write(&path, b"changed").unwrap();
        assert!(!mixer.suppresses_source(root.path(), &picture.clips[0], &audio));
    }
}
