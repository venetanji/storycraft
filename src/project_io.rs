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
