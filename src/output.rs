use crate::model::*;
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

impl Project {
    pub fn remember_shot_outputs(&mut self, shot_id: &str) {
        let Some(shot) = self.shots.iter_mut().find(|shot| shot.id == shot_id) else {
            return;
        };
        let selected = [
            shot.asset.clone(),
            shot.anchor_asset.clone(),
            shot.video_asset.clone(),
        ];
        let mut seen: HashSet<_> = shot.output_assets.iter().cloned().collect();
        for id in selected.into_iter().flatten() {
            if self
                .assets
                .iter()
                .any(|asset| asset.id == id && matches!(asset.kind, Kind::Image | Kind::Video))
                && seen.insert(id.clone())
            {
                shot.output_assets.push(id);
            }
        }
    }

    pub fn shot_outputs(&self, shot_id: &str) -> Vec<&Asset> {
        let Some(shot) = self.shots.iter().find(|shot| shot.id == shot_id) else {
            return Vec::new();
        };
        let mut job_owners: HashMap<&str, HashSet<&str>> = HashMap::new();
        let mut explicit = HashSet::new();
        for asset in &self.assets {
            let selected = match asset.kind {
                Kind::Image => shot.anchor_asset.as_deref() == Some(asset.id.as_str()),
                Kind::Video => shot.video_asset.as_deref() == Some(asset.id.as_str()),
                _ => continue,
            } || shot.asset.as_deref() == Some(asset.id.as_str())
                || shot.output_assets.contains(&asset.id);
            if selected {
                explicit.insert(asset.id.as_str());
            }
        }
        for job in self
            .jobs
            .iter()
            .filter(|job| job.downloaded && job.status == "completed")
        {
            let Some(shot) = job
                .shot
                .as_deref()
                .filter(|id| self.shots.iter().any(|shot| shot.id == *id))
            else {
                continue;
            };
            let stem = match job.backend {
                Backend::Easel => &job.id,
                Backend::BflStudio => &job.submission_id,
            };
            let extensions: &[&str] = match (job.backend, &job.kind) {
                (Backend::Easel, Kind::Image) => &["png"],
                (Backend::BflStudio, Kind::Image) => &["png", "jpg", "webp"],
                (_, Kind::Video) => &["mp4"],
                _ => continue,
            };
            if stem.is_empty() {
                continue;
            }
            // Match the actual downloader contract, never names or remote IDs.
            let mut candidates = self.assets.iter().filter(|asset| {
                let path = Path::new(&asset.path);
                asset.kind == job.kind
                    && asset.backend == job.backend
                    && asset.origin == job.base
                    && path.file_stem().and_then(|value| value.to_str()) == Some(stem.as_str())
                    && path
                        .extension()
                        .and_then(|value| value.to_str())
                        .is_some_and(|extension| extensions.contains(&extension))
            });
            if let Some(asset) = candidates.next().filter(|_| candidates.next().is_none()) {
                job_owners.entry(&asset.id).or_default().insert(shot);
            }
        }
        // Sharing an explicit selection does not change a take's generating-job provenance.
        self.assets
            .iter()
            .filter(|asset| {
                explicit.contains(asset.id.as_str())
                    || (!shot.hidden_image_outputs.contains(&asset.id)
                        && job_owners
                            .get(asset.id.as_str())
                            .is_some_and(|shots| shots.len() == 1 && shots.contains(shot_id)))
            })
            .collect()
    }

    pub fn detach_shot_image(&mut self, shot_id: &str, asset_id: &str) -> Result<(), String> {
        if !self.shot_outputs(shot_id).iter().any(|a| a.id == asset_id && a.kind == Kind::Image) {
            return Err("This image is not attached to the shot".into());
        }
        let shot = self.shots.iter_mut().find(|s| s.id == shot_id).ok_or("Shot not found")?;
        shot.output_assets.retain(|id| id != asset_id);
        if shot.anchor_asset.as_deref() == Some(asset_id) {
            shot.anchor_asset = None;
            shot.use_anchor = false;
        }
        if shot.asset.as_deref() == Some(asset_id) {
            shot.asset = shot.video_asset.clone();
        }
        if !shot.hidden_image_outputs.iter().any(|id| id == asset_id) {
            shot.hidden_image_outputs.push(asset_id.to_owned());
        }
        Ok(())
    }

    pub fn select_shot_output(&mut self, shot_id: &str, asset_id: &str) -> Result<(), String> {
        let index = self
            .shots
            .iter()
            .position(|shot| shot.id == shot_id && !shot.black_gap)
            .ok_or("Shot not found")?;
        let kind = self
            .shot_outputs(shot_id)
            .into_iter()
            .find(|asset| asset.id == asset_id)
            .map(|asset| asset.kind.clone())
            .ok_or("Select an image or video output associated with this shot")?;
        let shot = &self.shots[index];
        let same_video = shot.video_asset.as_deref().or_else(|| {
            shot.asset.as_deref().filter(|id| {
                self.assets
                    .iter()
                    .any(|asset| asset.id == *id && asset.kind == Kind::Video)
            })
        }) == Some(asset_id);
        self.remember_shot_outputs(shot_id);
        let shot = &mut self.shots[index];
        match kind {
            Kind::Image => {
                shot.anchor_asset = Some(asset_id.into());
                shot.asset = Some(asset_id.into());
                shot.use_anchor = true;
            }
            Kind::Video => {
                if !same_video {
                    if let Some(old) = shot.edit.take() {
                        shot.take_edits.insert(old.asset_id.clone(), old);
                    }
                    shot.edit = shot.take_edits.remove(asset_id);
                }
                shot.video_asset = Some(asset_id.into());
                if shot.anchor_asset.is_none() {
                    shot.asset = Some(asset_id.into());
                }
            }
            _ => return Err("Only image and video outputs can be selected".into()),
        }
        self.remember_shot_outputs(shot_id);
        Ok(())
    }

    pub fn normalize_shot_outputs(&mut self) {
        for shot in &mut self.shots {
            if !shot.black_gap && shot.use_anchor && shot.anchor_prompt.is_empty() {
                shot.anchor_prompt = shot
                    .description
                    .split("\n\n")
                    .next()
                    .unwrap_or("")
                    .to_string();
            }
            if let Some(asset) = self
                .assets
                .iter()
                .find(|a| Some(&a.id) == shot.asset.as_ref())
            {
                match asset.kind {
                    Kind::Image if shot.anchor_asset.is_none() => {
                        shot.anchor_asset = Some(asset.id.clone())
                    }
                    Kind::Video if shot.video_asset.is_none() => {
                        shot.video_asset = Some(asset.id.clone())
                    }
                    _ => {}
                }
            }
        }
    }
    pub fn accept_output(
        &mut self,
        job: &Job,
        path: &str,
        remote_asset_id: Option<String>,
    ) -> String {
        let key = if let Some(asset) = self.assets.iter().find(|a| a.path == path) {
            asset.id.clone()
        } else {
            let key = id();
            let title = self
                .shots
                .iter()
                .find(|s| Some(&s.id) == job.shot.as_ref())
                .map(|s| s.title.as_str())
                .unwrap_or("Generated output");
            self.assets.push(Asset {
                id: key.clone(),
                name: format!(
                    "{} / {}",
                    title,
                    if job.kind == Kind::Image {
                        "Anchor"
                    } else {
                        "Video"
                    }
                ),
                path: path.into(),
                kind: job.kind.clone(),
                session: job.session.clone(),
                remote_asset_id,
                backend: job.backend,
                origin: job.base.clone(),
                ..Default::default()
            });
            key
        };
        if let Some(saved) = self.jobs.iter_mut().find(|j| j.id == job.id) {
            saved.downloaded = true;
            saved.download_error.clear();
        }
        if job.detached_reason.is_some() {
            return key;
        }
        if let Some(mcp) = &job.mcp {
            let current = crate::control_mcp::selection(self, job.shot.as_deref(), job.node.as_deref(), &job.kind);
            let selection_changed = mcp.selected_at_submit.as_ref()
                .map_or_else(|| current.iter().any(Option::is_some), |frozen| frozen != &current);
            let newer = self.jobs.iter().skip_while(|j| j.submission_id != job.submission_id).skip(1)
                .any(|j| j.shot == job.shot && j.node == job.node && j.kind == job.kind
                    && j.detached_reason.is_none() && !matches!(j.status.as_str(), "cancelled" | "failed"));
            if selection_changed || newer {
                if let Some(shot) = self.shots.iter_mut().find(|s| Some(&s.id) == job.shot.as_ref()) {
                    if !shot.output_assets.contains(&key) { shot.output_assets.push(key.clone()); }
                }
                if let Some(node) = job.node.as_ref() {
                    let scope = self.nodes.iter().find(|n| &n.id == node && n.design_role == Some(DesignRole::Generator))
                        .and_then(|n| n.graph_scope.clone()).filter(|scope| self.edges.contains(&(node.clone(),scope.clone())));
                    for n in self.nodes.iter_mut().filter(|n| &n.id == node || Some(&n.id) == scope.as_ref()) {
                        if job.kind == Kind::Image && !n.reference_asset_ids().contains(&key.as_str()) {
                            n.reference_assets.push(key.clone());
                        }
                    }
                }
                return key;
            }
        }
        let graph_generator = job.node.as_ref().is_some_and(|id| {
            self.nodes
                .iter()
                .any(|n| &n.id == id && n.design_role == Some(DesignRole::Generator))
        });
        if graph_generator && job.kind == Kind::Image {
            if let Some(node) = &job.node {
                let _ = self.register_generator_output(node, &key);
            }
        } else if let Some(node) = self
            .nodes
            .iter_mut()
            .find(|n| Some(&n.id) == job.node.as_ref())
        {
            node.asset = Some(key.clone());
        }
        if let Some(shot_id) = job
            .shot
            .as_deref()
            .filter(|_| matches!(job.kind, Kind::Image | Kind::Video))
        {
            self.remember_shot_outputs(shot_id);
        }
        let has_video = self
            .shots
            .iter()
            .find(|s| Some(&s.id) == job.shot.as_ref())
            .is_some_and(|s| {
                s.video_asset.is_some()
                    || self
                        .assets
                        .iter()
                        .any(|a| Some(&a.id) == s.asset.as_ref() && a.kind == Kind::Video)
            });
        if let Some(shot) = self
            .shots
            .iter_mut()
            .find(|s| Some(&s.id) == job.shot.as_ref())
        {
            match job.kind {
                Kind::Image => {
                    shot.anchor_asset = Some(key.clone());
                    shot.asset = Some(key.clone());
                    shot.use_anchor = true;
                }
                Kind::Video => {
                    if !shot.output_assets.contains(&key) {
                        shot.output_assets.push(key.clone());
                    }
                    // Importing a job is not an editorial choice. Only fill an empty cut.
                    if !has_video {
                        shot.video_asset = Some(key.clone());
                        if shot.anchor_asset.is_none() {
                            shot.asset = Some(key.clone());
                        }
                    }
                }
                _ => {}
            }
        }
        if let Some(shot_id) = job
            .shot
            .as_deref()
            .filter(|_| matches!(job.kind, Kind::Image | Kind::Video))
        {
            self.remember_shot_outputs(shot_id);
        }
        key
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn late_studio_import_preserves_the_selected_anchor_and_adds_an_alternate() {
        let mut p = trimmed_project();
        let shot = p.shots[0].id.clone();
        p.shots[0].anchor_asset = Some("chosen-anchor".into());
        let job = Job {
            id: "old".into(), submission_id: "old".into(), shot: Some(shot.clone()), kind: Kind::Image,
            mcp: Some(Box::new(crate::control_mcp::McpJob {
                selected_at_submit: Some(vec![Some("previous-anchor".into())]),
                ..Default::default()
            })), ..Default::default()
        };
        p.jobs.push(job.clone());
        let key = p.accept_output(&job, "/workspace/assets/late.png", None);
        assert_eq!(p.shots[0].anchor_asset.as_deref(), Some("chosen-anchor"));
        assert!(p.shots[0].output_assets.contains(&key));
        assert!(p.jobs[0].downloaded);
    }

    #[test]
    fn older_studio_take_cannot_choose_a_still_empty_slot_ahead_of_a_newer_request() {
        let mut p = trimmed_project();
        let job = Job {
            id:"older".into(),submission_id:"older".into(),shot:Some(p.shots[0].id.clone()),kind:Kind::Image,
            mcp:Some(Box::new(crate::control_mcp::McpJob {selected_at_submit:Some(vec![None]),..Default::default()})),
            ..Default::default()
        };
        p.jobs.push(job.clone());
        p.jobs.push(Job {id:"later".into(),submission_id:"later".into(),..job.clone()});
        let key = p.accept_output(&job, "/workspace/assets/older.png", None);
        assert!(p.shots[0].anchor_asset.is_none());
        assert!(p.shots[0].output_assets.contains(&key));
    }

    fn trimmed_project() -> Project {
        let mut project = Project::new("Selected take");
        project.scenes.push(Scene {
            id: "scene".into(),
            ..Default::default()
        });
        project.assets.push(Asset {
            id: "current".into(),
            path: "/workspace/assets/current.mp4".into(),
            kind: Kind::Video,
            ..Default::default()
        });
        project.shots.push(Shot {
            id: "shot".into(),
            scene: "scene".into(),
            duration: 5.,
            asset: Some("current".into()),
            video_asset: Some("current".into()),
            edit: Some(crate::continuity::ShotEdit {
                asset_id: "current".into(),
                in_frame: 24,
                out_frame: 120,
                fps_num: 24,
                fps_den: 1,
            }),
            ..Default::default()
        });
        project
    }

    fn review_project() -> Project {
        let mut project = trimmed_project();
        project.assets[0].backend = Backend::BflStudio;
        project.assets[0].origin = "https://bfl-studio.preview.bfl.ai".into();
        for (asset_id, submission, kind) in [
            ("earlier", "earlier-submission", Kind::Video),
            ("anchor", "anchor-submission", Kind::Image),
        ] {
            project.assets.push(Asset {
                id: asset_id.into(),
                path: format!(
                    "/workspace/assets/{submission}.{}",
                    if kind == Kind::Image { "jpg" } else { "mp4" }
                ),
                kind: kind.clone(),
                backend: Backend::BflStudio,
                origin: "https://bfl-studio.preview.bfl.ai".into(),
                ..Default::default()
            });
            let mut downloaded = job("shot", kind);
            downloaded.id = format!("native-{asset_id}");
            downloaded.submission_id = submission.into();
            downloaded.downloaded = true;
            project.jobs.push(downloaded);
        }
        let mut current = job("shot", Kind::Video);
        current.submission_id = "current".into();
        current.downloaded = true;
        project.jobs.push(current);
        project
    }

    #[test]
    fn detaching_a_shot_image_keeps_the_file_and_prevents_receipt_reattachment() {
        let mut project = review_project();
        project.shots[0].anchor_asset = Some("anchor".into());
        project.shots[0].asset = Some("anchor".into());
        project.shots[0].use_anchor = true;
        project.detach_shot_image("shot", "anchor").unwrap();
        assert!(!project.shots[0].use_anchor);
        project.normalize_shot_outputs();
        assert!(project.shot_outputs("shot").iter().all(|a| a.id != "anchor"));
        assert!(project.assets.iter().any(|a| a.id == "anchor"));
        assert!(project.jobs.iter().any(|j| j.id == "native-anchor"));
    }

    #[test]
    fn shot_outputs_keep_asset_order_and_deduplicate_selected_downloaded_takes() {
        let mut project = review_project();
        project.shots[0].anchor_asset = Some("anchor".into());
        project.shots[0].asset = Some("legacy-image".into());
        project.assets.push(Asset {
            id: "legacy-image".into(),
            path: "/imported/legacy.png".into(),
            kind: Kind::Image,
            ..Default::default()
        });
        let ids: Vec<_> = project
            .shot_outputs("shot")
            .into_iter()
            .map(|asset| asset.id.as_str())
            .collect();
        assert_eq!(ids, ["current", "earlier", "anchor", "legacy-image"]);
        assert!(project.shot_outputs("missing-shot").is_empty());
    }

    #[test]
    fn shot_outputs_require_exact_download_contract_and_never_guess_from_names_or_remote_ids() {
        let mut project = review_project();
        let mut easel = job("shot", Kind::Image);
        easel.id = "easel-job".into();
        easel.submission_id = "unused-submission".into();
        easel.backend = Backend::Easel;
        easel.base = "http://easel.local".into();
        easel.downloaded = true;
        project.jobs.push(easel);
        for (asset_id, filename, backend, origin, kind) in [
            (
                "easel",
                "easel-job.png",
                Backend::Easel,
                "http://easel.local",
                Kind::Image,
            ),
            (
                "wrong-stem",
                "copy-anchor-submission.jpg",
                Backend::BflStudio,
                "https://bfl-studio.preview.bfl.ai",
                Kind::Image,
            ),
            (
                "wrong-extension",
                "anchor-submission.gif",
                Backend::BflStudio,
                "https://bfl-studio.preview.bfl.ai",
                Kind::Image,
            ),
            (
                "wrong-backend",
                "anchor-submission.jpg",
                Backend::Easel,
                "https://bfl-studio.preview.bfl.ai",
                Kind::Image,
            ),
            (
                "wrong-origin",
                "anchor-submission.jpg",
                Backend::BflStudio,
                "https://other.example",
                Kind::Image,
            ),
            (
                "wrong-kind",
                "anchor-submission.jpg",
                Backend::BflStudio,
                "https://bfl-studio.preview.bfl.ai",
                Kind::Video,
            ),
            (
                "not-output",
                "unrelated.png",
                Backend::BflStudio,
                "https://bfl-studio.preview.bfl.ai",
                Kind::Image,
            ),
        ] {
            project.assets.push(Asset {
                id: asset_id.into(),
                name: "shot / Anchor".into(),
                path: format!("/workspace/assets/{filename}"),
                kind,
                backend,
                origin: origin.into(),
                remote_asset_id: Some("same-remote-id".into()),
                ..Default::default()
            });
        }
        let mut pending = job("shot", Kind::Image);
        pending.submission_id = "unrelated".into();
        project.jobs.push(pending);
        assert_eq!(
            project
                .shot_outputs("shot")
                .iter()
                .map(|a| a.id.as_str())
                .collect::<Vec<_>>(),
            ["current", "earlier", "anchor", "easel"]
        );
    }

    #[test]
    fn shot_outputs_exclude_ambiguous_inference_without_hiding_explicit_slots() {
        let mut project = review_project();
        project.shots.push(Shot {
            id: "other".into(),
            video_asset: Some("earlier".into()),
            ..Default::default()
        });
        let mut another = job("other", Kind::Video);
        another.submission_id = "current".into();
        another.downloaded = true;
        project.jobs.push(another);
        let mut duplicate = project.assets[2].clone();
        duplicate.id = "duplicate-anchor".into();
        duplicate.path = "/other-workspace/assets/anchor-submission.jpg".into();
        project.assets.push(duplicate);
        assert_eq!(
            project
                .shot_outputs("shot")
                .iter()
                .map(|a| a.id.as_str())
                .collect::<Vec<_>>(),
            ["current", "earlier"]
        );
        assert_eq!(
            project
                .shot_outputs("other")
                .iter()
                .map(|a| a.id.as_str())
                .collect::<Vec<_>>(),
            ["earlier"]
        );
    }

    #[test]
    fn a_historical_take_remains_with_its_generating_shot_when_another_shot_selects_it() {
        let mut project = review_project();
        project.shots.push(Shot {
            id: "other".into(),
            asset: Some("earlier".into()),
            video_asset: Some("earlier".into()),
            ..Default::default()
        });
        assert_eq!(
            project
                .shot_outputs("shot")
                .iter()
                .map(|a| a.id.as_str())
                .collect::<Vec<_>>(),
            ["current", "earlier", "anchor"]
        );
        assert_eq!(
            project
                .shot_outputs("other")
                .iter()
                .map(|a| a.id.as_str())
                .collect::<Vec<_>>(),
            ["earlier"]
        );
        let other = serde_json::to_value(&project.shots[1]).unwrap();
        project.select_shot_output("shot", "earlier").unwrap();
        assert_eq!(project.shots[0].video_asset.as_deref(), Some("earlier"));
        assert!(project.shots[0].edit.is_none());
        assert_eq!(serde_json::to_value(&project.shots[1]).unwrap(), other);
    }

    #[test]
    fn conflicting_downloaded_job_owners_exclude_inference_but_keep_explicit_membership() {
        let mut project = review_project();
        project.shots.push(Shot {
            id: "other".into(),
            ..Default::default()
        });
        project.shots.push(Shot {
            id: "explicit".into(),
            video_asset: Some("earlier".into()),
            ..Default::default()
        });
        let mut conflicting = job("other", Kind::Video);
        conflicting.submission_id = "earlier-submission".into();
        conflicting.downloaded = true;
        project.jobs.push(conflicting);
        assert_eq!(
            project
                .shot_outputs("shot")
                .iter()
                .map(|a| a.id.as_str())
                .collect::<Vec<_>>(),
            ["current", "anchor"]
        );
        assert!(project.shot_outputs("other").is_empty());
        assert_eq!(
            project
                .shot_outputs("explicit")
                .iter()
                .map(|a| a.id.as_str())
                .collect::<Vec<_>>(),
            ["earlier"]
        );
        let before = serde_json::to_value(&project).unwrap();
        assert!(project.select_shot_output("shot", "earlier").is_err());
        assert_eq!(serde_json::to_value(&project).unwrap(), before);
    }

    #[test]
    fn explicitly_shared_selected_unit_keeps_each_shots_video_anchor_and_trim() {
        let mut project = review_project();
        project.shots[0].unit = "shared-unit".into();
        project.shots[0].anchor_asset = Some("anchor".into());
        project.shots[0].asset = Some("anchor".into());
        let mut shared = project.shots[0].clone();
        shared.id = "shared-shot".into();
        project.shots.push(shared);
        assert_eq!(
            project
                .shot_outputs("shot")
                .iter()
                .map(|a| a.id.as_str())
                .collect::<Vec<_>>(),
            ["current", "earlier", "anchor"]
        );
        assert_eq!(
            project
                .shot_outputs("shared-shot")
                .iter()
                .map(|a| a.id.as_str())
                .collect::<Vec<_>>(),
            ["current", "anchor"]
        );
        let before = serde_json::to_value(&project).unwrap();
        project.select_shot_output("shot", "current").unwrap();
        project
            .select_shot_output("shared-shot", "current")
            .unwrap();
        let mut expected = before;
        expected["shots"][0]["output_assets"] = serde_json::json!(["anchor", "current"]);
        expected["shots"][1]["output_assets"] = serde_json::json!(["anchor", "current"]);
        assert_eq!(serde_json::to_value(&project).unwrap(), expected);
    }

    #[test]
    fn failed_or_undownloaded_jobs_do_not_claim_unselected_assets() {
        let mut project = review_project();
        for (submission, status, downloaded) in [
            ("failed-output", "failed", true),
            ("pending-output", "completed", false),
        ] {
            let mut candidate = job("shot", Kind::Image);
            candidate.submission_id = submission.into();
            candidate.status = status.into();
            candidate.downloaded = downloaded;
            project.jobs.push(candidate);
            project.assets.push(Asset {
                id: submission.into(),
                path: format!("/workspace/assets/{submission}.png"),
                kind: Kind::Image,
                backend: Backend::BflStudio,
                origin: "https://bfl-studio.preview.bfl.ai".into(),
                ..Default::default()
            });
        }
        assert_eq!(
            project
                .shot_outputs("shot")
                .iter()
                .map(|a| a.id.as_str())
                .collect::<Vec<_>>(),
            ["current", "earlier", "anchor"]
        );
    }

    #[test]
    fn reselecting_the_same_video_preserves_trim_and_records_history_once() {
        let mut project = review_project();
        let before = serde_json::to_value(&project).unwrap();
        project.select_shot_output("shot", "current").unwrap();
        project.select_shot_output("shot", "current").unwrap();
        let mut expected = before;
        expected["shots"][0]["output_assets"] = serde_json::json!(["current"]);
        assert_eq!(serde_json::to_value(&project).unwrap(), expected);
    }

    #[test]
    fn explicitly_selecting_an_earlier_video_clears_trim_and_preserves_other_provenance() {
        let mut project = review_project();
        project.shots[0].anchor_asset = Some("anchor".into());
        project.shots[0].asset = Some("anchor".into());
        project.shots[0].description = "Keep the authored action.".into();
        project.shots[0].prompt_ids = vec!["saved-prompt".into()];
        let before = serde_json::to_value(&project).unwrap();
        project.select_shot_output("shot", "earlier").unwrap();
        let mut expected = before;
        expected["shots"][0]["video_asset"] = serde_json::json!("earlier");
        let saved_edit = expected["shots"][0]
            .as_object_mut()
            .unwrap()
            .remove("edit")
            .unwrap();
        expected["shots"][0]["take_edits"] = serde_json::json!({"current":saved_edit});
        expected["shots"][0]["output_assets"] = serde_json::json!(["anchor", "current", "earlier"]);
        assert_eq!(serde_json::to_value(&project).unwrap(), expected);
    }

    #[test]
    fn explicitly_selecting_an_image_keeps_video_trim_and_records_history() {
        let mut project = review_project();
        let before = serde_json::to_value(&project).unwrap();
        project.select_shot_output("shot", "anchor").unwrap();
        let mut expected = before;
        expected["shots"][0]["anchor_asset"] = serde_json::json!("anchor");
        expected["shots"][0]["asset"] = serde_json::json!("anchor");
        expected["shots"][0]["use_anchor"] = serde_json::json!(true);
        expected["shots"][0]["output_assets"] = serde_json::json!(["current", "anchor"]);
        assert_eq!(serde_json::to_value(&project).unwrap(), expected);
    }

    #[test]
    fn selecting_unowned_missing_or_nonvisual_assets_never_mutates_the_project() {
        let mut project = review_project();
        project.shots.push(Shot {
            id: "other".into(),
            asset: Some("other-image".into()),
            ..Default::default()
        });
        project.assets.push(Asset {
            id: "other-image".into(),
            kind: Kind::Image,
            ..Default::default()
        });
        project.assets.push(Asset {
            id: "audio".into(),
            kind: Kind::Audio,
            ..Default::default()
        });
        project.shots[0].anchor_asset = Some("audio".into());
        let before = serde_json::to_value(&project).unwrap();
        for (shot, asset) in [
            ("shot", "other-image"),
            ("shot", "audio"),
            ("shot", "missing"),
            ("missing", "current"),
        ] {
            assert!(project.select_shot_output(shot, asset).is_err());
            assert_eq!(serde_json::to_value(&project).unwrap(), before);
        }
    }

    #[test]
    fn detached_download_is_reviewable_and_requires_explicit_selection() {
        let mut project = review_project();
        let before_shot = serde_json::to_value(&project.shots[0]).unwrap();
        let mut late = job("shot", Kind::Video);
        late.submission_id = "late-submission".into();
        late.detached_reason = Some("A newer take is already selected.".into());
        project.jobs.push(late.clone());
        let asset_id = project.accept_output(&late, "/workspace/assets/late-submission.mp4", None);
        assert_eq!(
            serde_json::to_value(&project.shots[0]).unwrap(),
            before_shot
        );
        assert_eq!(project.shot_outputs("shot").last().unwrap().id, asset_id);
        project.select_shot_output("shot", &asset_id).unwrap();
        assert_eq!(
            project.shots[0].video_asset.as_deref(),
            Some(asset_id.as_str())
        );
        assert!(project.shots[0].edit.is_none());
        assert!(project.jobs.last().unwrap().detached_reason.is_some());
    }

    #[test]
    fn selecting_video_without_an_anchor_updates_the_legacy_slot() {
        let mut project = review_project();
        project.select_shot_output("shot", "earlier").unwrap();
        assert_eq!(project.shots[0].asset.as_deref(), Some("earlier"));
        assert_eq!(project.shots[0].video_asset.as_deref(), Some("earlier"));
        assert!(project.shots[0].anchor_asset.is_none());
        assert!(!project.shots[0].use_anchor);
    }

    #[test]
    fn imported_retimed_video_history_survives_switching_and_project_reload() {
        let mut project = review_project();
        project.assets[0].path = "/editor/retimed-import.mp4".into();
        project.shots[0].description = "Original shot description".into();
        project.shots[0].anchor_prompt = "Original anchor prompt".into();
        let before = serde_json::to_value(&project).unwrap();
        project.select_shot_output("shot", "earlier").unwrap();
        let serialized = serde_json::to_value(&project).unwrap();
        assert_eq!(
            serialized["shots"][0]["output_assets"],
            serde_json::json!(["current", "earlier"])
        );
        let mut reloaded: Project = serde_json::from_value(serialized).unwrap();
        reloaded.validate().unwrap();
        assert_eq!(
            reloaded
                .shot_outputs("shot")
                .iter()
                .map(|a| a.id.as_str())
                .collect::<Vec<_>>(),
            ["current", "earlier", "anchor"]
        );
        reloaded.select_shot_output("shot", "current").unwrap();
        reloaded.select_shot_output("shot", "current").unwrap();
        let after = serde_json::to_value(&reloaded).unwrap();
        assert_eq!(
            after["shots"][0]["output_assets"],
            serde_json::json!(["current", "earlier"])
        );
        assert_eq!(after["shots"][0]["video_asset"], "current");
        assert_eq!(
            after["shots"][0]["description"],
            before["shots"][0]["description"]
        );
        assert_eq!(
            after["shots"][0]["anchor_prompt"],
            before["shots"][0]["anchor_prompt"]
        );
        for field in ["assets", "jobs", "prompts"] {
            assert_eq!(after[field], before[field]);
        }
    }

    #[test]
    fn publishing_a_take_retains_the_prior_imported_anchor_and_video() {
        let mut project = trimmed_project();
        project.assets.push(Asset {
            id: "imported-anchor".into(),
            path: "/editor/anchor.png".into(),
            kind: Kind::Image,
            ..Default::default()
        });
        project.shots[0].asset = Some("imported-anchor".into());
        project.shots[0].anchor_asset = Some("imported-anchor".into());
        project.shots[0].use_anchor = true;
        let generated = job("shot", Kind::Video);
        let chosen = project.accept_output(&generated, "/workspace/assets/new-output.mp4", None);
        let saved = serde_json::to_value(&project).unwrap();
        assert_eq!(
            saved["shots"][0]["output_assets"],
            serde_json::json!(["imported-anchor", "current", chosen])
        );
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite");
        let store = crate::store::Store::open(&path).unwrap();
        store
            .save(&Workspace {
                projects: vec![serde_json::from_value(saved).unwrap()],
                ..Default::default()
            })
            .unwrap();
        drop(store);
        let mut loaded = crate::store::Store::open(&path)
            .unwrap()
            .load()
            .unwrap()
            .projects
            .remove(0);
        assert_eq!(
            loaded
                .shot_outputs("shot")
                .iter()
                .map(|a| a.id.as_str())
                .collect::<Vec<_>>(),
            ["current", "imported-anchor", chosen.as_str()]
        );
        assert_eq!(loaded.shots[0].video_asset.as_deref(), Some("current"));
        let trim = serde_json::to_value(&loaded.shots[0].edit).unwrap();
        assert!(!trim.is_null());
        loaded.select_shot_output("shot", &chosen).unwrap();
        assert!(loaded.shots[0].edit.is_none());
        loaded.select_shot_output("shot", "current").unwrap();
        assert_eq!(serde_json::to_value(&loaded.shots[0].edit).unwrap(), trim);
    }

    #[test]
    fn saved_output_history_has_shared_explicit_membership_without_job_inference() {
        let mut project = review_project();
        project.jobs.clear();
        project.shots.push(Shot {
            id: "other".into(),
            ..Default::default()
        });
        let mut saved = serde_json::to_value(&project).unwrap();
        saved["shots"][0]["output_assets"] = serde_json::json!(["anchor"]);
        saved["shots"][1]["output_assets"] = serde_json::json!(["anchor"]);
        let loaded: Project = serde_json::from_value(saved).unwrap();
        assert_eq!(
            loaded
                .shot_outputs("shot")
                .iter()
                .map(|a| a.id.as_str())
                .collect::<Vec<_>>(),
            ["current", "anchor"]
        );
        assert_eq!(
            loaded
                .shot_outputs("other")
                .iter()
                .map(|a| a.id.as_str())
                .collect::<Vec<_>>(),
            ["anchor"]
        );
    }

    #[test]
    fn shot_output_history_roundtrips_and_old_documents_keep_the_field_absent() {
        let legacy = serde_json::to_value(&trimmed_project().shots[0]).unwrap();
        assert!(legacy.get("output_assets").is_none());
        let loaded: Shot = serde_json::from_value(legacy.clone()).unwrap();
        assert_eq!(serde_json::to_value(loaded).unwrap(), legacy);
        let mut with_history = legacy;
        with_history["output_assets"] = serde_json::json!(["historical-image", "historical-video"]);
        let loaded: Shot = serde_json::from_value(with_history.clone()).unwrap();
        assert_eq!(serde_json::to_value(loaded).unwrap(), with_history);
        with_history["output_assets"] = serde_json::json!([]);
        let loaded: Shot = serde_json::from_value(with_history).unwrap();
        assert!(serde_json::to_value(loaded)
            .unwrap()
            .get("output_assets")
            .is_none());
        let mut legacy_project = trimmed_project();
        legacy_project.normalize_shot_outputs();
        assert!(serde_json::to_value(legacy_project).unwrap()["shots"][0]
            .get("output_assets")
            .is_none());
    }

    #[test]
    fn remembering_outputs_skips_unknown_nonvisual_ids_and_is_idempotent() {
        let mut project = review_project();
        project.assets.push(Asset {
            id: "audio".into(),
            kind: Kind::Audio,
            ..Default::default()
        });
        project.shots[0].asset = Some("missing".into());
        project.shots[0].anchor_asset = Some("audio".into());
        let before = serde_json::to_value(&project).unwrap();
        project.remember_shot_outputs("missing-shot");
        assert_eq!(serde_json::to_value(&project).unwrap(), before);
        project.remember_shot_outputs("shot");
        assert_eq!(
            serde_json::to_value(&project).unwrap()["shots"][0]["output_assets"],
            serde_json::json!(["current"])
        );
        let remembered = serde_json::to_value(&project).unwrap();
        project.remember_shot_outputs("shot");
        assert_eq!(serde_json::to_value(&project).unwrap(), remembered);
    }

    #[test]
    fn project_validation_rejects_missing_or_nonvisual_output_history() {
        let mut project = review_project();
        project.assets.push(Asset {
            id: "audio".into(),
            kind: Kind::Audio,
            ..Default::default()
        });
        for ids in [
            serde_json::json!(["current", "anchor"]),
            serde_json::json!(["missing"]),
            serde_json::json!(["audio"]),
        ] {
            let mut saved = serde_json::to_value(&project).unwrap();
            saved["shots"][0]["output_assets"] = ids.clone();
            let loaded: Project = serde_json::from_value(saved).unwrap();
            assert_eq!(
                loaded.validate().is_ok(),
                ids == serde_json::json!(["current", "anchor"])
            );
        }
    }

    #[test]
    fn new_video_is_a_candidate_until_selected_and_original_trim_is_restorable() {
        let mut project = trimmed_project();
        let trim = project.shots[0].edit.clone();
        let selected =
            project.accept_output(&job("shot", Kind::Video), "/workspace/assets/new.mp4", None);
        assert_eq!(project.shots[0].video_asset.as_deref(), Some("current"));
        assert_eq!(project.shots[0].edit, trim);
        project.select_shot_output("shot", &selected).unwrap();
        assert!(project.shots[0].edit.is_none());
        project.select_shot_output("shot", "current").unwrap();
        assert_eq!(project.shots[0].edit, trim);
    }

    #[test]
    fn replaying_the_selected_video_download_preserves_its_trim() {
        let mut project = trimmed_project();
        let trim = project.shots[0].edit.clone();
        let job = job("shot", Kind::Video);
        let selected = project.accept_output(&job, "/workspace/assets/current.mp4", None);
        assert_eq!(selected, "current");
        assert_eq!(project.shots[0].edit, trim);
        assert_eq!(project.assets.len(), 1);
    }

    #[test]
    fn accepting_a_new_take_keeps_unrelated_control_mutations_valid() {
        let temporary = tempfile::tempdir().unwrap();
        let project = trimmed_project();
        let project_id = project.id.clone();
        let workspace = Workspace {
            projects: vec![project],
            active: 0,
            ..Default::default()
        };
        let store = crate::store::Store::open(&temporary.path().join("workspace.sqlite")).unwrap();
        store.save(&workspace).unwrap();
        let mut app = crate::App::with_context(
            &eframe::egui::Context::default(),
            temporary.path().to_path_buf(),
            store,
            workspace,
        );
        let job = job("shot", Kind::Video);
        app.w.projects[0].accept_output(&job, "/workspace/assets/new.mp4", None);
        let result = app.control_command(
            "projects.update",
            serde_json::json!({
                "operation_id": "notes-after-new-take",
                "project_id": project_id,
                "notes": "Review the new take"
            }),
        );
        assert!(result.is_ok(), "{result:?}");
        assert_eq!(app.w.projects[0].notes, "Review the new take");
    }

    #[test]
    fn a_detached_late_output_is_retained_without_changing_the_selected_take() {
        let mut p = trimmed_project();
        let trim = p.shots[0].edit.clone();
        let mut job = Job {
            id: "late".into(),
            shot: Some("shot".into()),
            kind: Kind::Video,
            ..Default::default()
        };
        job.detached_reason =
            Some("Reconciled unresolved request; a deliberate new take is selected.".into());
        p.jobs.push(job.clone());
        let asset = p.accept_output(&job, "/workspace/assets/late.mp4", None);
        assert!(p.assets.iter().any(|a| a.id == asset));
        assert!(p.jobs[0].downloaded);
        assert_eq!(p.shots[0].video_asset.as_deref(), Some("current"));
        assert_eq!(p.shots[0].edit, trim);
    }

    #[test]
    fn graph_generations_keep_takes_and_publish_only_the_connected_concept_output() {
        let mut p = Project::new("test");
        let concept = p.add_concept(ConceptKind::Character);
        p.ensure_concept_graph(&concept).unwrap();
        let generator = p
            .edges
            .iter()
            .find(|(_, to)| to == &concept)
            .unwrap()
            .0
            .clone();
        let job = Job {
            id: "one".into(),
            node: Some(generator.clone()),
            kind: Kind::Image,
            ..Default::default()
        };
        let first = p.accept_output(&job, "/workspace/assets/first.png", None);
        let mut next = job.clone();
        next.id = "two".into();
        let second = p.accept_output(&next, "/workspace/assets/second.png", None);
        for id in [&generator, &concept] {
            let n = p.nodes.iter().find(|n| &n.id == id).unwrap();
            assert_eq!(n.reference_asset_ids(), [first.as_str(), second.as_str()]);
            assert_eq!(n.selected_variant.as_deref(), Some(second.as_str()));
        }
        assert_eq!(
            p.accept_output(&next, "/workspace/assets/second.png", None),
            second
        );
        assert_eq!(
            p.nodes
                .iter()
                .find(|n| n.id == concept)
                .unwrap()
                .reference_asset_ids()
                .len(),
            2
        );
    }

    fn job(shot: &str, kind: Kind) -> Job {
        Job {
            id: id(),
            kind,
            status: "completed".into(),
            shot: Some(shot.into()),
            session: "Test".into(),
            backend: Backend::BflStudio,
            base: "https://bfl-studio.preview.bfl.ai".into(),
            ..Default::default()
        }
    }

    #[test]
    fn anchor_and_video_downloads_bind_separately_and_recovery_is_idempotent() {
        let mut project = Project::new("Klaus");
        let shot = Shot {
            id: id(),
            title: "The question".into(),
            ..Default::default()
        };
        let shot_id = shot.id.clone();
        project.shots.push(shot);
        let image = job(&shot_id, Kind::Image);
        let video = job(&shot_id, Kind::Video);
        project.jobs.extend([image.clone(), video.clone()]);
        let anchor =
            project.accept_output(&image, "/tmp/anchor.png", Some("image-provider-id".into()));
        let clip = project.accept_output(&video, "/tmp/shot.mp4", Some("video-provider-id".into()));
        project.accept_output(&video, "/tmp/shot.mp4", Some("video-provider-id".into()));
        assert_eq!(project.assets.len(), 2);
        assert_eq!(
            project.shots[0].anchor_asset.as_deref(),
            Some(anchor.as_str())
        );
        assert_eq!(project.shots[0].video_asset.as_deref(), Some(clip.as_str()));
        assert_eq!(project.shots[0].asset.as_deref(), Some(anchor.as_str()));
        assert!(project.jobs.iter().all(|j| j.downloaded));
        assert_eq!(
            project.assets[0].remote_asset_id.as_deref(),
            Some("image-provider-id")
        );
    }

    #[test]
    fn legacy_selected_video_migrates_without_inventing_anchor_copy() {
        let mut project = Project::new("Klaus");
        let shot = Shot {
            id: id(),
            asset: Some("old-video".into()),
            description: "Opening frame.\n\nThen he speaks.".into(),
            ..Default::default()
        };
        project.shots.push(shot);
        project.assets.push(Asset {
            id: "old-video".into(),
            kind: Kind::Video,
            ..Default::default()
        });
        project.normalize_shot_outputs();
        assert_eq!(project.shots[0].video_asset.as_deref(), Some("old-video"));
        assert!(project.shots[0].anchor_asset.is_none());
        assert!(project.shots[0].anchor_prompt.is_empty());
    }

    #[test]
    fn reloading_project_preserves_reference_mode_blanks_and_legacy_anchor_behavior() {
        let mut project = trimmed_project();
        project.shots[0].description = "The captain speaks.\n\nA longer action paragraph.".into();
        for (id, use_anchor, black_gap, anchor_prompt) in [
            ("legacy-anchor", true, false, ""),
            (
                "authored-anchor",
                true,
                false,
                "A face in the lantern light.",
            ),
            (
                "stored-anchor-draft",
                false,
                false,
                "The other end of the table.",
            ),
            ("gap", false, true, ""),
        ] {
            project.shots.push(Shot {
                id: id.into(),
                scene: "scene".into(),
                description: "Legacy still direction.\n\nThe actor answers.".into(),
                duration: 5.,
                use_anchor,
                black_gap,
                anchor_prompt: anchor_prompt.into(),
                ..Default::default()
            });
        }
        let saved = crate::project_io::encode(&project).unwrap();
        let loaded = crate::project_io::decode(&saved).unwrap();
        let mut expected = serde_json::to_value(project).unwrap();
        expected["shots"][1]["anchor_prompt"] = serde_json::json!("Legacy still direction.");
        assert_eq!(serde_json::to_value(&loaded).unwrap(), expected);
        let reopened =
            crate::project_io::decode(&crate::project_io::encode(&loaded).unwrap()).unwrap();
        assert_eq!(serde_json::to_value(reopened).unwrap(), expected);
    }

    #[test]
    fn workspace_reload_keeps_the_same_reference_mode_video_request_and_receipt() {
        use serde_json::{json, to_value};

        let directory = tempfile::tempdir().unwrap();
        let sheet_path = directory.path().join("sheet.png");
        image::RgbImage::new(2, 2).save(&sheet_path).unwrap();
        let hash = "a".repeat(64);
        let library_id = id();
        let submission_id = id();
        let mut project = review_project();
        project.assets.push(Asset {
            id: "sheet".into(),
            kind: Kind::Image,
            path: sheet_path.to_string_lossy().into(),
            sha256: Some(hash.clone()),
            remote_asset_id: Some(library_id.clone()),
            backend: Backend::BflStudio,
            origin: crate::bfl::BASE.into(),
            ..Default::default()
        });
        let concept_id = project.add_concept(ConceptKind::Character);
        let concept = project.nodes.last_mut().unwrap();
        concept.title = "Captain".into();
        concept.reference_name = "captain".into();
        concept.asset = Some("sheet".into());
        project.shots[0]
            .concept_variants
            .insert(concept_id, "sheet".into());
        project.shots[0].description = "@captain whispers, \"Wait here.\"".into();
        project.shots[0].anchor_asset = Some("anchor".into());
        assert!(!project.shots[0].use_anchor);

        let request = |project: &Project| {
            let shot = &project.shots[0];
            let inputs = crate::inputs::compile(
                project,
                Some(&shot.id),
                None,
                &Kind::Video,
                "flux-3-omni",
                &shot.description,
            )
            .unwrap();
            crate::api::Request {
                kind: Kind::Video,
                model: "flux-3-omni".into(),
                prompt: inputs.effective_prompt,
                media_refs: inputs.references,
                first_frame: inputs.first_frame,
                aspect_ratio: "16:9".into(),
                resolution: "hd".into(),
                seconds: 5,
                submission_id: submission_id.clone(),
                ..Default::default()
            }
        };
        let bindings = vec![crate::studio_mcp::MediaBinding {
            asset_id: "sheet".into(),
            sha256: hash,
            remote_asset_id: library_id.clone(),
        }];
        let prepared = request(&project);
        let call = crate::studio_mcp::build_request(&prepared, &bindings).unwrap();
        assert!(call["input"]["prompt"]
            .as_str()
            .unwrap()
            .contains(&project.shots[0].description));
        assert_eq!(
            call["input"]["references"],
            json!([
                {"type": "image", "source": format!("asset:{library_id}"), "name": "captain"}
            ])
        );
        assert!(call["input"].get("start_frame").is_none());
        project.jobs.last_mut().unwrap().mcp = Some(Box::new(crate::control_mcp::McpJob {
            request: prepared,
            bindings: bindings.clone(),
            call: Some(call.clone()),
            receipt: Some(crate::studio_mcp::Receipt {
                request_id: Some(id()),
                state: "completed".into(),
                output_ids: vec![id()],
            }),
            ..Default::default()
        }));
        let expected = to_value(&project).unwrap();
        let path = directory.path().join("workspace.sqlite");
        let workspace = Workspace {
            projects: vec![project],
            ..Default::default()
        };
        crate::store::Store::open(&path)
            .unwrap()
            .save(&workspace)
            .unwrap();
        let store = crate::store::Store::open(&path).unwrap();
        let mut loaded = store.load().unwrap();
        let project = &mut loaded.projects[0];
        project.normalize_scenes();
        project.normalize_black_gaps();
        project.normalize_shot_outputs();
        project.validate().unwrap();
        assert_eq!(to_value(&*project).unwrap(), expected);
        assert_eq!(
            crate::studio_mcp::build_request(&request(project), &bindings).unwrap(),
            call
        );
        store.save(&loaded).unwrap();
        assert_eq!(
            to_value(&store.load().unwrap().projects[0]).unwrap(),
            expected
        );
    }
}
