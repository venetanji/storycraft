use crate::model::{Asset, Shot};
use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct VideoInfo {
    pub frames: u64,
    pub fps_num: u32,
    pub fps_den: u32,
    pub width: u32,
    pub height: u32,
}
impl VideoInfo {
    pub fn fps(&self) -> f64 {
        self.fps_num as f64 / self.fps_den.max(1) as f64
    }
    pub fn duration(&self) -> f64 {
        self.frames as f64 / self.fps()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ShotEdit {
    pub asset_id: String,
    pub in_frame: u64,
    pub out_frame: u64,
    pub fps_num: u32,
    pub fps_den: u32,
}
impl ShotEdit {
    pub fn start(&self) -> f64 {
        self.in_frame as f64 * self.fps_den as f64 / self.fps_num.max(1) as f64
    }
    pub fn duration(&self) -> f64 {
        (self.out_frame.saturating_sub(self.in_frame)) as f64 * self.fps_den as f64
            / self.fps_num.max(1) as f64
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct FrameProvenance {
    pub source_asset_id: String,
    pub source_shot_id: String,
    pub source_frame: u64,
    pub fps_num: u32,
    pub fps_den: u32,
    pub source_sha256: String,
    pub sha256: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct BoundaryReference {
    pub previous_shot_id: String,
    pub source_asset_id: String,
    pub image_asset_id: String,
    pub source_frame: u64,
    pub source_info: VideoInfo,
}

pub struct BoundaryResult {
    pub path: PathBuf,
    pub info: VideoInfo,
    pub provenance: FrameProvenance,
}

pub fn validate_project(project: &crate::model::Project) -> Result<()> {
    use crate::model::Kind;
    for shot in &project.shots {
        for (asset_id, edit) in &shot.take_edits {
            let asset = project
                .assets
                .iter()
                .find(|a| &a.id == asset_id && a.kind == Kind::Video)
                .ok_or_else(|| anyhow!("{} has a saved trim with a missing video", shot.title))?;
            if &edit.asset_id != asset_id
                || edit.in_frame >= edit.out_frame
                || edit.fps_num == 0
                || edit.fps_den == 0
                || asset.video_info.as_ref().is_some_and(|i| {
                    i.fps_num != edit.fps_num
                        || i.fps_den != edit.fps_den
                        || i.frames < edit.out_frame
                })
            {
                bail!("{} has an invalid alternate-take trim", shot.title);
            }
        }
        if let Some(edit) = &shot.edit {
            let asset = project
                .assets
                .iter()
                .find(|a| a.id == edit.asset_id && a.kind == Kind::Video)
                .ok_or_else(|| anyhow!("{} has a cut referencing a missing video", shot.title))?;
            if edit.in_frame >= edit.out_frame || edit.fps_num == 0 || edit.fps_den == 0 {
                bail!("{} has an invalid source frame range", shot.title);
            }
            if let Some(info) = &asset.video_info {
                source_range(shot, &asset.id, info)?;
            }
        }
        if let Some(boundary) = &shot.continuity {
            let previous = project
                .shots
                .iter()
                .find(|s| s.id == boundary.previous_shot_id)
                .ok_or_else(|| anyhow!("{} has a missing continuity source shot", shot.title))?;
            if previous.id == shot.id || previous.scene != shot.scene {
                bail!("{} has an invalid continuity source shot", shot.title);
            }
            let info = &boundary.source_info;
            if info.frames == 0
                || info.fps_num == 0
                || info.fps_den == 0
                || info.width == 0
                || info.height == 0
                || boundary.source_frame >= info.frames
            {
                bail!("{} has invalid continuity source timing", shot.title);
            }
            if !project
                .assets
                .iter()
                .any(|a| a.id == boundary.source_asset_id && a.kind == Kind::Video)
            {
                bail!("{} has a missing continuity source video", shot.title);
            }
            let image = project
                .assets
                .iter()
                .find(|a| a.id == boundary.image_asset_id && a.kind == Kind::Image)
                .ok_or_else(|| anyhow!("{} has a missing start frame", shot.title))?;
            let p = image
                .frame_provenance
                .as_ref()
                .ok_or_else(|| anyhow!("{} start frame has no source provenance", shot.title))?;
            if p.source_asset_id != boundary.source_asset_id
                || p.source_shot_id != previous.id
                || p.source_frame != boundary.source_frame
                || p.fps_num != info.fps_num
                || p.fps_den != info.fps_den
            {
                bail!(
                    "{} start frame provenance does not match its continuity source",
                    shot.title
                );
            }
        }
    }
    Ok(())
}

pub fn source_range(shot: &Shot, asset_id: &str, info: &VideoInfo) -> Result<(u64, u64)> {
    if info.frames == 0 || info.fps_num == 0 || info.fps_den == 0 {
        bail!("The video has no readable frame timing");
    }
    if let Some(edit) = shot.edit.as_ref().filter(|e| e.asset_id == asset_id) {
        if edit.fps_num != info.fps_num
            || edit.fps_den != info.fps_den
            || edit.in_frame >= edit.out_frame
            || edit.out_frame > info.frames
        {
            bail!("The saved cut does not fit this video. Reset the source range.");
        }
        return Ok((edit.in_frame, edit.out_frame));
    }
    let planned = if shot.duration.is_finite() && shot.duration > 0. {
        shot.duration as f64
    } else {
        info.duration()
    };
    Ok((
        0,
        ((planned * info.fps()).round() as u64).clamp(1, info.frames),
    ))
}

pub fn outgoing_frame(shot: &Shot, asset_id: &str, info: &VideoInfo) -> Result<u64> {
    Ok(source_range(shot, asset_id, info)?.1 - 1)
}

pub fn probe(path: &Path) -> Result<VideoInfo> {
    let output = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-count_frames",
            "-show_entries",
            "stream=width,height,avg_frame_rate,nb_read_frames,nb_frames",
            "-of",
            "json",
        ])
        .arg(path)
        .output()
        .context("FFprobe is required to read clip timing")?;
    if !output.status.success() {
        bail!("Could not read this video's frame timing");
    }
    let value: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    let stream = value["streams"]
        .as_array()
        .and_then(|s| s.first())
        .ok_or_else(|| anyhow!("No video stream found"))?;
    let rate = stream["avg_frame_rate"].as_str().unwrap_or("0/0");
    let (num, den) = rate
        .split_once('/')
        .ok_or_else(|| anyhow!("Invalid video frame rate"))?;
    let info = VideoInfo {
        frames: stream["nb_read_frames"]
            .as_str()
            .or_else(|| stream["nb_frames"].as_str())
            .unwrap_or("0")
            .parse()?,
        fps_num: num.parse()?,
        fps_den: den.parse()?,
        width: stream["width"].as_u64().unwrap_or(0) as u32,
        height: stream["height"].as_u64().unwrap_or(0) as u32,
    };
    if info.frames == 0
        || info.fps_num == 0
        || info.fps_den == 0
        || info.width == 0
        || info.height == 0
    {
        bail!("Video timing or dimensions are unavailable");
    }
    Ok(info)
}

fn sha256(path: &Path) -> Result<String> {
    let result = Command::new("sha256sum").arg("--").arg(path).output()?;
    let text = String::from_utf8(result.stdout)?;
    let digest = text.split_whitespace().next().unwrap_or("");
    if !result.status.success()
        || digest.len() != 64
        || !digest.bytes().all(|b| b.is_ascii_hexdigit())
    {
        bail!("Could not fingerprint the reference media");
    }
    Ok(digest.to_string())
}

pub fn capture_boundary(shot: &Shot, asset: &Asset, destination: &Path) -> Result<BoundaryResult> {
    let info = probe(Path::new(&asset.path))?;
    let source_frame = outgoing_frame(shot, &asset.id, &info)?;
    if let Some(parent) = destination.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let temporary = destination.with_extension("part.png");
    let result = Command::new("ffmpeg")
        .args(["-nostdin", "-v", "error", "-i"])
        .arg(&asset.path)
        .args([
            "-vf",
            &format!("select=eq(n\\,{source_frame})"),
            "-frames:v",
            "1",
            "-y",
        ])
        .arg(&temporary)
        .output()?;
    if !result.status.success() {
        let _ = std::fs::remove_file(&temporary);
        bail!("Could not extract the outgoing frame");
    }
    let provenance = FrameProvenance {
        source_asset_id: asset.id.clone(),
        source_shot_id: shot.id.clone(),
        source_frame,
        fps_num: info.fps_num,
        fps_den: info.fps_den,
        source_sha256: sha256(Path::new(&asset.path))?,
        sha256: sha256(&temporary)?,
    };
    std::fs::rename(&temporary, destination)?;
    std::fs::write(
        destination.with_extension("boundary.json"),
        serde_json::to_vec_pretty(&provenance)?,
    )?;
    Ok(BoundaryResult {
        path: destination.to_path_buf(),
        info,
        provenance,
    })
}

impl crate::App {
    pub(super) fn continuity_controls(&mut self, ui: &mut eframe::egui::Ui, index: usize) {
        use eframe::egui::{self, RichText, Vec2};
        let shot = self.p().shots[index].clone();
        ui.collapsing("Continuity & cut",|ui| {
            if let Some(previous)=self.p().shots[..index].iter().rev().find(|s|s.scene==shot.scene).cloned() {
                ui.label(RichText::new(format!("Previous: {}",previous.title)).small());
                let available=previous.video_asset.as_ref().is_some_and(|key|self.p().assets.iter().any(|a|&a.id==key&&a.kind==crate::model::Kind::Video));
                let busy=self.busy.contains(&format!("boundary:{}",shot.id));
                if ui.add_enabled(available&&!busy,egui::Button::new(if busy {"Capturing outgoing frame..."}else{"Match outgoing frame"})).clicked() {self.capture_previous_frame(index);}
                ui.weak("Pins the previous shot's last retained frame using FLUX 3 keyframes.");
                if !available {ui.weak("Generate or select the previous shot's video first.");}
            }
            if let Some(boundary)=&shot.continuity {
                if let Some(frame)=self.p().assets.iter().find(|a|a.id==boundary.image_asset_id) {
                    let width=ui.available_width().min(220.);
                    let size=Vec2::new(width,width*boundary.source_info.height as f32/boundary.source_info.width.max(1) as f32);
                    ui.add(egui::Image::from_uri(format!("file://{}",frame.path)).fit_to_exact_size(size));
                    ui.label(format!("Pinned source frame {}",boundary.source_frame));
                }
                if ui.small_button("Clear start frame").clicked() {self.pm().shots[index].continuity=None;}
            }
            ui.separator();
            let video=self.p().assets.iter().find(|a|Some(&a.id)==shot.video_asset.as_ref()).cloned();
            if let Some(asset)=video {
                if let Some(info)=&asset.video_info {
                    ui.label(format!("Source: {} frames / {:.3} fps",info.frames,info.fps()));
                    let (mut start,mut end)=source_range(&shot,&asset.id,info).unwrap_or((0,info.frames));
                    let mut changed=false;
                    ui.horizontal(|ui| {ui.label("In frame");changed|=ui.add(egui::DragValue::new(&mut start).range(0..=info.frames.saturating_sub(1))).changed();});
                    ui.horizontal(|ui| {ui.label("Out frame");changed|=ui.add(egui::DragValue::new(&mut end).range(1..=info.frames)).changed();});
                    ui.weak("Out is the first excluded frame. This range controls scene playback.");
                    let cursor=self.preview.position_for(&asset.path).map(|position|(position*info.fps()).floor().max(0.) as u64).map(|f|f.min(info.frames-1));
                    if let Some(frame)=cursor {
                        ui.label(format!("Playhead: frame {frame}"));
                        ui.horizontal_wrapped(|ui| {
                            if ui.small_button("Set In here").clicked() {start=frame.min(end.saturating_sub(1));changed=true;}
                            if ui.small_button("Set Out after here").clicked() {end=(frame+1).max(start+1).min(info.frames);changed=true;}
                        });
                    }
                    if changed {
                        end=end.max(start+1).min(info.frames);
                        self.pm().shots[index].edit=Some(ShotEdit {asset_id:asset.id.clone(),in_frame:start,out_frame:end,fps_num:info.fps_num,fps_den:info.fps_den});
                    }
                    if shot.edit.is_some()&&ui.small_button("Reset cut range").clicked() {self.pm().shots[index].edit=None;}
                    if shot.edit.as_ref().is_some_and(|e|e.asset_id!=asset.id) {ui.weak("The saved cut belongs to another take. Set a range for this video to replace it.");}
                } else {
                    let busy=self.busy.contains(&format!("probe:{}",asset.id));
                    if ui.add_enabled(!busy,egui::Button::new(if busy {"Reading source timing..."}else{"Read source timing"})).clicked() {self.probe_asset(&asset.id);}
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Shot;

    #[test]
    fn outgoing_frame_is_the_last_retained_frame_not_the_exclusive_cut_point() {
        let info = VideoInfo {
            frames: 433,
            fps_num: 24,
            fps_den: 1,
            width: 1280,
            height: 704,
        };
        let mut shot = Shot {
            duration: 18.,
            ..Default::default()
        };
        assert_eq!(source_range(&shot, "take-a", &info).unwrap(), (0, 432));
        assert_eq!(outgoing_frame(&shot, "take-a", &info).unwrap(), 431);
        shot.edit = Some(ShotEdit {
            asset_id: "take-a".into(),
            in_frame: 24,
            out_frame: 400,
            fps_num: 24,
            fps_den: 1,
        });
        assert_eq!(source_range(&shot, "take-a", &info).unwrap(), (24, 400));
        assert_eq!(outgoing_frame(&shot, "take-a", &info).unwrap(), 399);
        assert_eq!(source_range(&shot, "take-b", &info).unwrap(), (0, 432));
        shot.edit.as_mut().unwrap().out_frame = 900;
        assert!(source_range(&shot, "take-a", &info).is_err());
    }

    #[test]
    fn boundary_capture_uses_the_selected_cut_and_preserves_source_provenance() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("two-colors.mp4");
        assert!(std::process::Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=red:size=160x96:rate=24:duration=0.5",
                "-f",
                "lavfi",
                "-i",
                "color=blue:size=160x96:rate=24:duration=0.5",
                "-filter_complex",
                "[0:v][1:v]concat=n=2:v=1:a=0[out]",
                "-map",
                "[out]",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p"
            ])
            .arg(&path)
            .status()
            .unwrap()
            .success());
        let shot = Shot {
            id: "outgoing".into(),
            duration: 0.5,
            ..Default::default()
        };
        let asset = crate::model::Asset {
            id: "take".into(),
            path: path.to_string_lossy().into(),
            kind: crate::model::Kind::Video,
            ..Default::default()
        };
        let result = capture_boundary(&shot, &asset, &temp.path().join("boundary.png")).unwrap();
        assert_eq!(result.info.frames, 24);
        assert_eq!(result.provenance.source_frame, 11);
        assert_eq!(result.provenance.source_asset_id, "take");
        assert_eq!(result.provenance.source_shot_id, "outgoing");
        assert_eq!(result.provenance.sha256.len(), 64);
        let image = image::open(&result.path).unwrap().to_rgb8();
        let pixel = image.get_pixel(80, 48);
        assert!(
            pixel[0] > 180 && pixel[2] < 50,
            "a half-second cut must use the last RED frame, not the next BLUE one"
        );
        assert!(temp.path().join("boundary.boundary.json").is_file());
    }
}
