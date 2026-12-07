use crate::model::*;
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
pub struct ProjectFile {
    pub format: String,
    pub version: u32,
    pub project: Project,
}

pub fn decode(text: &str) -> Result<Project> {
    let file: ProjectFile = serde_json::from_str(text)?;
    if file.format != "storycraft-project" || file.version != 1 {
        bail!("Unsupported Storycraft project format/version");
    }
    let mut project = file.project;
    project.normalize_scenes();
    project.normalize_black_gaps();
    project.normalize_shot_outputs();
    project.validate()?;
    Ok(project)
}

pub fn encode(project: &Project) -> Result<String> {
    project.validate()?;
    Ok(serde_json::to_string_pretty(&ProjectFile {
        format: "storycraft-project".into(),
        version: 1,
        project: project.clone(),
    })?)
}

pub fn import(workspace: &mut Workspace, project: Project) -> Result<()> {
    if workspace.projects.iter().any(|p| p.id == project.id) {
        bail!("This project is already imported; existing work was preserved");
    }
    workspace.projects.push(project);
    workspace.active = workspace.projects.len() - 1;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camera_round_trips_and_legacy_shots_default_to_empty() {
        let mut project = Project::new("Camera fixture");
        project.scenes.push(Scene {
            id: "scene".into(),
            ..Default::default()
        });
        project.shots.push(Shot {
            id: "shot".into(),
            scene: "scene".into(),
            duration: 8.,
            camera: "Eye-level tracking shot.".into(),
            ..Default::default()
        });
        let saved = encode(&project).unwrap();
        assert_eq!(
            decode(&saved).unwrap().shots[0].camera,
            project.shots[0].camera
        );
        let mut legacy: serde_json::Value = serde_json::from_str(&saved).unwrap();
        legacy["project"]["shots"][0]
            .as_object_mut()
            .unwrap()
            .remove("camera");
        assert!(decode(&legacy.to_string()).unwrap().shots[0]
            .camera
            .is_empty());
        project.shots[0].camera = "x".repeat(501);
        assert!(encode(&project).is_err());
    }

    #[test]
    fn legacy_scene_names_migrate_to_shared_scene_and_round_trip() {
        let mut p = Project::new("Klaus");
        for title in ["The question", "The reply"] {
            p.shots.push(Shot {
                id: id(),
                scene: "Hamburg tavern".into(),
                title: title.into(),
                description: "Authored prompt\n\nExact words.".into(),
                duration: 8.,
                asset: None,
                ..Default::default()
            });
        }
        p.normalize_scenes();
        assert_eq!(p.scenes.len(), 1);
        assert_eq!(p.scenes[0].title, "Hamburg tavern");
        assert_eq!(p.shots[0].scene, p.scenes[0].id);
        assert_eq!(p.shots[1].scene, p.scenes[0].id);
        let loaded = decode(&encode(&p).unwrap()).unwrap();
        assert_eq!(loaded.shots[0].description, p.shots[0].description);
        assert_eq!(loaded.scenes.len(), 1);
        assert!(loaded.assets.is_empty());
        assert!(loaded.jobs.is_empty());
    }

    #[test]
    fn klaus_legacy_null_source_spans_migrate_without_assuming_black_shot_names() {
        let source = r#"{
          "format":"storycraft-project","version":1,
          "project":{
            "name":"Klaus - FilmCraft picture conform",
            "id":"1bef29e7-b230-5ef3-aeab-2be1f54e0fa2",
            "notes":"FilmCraft owns the transitions, motion, layered sound and mix. Blank spans represent black.",
            "scenes":[{"id":"7cc23d09-401e-53c1-b8d9-0e9ae860710e","title":"Contest cut","collection":"Contest cut",
              "description":"Visible picture spans in editorial order"}],
            "nodes":[],"assets":[{"id":"dark","kind":"Video","path":"intentional-black.mp4",
              "name":"Black","origin":"","session":"FilmCraft conform"}],
            "edges":[],"jobs":[],"sessions":[],
            "shots":[
              {"id":"e1af6905-2c30-59d9-a025-5d0522a7cf1f","scene":"7cc23d09-401e-53c1-b8d9-0e9ae860710e","title":"Black","unit":"1","duration":0.375,
                "description":"Black","anchor_prompt":"","source_status":"FilmCraft frames 0 to 9 (exclusive)"},
              {"id":"regular","scene":"7cc23d09-401e-53c1-b8d9-0e9ae860710e","title":"Black","unit":"2","duration":8.958333333333334,
                "description":"Black","video_asset":"dark","source_status":"FilmCraft frames 9 to 224 (exclusive)"},
              {"id":"7e2fd40a-97e8-5e4b-8e52-32066764bc82","scene":"7cc23d09-401e-53c1-b8d9-0e9ae860710e","title":"Black","unit":"4","duration":0.2916666666666667,
                "description":"Black","anchor_prompt":"Black","source_status":"FilmCraft frames 224 to 231 (exclusive)"},
              {"id":"unrendered","scene":"7cc23d09-401e-53c1-b8d9-0e9ae860710e","title":"Black","duration":1.0,"description":"Black",
                "source_status":"Planned"},
              {"id":"2ab47f3e-c65d-52bf-82ae-47cb29a0387b","unit":"22","scene":"7cc23d09-401e-53c1-b8d9-0e9ae860710e","title":"Black","duration":1.0,"description":"Black",
                "source_status":"FilmCraft frames 1852 to 1861 (exclusive)"},
              {"id":"fbe65b39-77cb-5661-9a37-2b7af16a84fb","unit":"32","scene":"7cc23d09-401e-53c1-b8d9-0e9ae860710e","title":"Black","duration":0.375,"description":"Black",
                "source_status":"FilmCraft frames 2852 to 2861 (exclusive)"}
            ]
          }}"#;
        let project = decode(source).unwrap();
        let flags = |project: &Project| {
            project
                .shots
                .iter()
                .map(|s| s.black_gap)
                .collect::<Vec<_>>()
        };
        assert_eq!(flags(&project), [true, false, true, false, false, false]);
        assert_eq!(project.shots[1].video_asset.as_deref(), Some("dark"));
        assert!(project.shots[2].anchor_prompt.is_empty());
        let timeline = crate::sequence::Timeline::new(&project.shots, &project.assets);
        assert_eq!(timeline.clips[0].frames, 9);
        assert_eq!(timeline.clips[2].start_frame, 224);
        assert_eq!(timeline.clips[2].frames, 7);
        let bytes = encode(&project).unwrap();
        assert_eq!(flags(&decode(&bytes).unwrap()), flags(&project));
        assert_eq!(bytes.matches("\"black_gap\"").count(), 2);
        assert!(flags(
            &decode(&source.replace("7cc23d09-401e-53c1-b8d9-0e9ae860710e", "ordinary-scene"))
                .unwrap()
        )
        .iter()
        .all(|flag| !flag));
    }

    #[test]
    fn explicit_gap_cannot_be_a_missing_asset_or_video() {
        let mut project = Project::new("Cut");
        project.shots.push(Shot {
            id: "gap".into(),
            scene: "Scene".into(),
            title: "Black".into(),
            duration: 0.125,
            black_gap: true,
            ..Default::default()
        });
        project.normalize_scenes();
        assert!(decode(&encode(&project).unwrap()).unwrap().shots[0].black_gap);
        assert!(project.add_shot_node("gap").is_err());
        project.shots[0].asset = Some("offline-video".into());
        assert!(project
            .validate()
            .unwrap_err()
            .to_string()
            .contains("without shot content"));
    }

    #[test]
    fn import_preserves_existing_projects_and_refuses_duplicate() {
        let mut w = Workspace::default();
        let original = w.projects[0].id.clone();
        let p = Project::new("Klaus");
        import(&mut w, p.clone()).unwrap();
        assert_eq!(w.projects[0].id, original);
        assert_eq!(w.active, 1);
        assert!(import(&mut w, p).is_err());
        assert_eq!(w.projects.len(), 2);
    }

    #[test]
    fn rejects_broken_scene_membership() {
        let mut p = Project::new("Klaus");
        p.shots.push(Shot {
            id: id(),
            scene: "missing".into(),
            ..Default::default()
        });
        assert!(p.validate().is_err());
    }
}
