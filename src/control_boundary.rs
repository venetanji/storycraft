use super::*;
use crate::platform::PrivateOptions;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::Path,
};

const JOURNAL_LIMIT: u64 = 64 * 1024 * 1024;

#[derive(Clone, Serialize, Deserialize, PartialEq)]
struct TargetBinding {
    scene: String,
    continuity: Option<continuity::BoundaryReference>,
    asset: Option<String>,
    anchor_asset: Option<String>,
    video_asset: Option<String>,
    use_anchor: bool,
    model: String,
    resolution: String,
}

impl From<&Shot> for TargetBinding {
    fn from(shot: &Shot) -> Self {
        Self {
            scene: shot.scene.clone(),
            continuity: shot.continuity.clone(),
            asset: shot.asset.clone(),
            anchor_asset: shot.anchor_asset.clone(),
            video_asset: shot.video_asset.clone(),
            use_anchor: shot.use_anchor,
            model: shot.generation.model.clone(),
            resolution: shot.generation.resolution.clone(),
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct CaptureSnapshot {
    previous: Shot,
    source: Asset,
    target: TargetBinding,
}

#[derive(Clone, Serialize, Deserialize)]
struct PreparedBoundary {
    path: PathBuf,
    info: continuity::VideoInfo,
    provenance: continuity::FrameProvenance,
}

impl From<continuity::BoundaryResult> for PreparedBoundary {
    fn from(frame: continuity::BoundaryResult) -> Self {
        Self {
            path: frame.path,
            info: frame.info,
            provenance: frame.provenance,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct BoundaryRecord {
    operation_id: String,
    params: Value,
    project_id: String,
    shot_id: String,
    asset_id: String,
    status: String,
    error: Option<String>,
    result: Option<Value>,
    snapshot: CaptureSnapshot,
    prepared: Option<PreparedBoundary>,
}

impl BoundaryRecord {
    fn response(&self) -> Value {
        json!({
            "operation_id": self.operation_id,
            "params": self.params,
            "project_id": self.project_id,
            "shot_id": self.shot_id,
            "asset_id": self.asset_id,
            "status": self.status,
            "error": self.error,
            "result": self.result,
        })
    }
}

#[derive(Default, Serialize, Deserialize)]
pub(super) struct BoundaryState {
    records: BTreeMap<String, BoundaryRecord>,
    #[serde(skip)]
    running: HashSet<String>,
    #[serde(skip)]
    error: Option<String>,
}

impl BoundaryState {
    pub fn load(root: &Path) -> Self {
        let path = root.join("control-boundaries.json");
        let read = (|| {
            match fs::symlink_metadata(&path) {
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    return Ok(Self::default());
                }
                Err(error) => return Err(error.to_string()),
                Ok(metadata)
                    if !metadata.file_type().is_file() || metadata.len() > JOURNAL_LIMIT =>
                {
                    return Err("Unsafe or oversized boundary journal".into());
                }
                Ok(_) => {}
            }
            let mut state: Self = serde_json::from_reader(
                File::open(path)
                    .map_err(|e| e.to_string())?
                    .take(JOURNAL_LIMIT + 1),
            )
            .map_err(|e| e.to_string())?;
            let mut interrupted = false;
            for (operation, record) in &mut state.records {
                if operation != &record.operation_id
                    || record.params["operation_id"].as_str() != Some(operation.as_str())
                    || record.params["project_id"].as_str() != Some(&record.project_id)
                    || record.params["shot_id"].as_str() != Some(&record.shot_id)
                    || uuid::Uuid::parse_str(&record.asset_id).is_err()
                    || !["capturing", "committing", "completed", "failed"]
                        .contains(&record.status.as_str())
                    || (record.status == "committing" && record.prepared.is_none())
                {
                    return Err("Invalid boundary journal record".into());
                }
                if record.status == "capturing" {
                    record.status = "failed".into();
                    record.error = Some("Boundary capture interrupted before document commit. Inspect existing files; use a new operation_id to capture again.".into());
                    interrupted = true;
                }
            }
            if interrupted {
                state.save(root)?;
            }
            Ok::<Self, String>(state)
        })();
        read.unwrap_or_else(|error| Self {
            error: Some(format!("Boundary journal unavailable: {error}")),
            ..Default::default()
        })
    }

    fn check(&self) -> Result<(), String> {
        self.error.clone().map_or(Ok(()), Err)
    }

    fn save(&self, root: &Path) -> Result<(), String> {
        self.check()?;
        let bytes = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        if bytes.len() as u64 > JOURNAL_LIMIT {
            return Err("Boundary journal exceeds64MiB".into());
        }
        let temporary = root.join(format!(".control-boundaries-{}.tmp", id()));
        let result = (|| {
            let mut file = OpenOptions::new()
                .create_new(true)
                .write(true)
                .private_file()
                .open(&temporary)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
            fs::rename(&temporary, root.join("control-boundaries.json"))?;
            #[cfg(unix)]
            File::open(root)?.sync_all()?;
            Ok::<_, anyhow::Error>(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(temporary);
        }
        result.map_err(|e| format!("Cannot persist boundary journal: {e}"))
    }

    fn record(&self, operation: &str) -> Result<&BoundaryRecord, String> {
        self.check()?;
        self.records
            .get(operation)
            .ok_or_else(|| "Boundary operation not found".into())
    }
}

fn required(params: &Value, key: &str) -> Result<String, String> {
    params[key]
        .as_str()
        .filter(|value| !value.trim().is_empty() && value.len() <= 256)
        .map(str::to_owned)
        .ok_or_else(|| format!("{key} must be a nonempty string of at most256 bytes"))
}

fn snapshot(workspace: &Workspace, params: &Value) -> Result<CaptureSnapshot, String> {
    let project_id = required(params, "project_id")?;
    let shot_id = required(params, "shot_id")?;
    let project = workspace
        .projects
        .iter()
        .find(|p| p.id == project_id)
        .ok_or("Project not found")?;
    let index = project
        .shots
        .iter()
        .position(|s| s.id == shot_id)
        .ok_or("Shot not found")?;
    let target = &project.shots[index];
    let previous = project.shots[..index]
        .iter()
        .rev()
        .find(|s| s.scene == target.scene)
        .ok_or(
            "The first shot in a scene has no outgoing boundary; select an anchor image instead",
        )?;
    let source = project
        .assets
        .iter()
        .find(|a| Some(&a.id) == previous.video_asset.as_ref() && a.kind == Kind::Video)
        .ok_or(
            "The previous shot needs a downloaded video before its outgoing frame can be captured",
        )?;
    Ok(CaptureSnapshot {
        previous: previous.clone(),
        source: source.clone(),
        target: target.into(),
    })
}

fn apply_boundary(
    workspace: &mut Workspace,
    root: &Path,
    record: &BoundaryRecord,
    frame: &PreparedBoundary,
) -> Result<Value, String> {
    let current = snapshot(workspace, &record.params)?;
    let expected = &record.snapshot;
    if current.previous.id != expected.previous.id
        || current.previous.scene != expected.previous.scene
        || current.previous.video_asset != expected.previous.video_asset
        || current.previous.edit != expected.previous.edit
        || current.previous.duration != expected.previous.duration
        || current.source.id != expected.source.id
        || current.source.path != expected.source.path
        || current.target != expected.target
    {
        return Err("The previous take, cut, shot order or target boundary settings changed during capture. Capture again with a new operation_id.".into());
    }
    let destination = root.join("assets").join(format!("{}.png", record.asset_id));
    let provenance = &frame.provenance;
    let digest_valid =
        |digest: &str| digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_hexdigit());
    if frame.path != destination
        || !frame.path.is_file()
        || frame.info.width == 0
        || frame.info.height == 0
        || provenance.source_asset_id != expected.source.id
        || provenance.source_shot_id != expected.previous.id
        || provenance.fps_num != frame.info.fps_num
        || provenance.fps_den != frame.info.fps_den
        || continuity::outgoing_frame(&expected.previous, &expected.source.id, &frame.info)
            .map_err(|e| e.to_string())?
            != provenance.source_frame
        || !digest_valid(&provenance.sha256)
        || !digest_valid(&provenance.source_sha256)
    {
        return Err(
            "Captured boundary does not match its allocated image or source provenance".into(),
        );
    }
    let project = workspace
        .projects
        .iter_mut()
        .find(|p| p.id == record.project_id)
        .ok_or("Project not found")?;
    if project.assets.iter().any(|a| a.id == record.asset_id) {
        return Err(
            "Allocated boundary asset ID already exists; inspect the operation journal".into(),
        );
    }
    project
        .assets
        .iter_mut()
        .find(|a| a.id == expected.source.id)
        .ok_or("Source video not found")?
        .video_info = Some(frame.info.clone());
    project.assets.push(Asset {
        id: record.asset_id.clone(),
        name: format!(
            "{} / outgoing frame {}",
            expected.previous.title, provenance.source_frame
        ),
        path: frame.path.to_string_lossy().into(),
        kind: Kind::Image,
        session: expected.source.session.clone(),
        backend: expected.source.backend,
        origin: "storycraft:boundary-frame".into(),
        frame_provenance: Some(provenance.clone()),
        ..Default::default()
    });
    let target = project
        .shots
        .iter_mut()
        .find(|s| s.id == record.shot_id)
        .ok_or("Target shot not found")?;
    target.continuity = Some(continuity::BoundaryReference {
        previous_shot_id: expected.previous.id.clone(),
        source_asset_id: expected.source.id.clone(),
        image_asset_id: record.asset_id.clone(),
        source_frame: provenance.source_frame,
        source_info: frame.info.clone(),
    });
    if !["flux-3-omni", "flux-3-video", "flux-3-max"].contains(&target.generation.model.as_str()) {
        target.generation.model = "flux-3-omni".into();
    }
    target.use_anchor = false;
    Ok(
        json!({"asset_id":record.asset_id,"project_id":record.project_id,"shot_id":record.shot_id,
        "previous_shot_id":expected.previous.id,"source_asset_id":expected.source.id,
        "source_frame":provenance.source_frame,"path":frame.path,"source_info":frame.info,"frame_provenance":provenance}),
    )
}

impl App {
    pub(super) fn control_capture_boundary(&mut self, params: Value) -> Result<Value, String> {
        self.control_boundaries.check()?;
        let operation = required(&params, "operation_id")?;
        if !params.as_object().is_some_and(|p| {
            p.keys()
                .all(|k| ["operation_id", "project_id", "shot_id"].contains(&k.as_str()))
        }) {
            return Err(
                "Boundary capture accepts only operation_id, project_id and shot_id".into(),
            );
        }
        if let Some(record) = self.control_boundaries.records.get(&operation) {
            if record.params != params {
                return Err(
                    "operation_id was already used with different boundary capture inputs".into(),
                );
            }
            match record.status.as_str() {
                "committing" => {
                    self.commit_control_boundary(&operation)?;
                    return Ok(self.control_boundaries.record(&operation)?.response());
                }
                "completed" | "failed" => return Ok(record.response()),
                _ if self.control_boundaries.running.contains(&operation) => {
                    return Ok(record.response())
                }
                _ => {}
            }
        } else {
            let capture = snapshot(&self.w, &params)?;
            let target = required(&params, "shot_id")?;
            if self.busy.contains(&format!("boundary:{target}")) {
                return Err("This shot already has an outgoing-frame capture in progress".into());
            }
            self.control_boundaries.records.insert(
                operation.clone(),
                BoundaryRecord {
                    operation_id: operation.clone(),
                    project_id: required(&params, "project_id")?,
                    shot_id: target,
                    params,
                    asset_id: id(),
                    status: "capturing".into(),
                    error: None,
                    result: None,
                    snapshot: capture,
                    prepared: None,
                },
            );
        }
        // No extraction starts until the replay identity and allocated destination are durable.
        self.control_boundaries.save(&self.root)?;
        let record = self.control_boundaries.record(&operation)?.clone();
        self.control_boundaries.running.insert(operation.clone());
        self.busy.insert(format!("boundary:{}", record.shot_id));
        let response = record.response();
        let destination = self
            .root
            .join("assets")
            .join(format!("{}.png", record.asset_id));
        let tx = self.tx.clone();
        self.runtime.spawn(async move {
            let result = tokio::task::spawn_blocking(move || {
                continuity::capture_boundary(
                    &record.snapshot.previous,
                    &record.snapshot.source,
                    &destination,
                )
                .map_err(|e| e.to_string())
            })
            .await
            .unwrap_or_else(|e| Err(e.to_string()));
            let _ = tx.send(Event::ControlBoundary(operation, result));
        });
        Ok(response)
    }

    pub(super) fn control_boundary_status(&mut self, params: Value) -> Result<Value, String> {
        let operation = required(&params, "operation_id")?;
        Ok(self.control_boundaries.record(&operation)?.response())
    }

    pub(super) fn control_boundary_finished(
        &mut self,
        operation: String,
        result: Result<continuity::BoundaryResult, String>,
    ) {
        self.control_boundaries.running.remove(&operation);
        let Some(record) = self.control_boundaries.records.get_mut(&operation) else {
            return;
        };
        self.busy.remove(&format!("boundary:{}", record.shot_id));
        if record.status != "capturing" {
            return;
        }
        match result {
            Err(error) => {
                record.status = "failed".into();
                record.error = Some(error.clone());
                self.notice = format!("Boundary capture failed: {error}");
                if let Err(error) = self.control_boundaries.save(&self.root) {
                    self.notice = error;
                }
            }
            Ok(frame) => {
                record.status = "committing".into();
                record.prepared = Some(frame.into());
                match self.commit_control_boundary(&operation) {
                    Ok(()) => self.notice = "Outgoing frame captured and bound. Review the continuation action before submitting generation.".into(),
                    Err(error) => self.notice = format!("Boundary capture: {error}"),
                }
            }
        }
    }

    fn commit_control_boundary(&mut self, operation: &str) -> Result<(), String> {
        // A restart can retry this exact prepared frame through the document journal.
        if let Err(error) = self.control_boundaries.save(&self.root) {
            if let Some(record) = self.control_boundaries.records.get_mut(operation) {
                record.error = Some(error.clone());
            }
            return Err(error);
        }
        let record = self.control_boundaries.record(operation)?.clone();
        let frame = record
            .prepared
            .clone()
            .ok_or("Captured boundary is not ready to commit")?;
        let params = json!({"operation_id":format!("boundary-commit:{}", record.asset_id),
            "capture_operation_id":operation,"project_id":record.project_id,"shot_id":record.shot_id,
            "asset_id":record.asset_id,"snapshot":record.snapshot,"frame":frame});
        let root = self.root.clone();
        let mut mutation_error = None;
        let result =
            self.control_apply_mutation("shots.capture_boundary.commit", &params, |workspace| {
                let result = apply_boundary(workspace, &root, &record, &frame);
                if let Err(error) = &result {
                    mutation_error = Some(error.clone());
                }
                result
            });
        let saved = self
            .control_boundaries
            .records
            .get_mut(operation)
            .ok_or("Boundary operation not found")?;
        match &result {
            Ok(value) => {
                saved.status = "completed".into();
                saved.error = None;
                saved.result = Some(value.clone());
            }
            Err(error) => {
                // A closure rejection precedes journal/store writes. Other failures can be ambiguous.
                if mutation_error.is_some() {
                    saved.status = "failed".into();
                }
                saved.error = Some(error.clone());
            }
        }
        self.control_boundaries.save(&self.root)?;
        result.map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, process::Command, thread, time::Duration};

    fn fixture(root: &Path) -> Workspace {
        fs::create_dir(root.join("assets")).unwrap();
        let source = root.join("assets/source.mp4");
        assert!(Command::new("ffmpeg")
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
                "yuv420p",
            ])
            .arg(&source)
            .status()
            .unwrap()
            .success());
        let mut project = Project::new("Boundary QA");
        project.id = "project".into();
        project.scenes.push(Scene {
            id: "scene".into(),
            ..Default::default()
        });
        project.assets = vec![
            Asset {
                id: "source".into(),
                path: source.to_string_lossy().into(),
                kind: Kind::Video,
                ..Default::default()
            },
            Asset {
                id: "anchor".into(),
                kind: Kind::Image,
                ..Default::default()
            },
            Asset {
                id: "target-take".into(),
                path: source.to_string_lossy().into(),
                kind: Kind::Video,
                ..Default::default()
            },
        ];
        project.shots = vec![
            Shot {
                id: "previous".into(),
                title: "Previous".into(),
                scene: "scene".into(),
                duration: 1.,
                video_asset: Some("source".into()),
                edit: Some(continuity::ShotEdit {
                    asset_id: "source".into(),
                    in_frame: 6,
                    out_frame: 12,
                    fps_num: 24,
                    fps_den: 1,
                }),
                ..Default::default()
            },
            Shot {
                id: "target".into(),
                title: "Target".into(),
                scene: "scene".into(),
                duration: 1.,
                anchor_asset: Some("anchor".into()),
                video_asset: Some("target-take".into()),
                use_anchor: true,
                ..Default::default()
            },
        ];
        Workspace {
            projects: vec![project],
            active: 0,
            ..Default::default()
        }
    }

    fn app(root: &Path, workspace: Workspace) -> App {
        let store = store::Store::open(&root.join("workspace.sqlite")).unwrap();
        store.save(&workspace).unwrap();
        App::with_context(
            &egui::Context::default(),
            root.to_path_buf(),
            store,
            workspace,
        )
    }

    fn params(operation: &str) -> Value {
        json!({"operation_id": operation, "project_id": "project", "shot_id": "target"})
    }

    fn wait(app: &mut App, operation: &str) -> Value {
        for _ in 0..500 {
            app.events();
            let status = app
                .control_boundary_status(json!({"operation_id": operation}))
                .unwrap();
            if status["status"] == "completed"
                || status["status"] == "failed"
                || (status["status"] == "committing" && !status["error"].is_null())
            {
                return status;
            }
            thread::sleep(Duration::from_millis(10));
        }
        panic!("Boundary capture did not reach an inspectable result");
    }

    #[test]
    fn capture_pins_the_exclusive_out_frame_and_replay_allocates_no_second_image() {
        let temp = tempfile::tempdir().unwrap();
        let mut app = app(temp.path(), fixture(temp.path()));
        let initial = app.control_capture_boundary(params("once")).unwrap();
        assert_eq!(initial["status"], "capturing");
        let replay = app.control_capture_boundary(params("once")).unwrap();
        assert_eq!(replay["asset_id"], initial["asset_id"]);
        assert!(app
            .control_capture_boundary(
                json!({"operation_id":"once","project_id":"project","shot_id":"previous"})
            )
            .is_err());
        let status = wait(&mut app, "once");
        assert_eq!(status["status"], "completed", "{status}");
        let p = &app.w.projects[0];
        assert_eq!(p.assets.len(), 4);
        assert!(p.jobs.is_empty());
        let boundary = p.shots[1].continuity.as_ref().unwrap();
        assert_eq!(boundary.source_frame, 11);
        assert_eq!(boundary.previous_shot_id, "previous");
        assert_eq!(boundary.source_asset_id, "source");
        assert_eq!(
            Some(boundary.image_asset_id.as_str()),
            status["asset_id"].as_str()
        );
        assert_eq!(p.shots[1].anchor_asset.as_deref(), Some("anchor"));
        assert_eq!(p.shots[1].video_asset.as_deref(), Some("target-take"));
        assert!(!p.shots[1].use_anchor);
        assert_eq!(p.shots[1].generation.model, "flux-3-omni");
        assert_eq!(p.shots[1].generation.resolution, "hd");
        let image = p.assets.last().unwrap();
        assert_eq!(image.origin, "storycraft:boundary-frame");
        assert_eq!(image.frame_provenance.as_ref().unwrap().source_frame, 11);
        assert_eq!(image.frame_provenance.as_ref().unwrap().sha256.len(), 64);
        let rgb = image::open(&image.path).unwrap().to_rgb8();
        let pixel = rgb.get_pixel(80, 48);
        assert!(
            pixel[0] > 180 && pixel[2] < 50,
            "out_frame 12 must capture red frame 11"
        );
        assert_eq!(p.assets[0].video_info.as_ref().unwrap().frames, 24);
        let durable = app.store.load().unwrap();
        assert_eq!(durable.projects[0].assets.len(), 4);
        assert_eq!(
            durable.projects[0].shots[1]
                .continuity
                .as_ref()
                .unwrap()
                .source_frame,
            11
        );
        app.control_boundaries = BoundaryState::load(temp.path());
        let replay = app.control_capture_boundary(params("once")).unwrap();
        assert_eq!(replay["status"], "completed");
        assert_eq!(replay["asset_id"], status["asset_id"]);
        assert_eq!(app.w.projects[0].assets.len(), 4);
    }

    #[test]
    fn changed_cut_during_capture_fails_without_partial_document_changes() {
        let temp = tempfile::tempdir().unwrap();
        let mut app = app(temp.path(), fixture(temp.path()));
        app.control_capture_boundary(params("stale")).unwrap();
        app.w.projects[0].shots[0].edit.as_mut().unwrap().out_frame = 13;
        let before = serde_json::to_value(&app.w).unwrap();
        let status = wait(&mut app, "stale");
        assert_eq!(status["status"], "failed", "{status}");
        assert!(status["error"].as_str().unwrap().contains("changed"));
        assert_eq!(serde_json::to_value(&app.w).unwrap(), before);
        assert_eq!(app.w.projects[0].assets.len(), 3);
        assert!(app.w.projects[0].shots[1].continuity.is_none());
    }

    #[test]
    fn changed_take_adjacency_source_path_and_target_binding_each_reject_stale_completion() {
        let temp = tempfile::tempdir().unwrap();
        let workspace = fixture(temp.path());
        let mut app = app(temp.path(), workspace.clone());
        for change in [
            "take",
            "adjacency",
            "source-path",
            "target-binding",
            "target-fallback",
        ] {
            app.w = workspace.clone();
            app.control_capture_boundary(params(change)).unwrap();
            match change {
                "take" => app.w.projects[0].shots[0].video_asset = Some("target-take".into()),
                "adjacency" => app.w.projects[0].shots.insert(
                    1,
                    Shot {
                        id: "inserted".into(),
                        scene: "scene".into(),
                        duration: 1.,
                        video_asset: Some("source".into()),
                        ..Default::default()
                    },
                ),
                "source-path" => app.w.projects[0].assets[0].path.push_str(".changed"),
                "target-binding" => app.w.projects[0].shots[1].use_anchor = false,
                "target-fallback" => app.w.projects[0].shots[1].asset = Some("anchor".into()),
                _ => unreachable!(),
            }
            let before = serde_json::to_value(&app.w).unwrap();
            let status = wait(&mut app, change);
            assert_eq!(status["status"], "failed", "{change}: {status}");
            assert_eq!(serde_json::to_value(&app.w).unwrap(), before, "{change}");
        }
    }

    #[test]
    fn prepared_journal_write_failure_reports_error_without_committing_the_document() {
        let temp = tempfile::tempdir().unwrap();
        let mut app = app(temp.path(), fixture(temp.path()));
        let before = serde_json::to_value(&app.w).unwrap();
        app.control_capture_boundary(params("journal-failure"))
            .unwrap();
        fs::remove_file(temp.path().join("control-boundaries.json")).unwrap();
        fs::create_dir(temp.path().join("control-boundaries.json")).unwrap();
        for _ in 0..500 {
            app.events();
            if !app.control_boundaries.running.contains("journal-failure") {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        let status = app
            .control_boundary_status(json!({"operation_id":"journal-failure"}))
            .unwrap();
        assert_eq!(status["status"], "committing");
        assert!(
            status["error"].is_string(),
            "The retryable persistence error must be visible: {status}"
        );
        assert_eq!(serde_json::to_value(&app.w).unwrap(), before);
        assert!(!temp.path().join("control-operations.json").exists());
        fs::remove_dir(temp.path().join("control-boundaries.json")).unwrap();
        assert_eq!(
            app.control_capture_boundary(params("journal-failure"))
                .unwrap()["status"],
            "completed"
        );
    }

    #[test]
    fn interrupted_capture_is_durably_failed_and_same_operation_does_not_restart_it() {
        let temp = tempfile::tempdir().unwrap();
        let mut app = app(temp.path(), fixture(temp.path()));
        let started = app.control_capture_boundary(params("interrupted")).unwrap();
        app.control_boundaries = BoundaryState::load(temp.path());
        let status = app.control_capture_boundary(params("interrupted")).unwrap();
        assert_eq!(status["status"], "failed");
        assert_eq!(status["asset_id"], started["asset_id"]);
        assert!(status["error"].as_str().unwrap().contains("interrupted"));
        app.control_boundaries = BoundaryState::load(temp.path());
        assert_eq!(
            app.control_boundary_status(json!({"operation_id":"interrupted"}))
                .unwrap()["status"],
            "failed"
        );
        assert_eq!(app.w.projects[0].assets.len(), 3);
    }

    #[test]
    fn corrupt_boundary_journal_blocks_new_capture_without_overwriting_it() {
        let temp = tempfile::tempdir().unwrap();
        let workspace = fixture(temp.path());
        fs::write(temp.path().join("control-boundaries.json"), b"not json").unwrap();
        let mut app = app(temp.path(), workspace);
        let error = app.control_capture_boundary(params("blocked")).unwrap_err();
        assert!(error.to_lowercase().contains("journal"));
        assert_eq!(
            fs::read(temp.path().join("control-boundaries.json")).unwrap(),
            b"not json"
        );
        assert_eq!(app.w.projects[0].assets.len(), 3);
    }

    #[test]
    fn native_commit_failure_preserves_document_and_replay_reuses_extracted_image() {
        let temp = tempfile::tempdir().unwrap();
        let mut app = app(temp.path(), fixture(temp.path()));
        let before = serde_json::to_value(&app.w).unwrap();
        let started = app
            .control_capture_boundary(params("retry-commit"))
            .unwrap();
        fs::create_dir(temp.path().join("control-operations.json")).unwrap();
        let blocked = wait(&mut app, "retry-commit");
        assert_eq!(blocked["status"], "committing", "{blocked}");
        assert!(!blocked["error"].is_null());
        assert_eq!(serde_json::to_value(&app.w).unwrap(), before);
        let image_path = temp
            .path()
            .join("assets")
            .join(format!("{}.png", started["asset_id"].as_str().unwrap()));
        let image_bytes = fs::read(&image_path).unwrap();
        fs::remove_dir(temp.path().join("control-operations.json")).unwrap();
        let workspace = app.store.load().unwrap();
        drop(app);
        let mut app = self::app(temp.path(), workspace);
        let status = app
            .control_capture_boundary(params("retry-commit"))
            .unwrap();
        assert_eq!(status["status"], "completed", "{status}");
        assert_eq!(status["asset_id"], started["asset_id"]);
        assert_eq!(fs::read(image_path).unwrap(), image_bytes);
        assert_eq!(app.w.projects[0].assets.len(), 4);
    }
}
