use crate::model::*;

impl Project {
    pub fn normalize_shot_outputs(&mut self) {
        for shot in &mut self.shots {
            if shot.anchor_prompt.is_empty() {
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
                    if shot.edit.as_ref().is_some_and(|edit| edit.asset_id != key) {
                        shot.edit = None;
                    }
                    shot.video_asset = Some(key.clone());
                    if shot.anchor_asset.is_none() {
                        shot.asset = Some(key.clone());
                    }
                }
                _ => {}
            }
        }
        key
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn selecting_a_new_video_clears_only_the_previous_takes_trim() {
        let mut project = trimmed_project();
        let job = job("shot", Kind::Video);
        let selected = project.accept_output(&job, "/workspace/assets/new.mp4", None);
        assert_eq!(
            project.shots[0].video_asset.as_deref(),
            Some(selected.as_str())
        );
        assert!(project.shots[0].edit.is_none());
        assert!(project.assets.iter().any(|asset| asset.id == "current"));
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
    fn legacy_selected_video_migrates_without_becoming_an_anchor() {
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
        assert_eq!(project.shots[0].anchor_prompt, "Opening frame.");
    }
}
