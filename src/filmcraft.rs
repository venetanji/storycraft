//! Portable, editable handoff for the FilmCraft OTIO importer.
use crate::{
    inputs,
    model::{id, Asset, Kind},
    sequence::{self, AudioPlacement, AudioRole, Timeline},
};
use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

pub struct Export {
    pub root: PathBuf,
    pub name: String,
    pub cut: Timeline,
    pub audio: Vec<(AudioPlacement, Asset)>,
}

#[derive(Clone)]
struct AudioClip {
    at: f64,
    duration: f64,
    item: Value,
}

struct Package {
    root: PathBuf,
    target: PathBuf,
    serial: usize,
    copied: HashMap<String, (String, Value)>,
    native: HashMap<String, String>,
}

impl Drop for Package {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.target);
    }
}

impl Package {
    fn source(&self, asset: &Asset) -> Result<PathBuf> {
        let source = Path::new(&asset.path)
            .canonicalize()
            .with_context(|| format!("Media unavailable: {}", asset.name))?;
        let local_export = asset.origin == "storycraft:timeline-export"
            && source.starts_with(self.root.join("exports"));
        if !source.is_file() || (!source.starts_with(self.root.join("assets")) && !local_export) {
            bail!(
                "Media is outside the workspace media folders: {}",
                asset.name
            );
        }
        Ok(source)
    }

    fn media(&mut self, asset: &Asset) -> Result<(String, Value)> {
        if let Some(row) = self.copied.get(&asset.id) {
            return Ok(row.clone());
        }
        let source = self.source(asset)?;
        let extension = source
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !matches!(
            extension.as_str(),
            "mp4" | "mov" | "png" | "jpg" | "jpeg" | "webp" | "mp3" | "wav" | "flac"
        ) {
            bail!("Unsupported FilmCraft media file: {}", asset.name);
        }
        self.serial += 1;
        let url = format!("media/{:04}.{extension}", self.serial);
        let dest = self.target.join(&url);
        fs::copy(&source, &dest).with_context(|| format!("Copy {}", asset.name))?;
        if let Some(expected) = &asset.sha256 {
            let actual = inputs::sha256_file(&dest, &asset.name).map_err(anyhow::Error::msg)?;
            if !expected.eq_ignore_ascii_case(&actual) {
                bail!("{} changed since it was saved.", asset.name);
            }
        }
        let probe = if asset.kind == Kind::Image {
            Value::Null
        } else {
            probe(&dest, asset.kind == Kind::Audio)?
        };
        let row = (url, probe);
        self.copied.insert(asset.id.clone(), row.clone());
        Ok(row)
    }

    fn native_audio(&mut self, asset: &Asset, url: &str) -> Result<String> {
        if let Some(url) = self.native.get(&asset.id) {
            return Ok(url.clone());
        }
        self.serial += 1;
        let audio = format!("media/{:04}-source.wav", self.serial);
        let output = Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-v",
                "error",
                "-protocol_whitelist",
                "file,pipe",
                "-i",
            ])
            .arg(self.target.join(url))
            .args([
                "-map",
                "0:a:0",
                "-vn",
                "-af",
                "aresample=48000:async=1:first_pts=0",
                "-c:a",
                "pcm_s16le",
            ])
            .arg(self.target.join(&audio))
            .output()
            .context(
                "FilmCraft export requires FFmpeg to expose the source audio on its own track",
            )?;
        if !output.status.success() {
            bail!(
                "Could not extract the embedded soundtrack for {}",
                asset.name
            );
        }
        self.native.insert(asset.id.clone(), audio.clone());
        Ok(audio)
    }
}

pub fn write(spec: Export, parent: &Path) -> Result<PathBuf> {
    let root = spec
        .root
        .canonicalize()
        .context("Workspace is unavailable")?;
    let (last_index, _) = spec
        .cut
        .clips
        .iter()
        .enumerate()
        .rev()
        .find(|(_, c)| c.frames > 0)
        .ok_or_else(|| anyhow!("Add picture or an intentional black gap before exporting."))?;
    let key = id();
    let parent = parent
        .canonicalize()
        .context("Export folder is unavailable")?;
    let target = parent.join(format!(".storycraft-{key}.part"));
    fs::create_dir(&target)?;
    let mut package = Package {
        root,
        target,
        serial: 0,
        copied: HashMap::new(),
        native: HashMap::new(),
    };
    fs::create_dir(package.target.join("media"))?;

    let mut voice = Vec::new();
    let mut effects = Vec::new();
    let mut verified_audio = HashMap::<String, String>::new();
    for (placement, mut asset) in spec.audio {
        let end = sequence::cut_frames(&spec.cut).min(placement.end());
        if end <= placement.start {
            continue;
        }
        if placement.asset_id != asset.id || asset.kind != Kind::Audio {
            bail!("Choose a valid audio take for the FilmCraft edit.");
        }
        if let Some(previous) = verified_audio.insert(asset.id.clone(), placement.sha256.clone()) {
            if previous != placement.sha256 {
                bail!("{} has conflicting saved take revisions.", asset.name);
            }
        }
        asset.sha256 = Some(placement.sha256);
        let (url, probe) = package.media(&asset)?;
        let at = placement.start as f64 / sequence::FPS;
        let duration = (end - placement.start) as f64 / sequence::FPS;
        let total = stream_duration(&probe, "audio")
            .ok_or_else(|| anyhow!("{} has no readable audio duration.", asset.name))?;
        if duration > total + 0.000_01 {
            bail!("The saved range no longer fits {}.", asset.name);
        }
        let item = clip(&asset.name, &url, 0., duration, total);
        let row = AudioClip { at, duration, item };
        match placement.role {
            AudioRole::Voice => voice.push(row),
            AudioRole::Effect => effects.push(row),
        }
    }

    let mut picture = Vec::new();
    let mut native = Vec::new();
    let mut muted = Vec::new();
    for (index, cut) in spec
        .cut
        .clips
        .iter()
        .enumerate()
        .filter(|(_, c)| c.frames > 0)
    {
        let duration = cut.timeline_duration();
        if cut.black_gap {
            picture.push(black_gap(duration, index == last_index));
            continue;
        }
        let asset = cut.video.as_ref().or(cut.anchor.as_ref()).ok_or_else(|| {
            anyhow!(
                "{} needs a selected take or still before FilmCraft export.",
                cut.title
            )
        })?;
        let (url, probe) = package.media(asset)?;
        if asset.kind == Kind::Image {
            picture.push(clip(&cut.title, &url, 0., duration, duration));
            continue;
        }
        let total = stream_duration(&probe, "video")
            .ok_or_else(|| anyhow!("{} has no readable video duration.", asset.name))?;
        let playable_frames = sequence::frames((total - cut.source_start).max(0.)).min(cut.frames);
        if playable_frames == 0 {
            bail!("{} starts after the end of its selected take.", cut.title);
        }
        let playable = playable_frames as f64 / sequence::FPS;
        picture.push(clip(&cut.title, &url, cut.source_start, playable, total));
        if playable_frames < cut.frames {
            picture.push(black_gap(
                (cut.frames - playable_frames) as f64 / sequence::FPS,
                index == last_index,
            ));
        }

        if let Some(audio_length) = stream_duration(&probe, "audio") {
            let retained = playable.min(audio_length - cut.source_start);
            if retained > 0. {
                let soundtrack = package.native_audio(asset, &url)?;
                let item = clip(
                    &cut.title,
                    &soundtrack,
                    cut.source_start,
                    retained,
                    audio_length,
                );
                let row = AudioClip {
                    at: cut.start,
                    duration: retained,
                    item,
                };
                if voice
                    .iter()
                    .any(|voice| voice.at < cut.end() && voice.at + voice.duration > cut.start)
                {
                    muted.push(row);
                } else {
                    native.push(row);
                }
            }
        }
    }

    let mut tracks = vec![track("Picture", "Video", picture, false)];
    add_audio_tracks(&mut tracks, "Shot audio", native, false);
    add_audio_tracks(
        &mut tracks,
        "Shot audio (muted under approved voice)",
        muted,
        true,
    );
    add_audio_tracks(&mut tracks, "Approved voice", voice, false);
    add_audio_tracks(&mut tracks, "Sound effects", effects, false);
    let mut stack = collection("Stack.1", &spec.name, tracks);
    stack["source_range"] = Value::Null;
    let document = json!({
        "OTIO_SCHEMA": "Timeline.1",
        "name": spec.name,
        "global_start_time": time(0.),
        "metadata": {},
        "tracks": stack,
    });
    fs::write(
        package.target.join("Storycraft.otio"),
        serde_json::to_vec_pretty(&document)?,
    )?;
    let exported = parent.join(format!("Storycraft-{key}"));
    fs::rename(&package.target, &exported).context("Publish the FilmCraft export folder")?;
    Ok(exported.join("Storycraft.otio"))
}

pub fn managed_audio(root: &Path, asset: &Asset) -> Result<PathBuf> {
    let root = root.canonicalize().context("Workspace is unavailable")?;
    let source = Path::new(&asset.path)
        .canonicalize()
        .with_context(|| format!("Media unavailable: {}", asset.name))?;
    let supported = source
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| matches!(ext.to_ascii_lowercase().as_str(), "mp3" | "wav" | "flac"));
    if asset.kind != Kind::Audio
        || !source.is_file()
        || !source.starts_with(root.join("assets"))
        || !supported
    {
        bail!("Choose a managed WAV, MP3 or FLAC take in the workspace assets folder.");
    }
    Ok(source)
}

pub fn verify_audio(path: &Path, asset: &Asset, expected: Option<&str>) -> Result<String> {
    let actual = inputs::sha256_file(path, &asset.name).map_err(anyhow::Error::msg)?;
    if expected.is_some_and(|expected| !expected.eq_ignore_ascii_case(&actual)) {
        bail!("{} changed since it was saved.", asset.name);
    }
    Ok(actual)
}

pub fn audio_frames(path: &Path, asset: &Asset) -> Result<u64> {
    let duration = stream_duration(&probe(path, true)?, "audio")
        .ok_or_else(|| anyhow!("{} has no readable audio duration.", asset.name))?;
    let frames = (duration * sequence::FPS + 0.000_01).floor() as u64;
    if !(1..=sequence::MAX_EDIT_FRAME).contains(&frames) {
        bail!("Audio takes need at least one frame and must be at most 24 hours long.");
    }
    Ok(frames)
}

fn probe(path: &Path, audio_only: bool) -> Result<Value> {
    let mut command = Command::new("ffprobe");
    if audio_only {
        command.args(["-format_whitelist", "wav,mp3,flac"]);
    }
    let output = command
        .args([
            "-v",
            "error",
            "-protocol_whitelist",
            "file,pipe",
            "-show_entries",
            "stream=codec_type,duration:format=duration",
            "-of",
            "json",
        ])
        .arg(path)
        .output()
        .context("FilmCraft export requires ffprobe to verify media timing")?;
    if !output.status.success() {
        bail!("A selected media file could not be read.");
    }
    Ok(serde_json::from_slice(&output.stdout)?)
}

fn stream_duration(probe: &Value, kind: &str) -> Option<f64> {
    let stream = probe["streams"]
        .as_array()?
        .iter()
        .find(|s| s["codec_type"] == kind)?;
    [stream, &probe["format"]].iter().find_map(|value| {
        value["duration"]
            .as_str()?
            .parse::<f64>()
            .ok()
            .filter(|d| d.is_finite() && *d > 0.)
    })
}

fn time(seconds: f64) -> Value {
    json!({"OTIO_SCHEMA":"RationalTime.1", "value": seconds * sequence::FPS, "rate": sequence::FPS})
}

fn range(at: f64, duration: f64) -> Value {
    json!({"OTIO_SCHEMA":"TimeRange.1", "start_time":time(at), "duration":time(duration)})
}

fn clip(name: &str, url: &str, from: f64, duration: f64, available: f64) -> Value {
    media_clip(
        name,
        from,
        duration,
        json!({
            "OTIO_SCHEMA":"ExternalReference.1", "target_url":url, "name":url,
            "available_range":range(0., available), "metadata":{}
        }),
    )
}

fn media_clip(name: &str, from: f64, duration: f64, reference: Value) -> Value {
    json!({
        "OTIO_SCHEMA":"Clip.1", "name":name, "source_range":range(from, duration),
        "media_reference":reference, "effects":[], "markers":[], "enabled":true, "metadata":{}
    })
}

fn gap(duration: f64) -> Value {
    json!({
        "OTIO_SCHEMA":"Gap.1", "name":"", "source_range":range(0., duration),
        "effects":[], "markers":[], "enabled":true, "metadata":{}
    })
}

fn black_gap(duration: f64, trailing: bool) -> Value {
    if !trailing {
        return gap(duration);
    }
    // FilmCraft uses the last clip end for sequence duration.
    media_clip(
        "Black gap",
        0.,
        duration,
        json!({
            "OTIO_SCHEMA":"GeneratorReference.1", "generator_kind":"Black", "name":"Black",
            "available_range":range(0., duration), "parameters":{}, "metadata":{}
        }),
    )
}

fn collection(schema: &str, name: &str, children: Vec<Value>) -> Value {
    json!({
        "OTIO_SCHEMA":schema, "name":name, "children":children, "source_range":null,
        "effects":[], "markers":[], "enabled":true, "metadata":{}
    })
}

fn track(name: &str, kind: &str, children: Vec<Value>, muted: bool) -> Value {
    let mut track = collection("Track.1", name, children);
    track["kind"] = json!(kind);
    if muted {
        track["metadata"]["filmcraft"]["muted"] = json!(true);
    }
    track
}

fn add_audio_tracks(tracks: &mut Vec<Value>, name: &str, mut clips: Vec<AudioClip>, muted: bool) {
    clips.sort_by(|a, b| a.at.total_cmp(&b.at));
    let mut lanes: Vec<(f64, Vec<Value>)> = Vec::new();
    for clip in clips {
        let slot = lanes
            .iter()
            .position(|(end, _)| *end <= clip.at + 1e-9)
            .unwrap_or(lanes.len());
        if slot == lanes.len() {
            lanes.push((0., Vec::new()));
        }
        let (end, items) = &mut lanes[slot];
        if clip.at - *end > 1e-9 {
            items.push(gap(clip.at - *end));
        }
        items.push(clip.item);
        *end = clip.at + clip.duration;
    }
    let numbered = lanes.len() > 1;
    for (index, (_, items)) in lanes.into_iter().enumerate() {
        let label = if numbered {
            format!("{name} {}", index + 1)
        } else {
            name.into()
        };
        tracks.push(track(&label, "Audio", items, muted));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{continuity::ShotEdit, file_tasks, model::Shot};

    fn render(path: &Path, args: &[&str]) {
        assert!(Command::new("ffmpeg")
            .args(["-nostdin", "-v", "error"])
            .args(args)
            .arg(path)
            .status()
            .unwrap()
            .success());
    }

    fn make_export(root: &Path) -> Export {
        let media = root.join("assets");
        fs::create_dir_all(&media).unwrap();
        let video_path = media.join("picture.mp4");
        render(
            &video_path,
            &[
                "-f",
                "lavfi",
                "-i",
                "color=c=red:s=64x64:r=24:d=3",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=300:sample_rate=48000:duration=3",
                "-c:v",
                "mpeg4",
                "-c:a",
                "aac",
                "-shortest",
            ],
        );
        let video = Asset {
            id: id(),
            name: "Original take".into(),
            path: video_path.to_string_lossy().into(),
            kind: Kind::Video,
            ..Default::default()
        };
        let audio = |name: &str, duration: &str| {
            let path = media.join(format!("{name}.wav"));
            let tone = format!("sine=frequency=440:sample_rate=48000:duration={duration}");
            render(&path, &["-f", "lavfi", "-i", &tone]);
            Asset {
                id: id(),
                name: name.into(),
                path: path.to_string_lossy().into(),
                kind: Kind::Audio,
                sha256: Some(inputs::sha256_file(&path, name).unwrap()),
                ..Default::default()
            }
        };
        let voice = audio("Chosen voice", "1.50");
        let effect = audio("Chosen effect", "0.6");
        let shot = |title: &str, start, end| Shot {
            id: title.into(),
            title: title.into(),
            video_asset: Some(video.id.clone()),
            edit: Some(ShotEdit {
                asset_id: video.id.clone(),
                in_frame: start,
                out_frame: end,
                fps_num: 24,
                fps_den: 1,
            }),
            ..Default::default()
        };
        let black = |title: &str| Shot {
            id: title.into(),
            duration: 0.5,
            black_gap: true,
            ..Default::default()
        };
        let shots = [
            black("lead"),
            shot("First", 12, 36),
            shot("Second", 24, 48),
            black("between"),
            shot("Third", 0, 24),
            black("trailing"),
        ];
        let place = |asset: &Asset, start, role| {
            (
                AudioPlacement {
                    id: id(),
                    scope: sequence::AudioScope::Collection("Fixture".into()),
                    asset_id: asset.id.clone(),
                    sha256: asset.sha256.clone().unwrap(),
                    source_frames: audio_frames(Path::new(&asset.path), asset).unwrap(),
                    frames: audio_frames(Path::new(&asset.path), asset).unwrap(),
                    start,
                    role,
                },
                asset.clone(),
            )
        };
        Export {
            root: root.into(),
            name: "Fixture cut".into(),
            cut: Timeline::new(&shots, &[video]),
            audio: vec![
                place(&voice, 18, AudioRole::Voice),
                place(&effect, 36, AudioRole::Effect),
                place(&effect, 74, AudioRole::Effect),
                place(&effect, 77, AudioRole::Effect),
            ],
        }
    }

    #[test]
    fn file_task_exports_portable_edit_with_voice_spanning_cuts_and_overlapping_effects() {
        let root = tempfile::tempdir().unwrap();
        let export = make_export(root.path());
        let approved = fs::read(&export.audio[0].1.path).unwrap();
        let result = file_tasks::run_selected(
            file_tasks::Request::ExportFilmCraft(export),
            Some(root.path().into()),
        )
        .unwrap();
        let Some(file_tasks::Output::FilmCraftExported(path)) = result else {
            panic!("missing export")
        };
        let moved = root.path().join("FilmCraft relink test");
        fs::rename(path.parent().unwrap(), &moved).unwrap();
        fs::remove_dir_all(root.path().join("assets")).unwrap();
        let timeline: Value =
            serde_json::from_slice(&fs::read(moved.join("Storycraft.otio")).unwrap()).unwrap();
        assert_eq!(timeline["global_start_time"]["rate"], 24.);
        let tracks = timeline["tracks"]["children"].as_array().unwrap();
        let track = |name: &str| tracks.iter().find(|track| track["name"] == name).unwrap();
        let duration = |v: &Value| v["source_range"]["duration"]["value"].as_f64().unwrap();
        let picture = track("Picture")["children"].as_array().unwrap();
        assert_eq!(picture[0]["OTIO_SCHEMA"], "Gap.1");
        assert_eq!(duration(&picture[0]), 12.);
        assert_eq!(picture[1]["source_range"]["start_time"]["value"], 12.);
        assert_eq!(picture[2]["source_range"]["start_time"]["value"], 24.);
        assert_eq!(picture[3]["OTIO_SCHEMA"], "Gap.1");
        assert_eq!(picture[5]["media_reference"]["generator_kind"], "Black");
        assert_eq!(picture.iter().map(duration).sum::<f64>(), 108.);
        let muted = track("Shot audio (muted under approved voice)");
        assert_eq!(muted["metadata"]["filmcraft"]["muted"], true);
        assert_eq!(muted["children"][1]["name"], "First");
        assert_eq!(muted["children"][2]["name"], "Second");
        let native = track("Shot audio");
        assert_eq!(native["children"][1]["name"], "Third");
        assert!(native["metadata"]["filmcraft"]["muted"].is_null());
        let voice = &track("Approved voice")["children"];
        assert_eq!(duration(&voice[0]), 18.);
        assert_eq!(duration(&voice[1]), 36.);
        let url = voice[1]["media_reference"]["target_url"].as_str().unwrap();
        assert_eq!(fs::read(moved.join(url)).unwrap(), approved);
        assert_eq!(
            track("Sound effects 1")["children"][1]["name"],
            "Chosen effect"
        );
        assert_eq!(
            track("Sound effects 2")["children"][1]["name"],
            "Chosen effect"
        );
        for item in tracks
            .iter()
            .flat_map(|t| t["children"].as_array().unwrap())
        {
            if let Some(url) = item["media_reference"]["target_url"].as_str() {
                assert!(moved.join(url).is_file());
                assert!(url.starts_with("media/"));
            }
        }
        if let Some(checker) = std::env::var_os("STORYCRAFT_OTIO_FIXTURE_CHECKER") {
            assert!(Command::new(checker)
                .arg(moved.join("Storycraft.otio"))
                .status()
                .unwrap()
                .success());
        }
    }

    #[test]
    fn unavailable_or_changed_approved_audio_fails_before_publishing() {
        let root = tempfile::tempdir().unwrap();
        let export = make_export(root.path());
        let dest = root.path().join("exports");
        fs::create_dir(&dest).unwrap();
        fs::write(&export.audio[0].1.path, b"changed take").unwrap();
        assert!(write(export, &dest)
            .unwrap_err()
            .to_string()
            .contains("changed"));
        assert_eq!(fs::read_dir(&dest).unwrap().count(), 0);
    }
}
