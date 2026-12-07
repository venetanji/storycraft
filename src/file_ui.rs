use super::*;

pub(super) enum Target {
    Media {
        project: String,
        image_node: Option<String>,
    },
    Project {
        active: String,
    },
    Script {
        project: String,
        scene: Option<String>,
        collection: String,
    },
    Export,
    FilmCraft,
    Reference {
        project: String,
        shot: Option<String>,
        node: Option<String>,
        kind: Kind,
        backend: Backend,
    },
}

pub(super) struct Pending {
    pub id: String,
    pub label: &'static str,
    pub target: Target,
}

impl App {
    pub(super) fn begin_file_task(
        &mut self,
        label: &'static str,
        target: Target,
        request: file_tasks::Request,
    ) {
        self.start_file_future(label, target, file_tasks::run(request));
    }

    fn start_file_future<F>(&mut self, label: &'static str, target: Target, future: F)
    where
        F: std::future::Future<Output = anyhow::Result<Option<file_tasks::Output>>>
            + Send
            + 'static,
    {
        if let Some(pending) = &self.file_task {
            self.notice = format!(
                "{} is in progress. Finish its file picker before starting another file action.",
                pending.label
            );
            return;
        }
        let token = id();
        self.file_task = Some(Pending {
            id: token.clone(),
            label,
            target,
        });
        self.notice =
            format!("{label}: choose a file in the file picker. You can continue working here.");
        let tx = self.tx.clone();
        let operation = self.runtime.spawn(future);
        self.runtime.spawn(async move {
            let result = operation
                .await
                .map_err(|_| {
                    "File action was interrupted. Try selecting the file again.".to_owned()
                })
                .and_then(|result| result.map_err(|error| error.to_string()));
            let _ = tx.send(Event::FileFinished(token, result));
        });
    }

    pub(super) fn finish_file_task(
        &mut self,
        token: &str,
        result: Result<Option<file_tasks::Output>, String>,
    ) {
        if self.file_task.as_ref().is_none_or(|task| task.id != token) {
            return;
        }
        let task = self.file_task.take().unwrap();
        let output = match result {
            Ok(Some(output)) => output,
            Ok(None) => {
                self.notice = format!("{} cancelled", task.label);
                return;
            }
            Err(error) => {
                self.notice = format!("{} failed: {error}", task.label);
                return;
            }
        };
        match (task.target, output) {
            (Target::Media { project, image_node }, file_tasks::Output::Media(asset)) => {
                let touches_active_node = image_node.is_some() && self.p().id == project;
                if touches_active_node {
                    self.checkpoint();
                }
                let Some(target) = self.w.projects.iter_mut().find(|p| p.id == project) else {
                    self.notice = "The original import project is no longer open. The copied media was not attached to another project.".into();
                    return;
                };
                let name = asset.name.clone();
                let project_name = target.name.clone();
                let node = image_node.as_ref().filter(|_| asset.kind == Kind::Image)
                    .and_then(|id| target.nodes.iter_mut().find(|node| &node.id == id));
                let destination = if let Some(node) = node {
                    crate::concepts::append_reference_image(node, asset.id.clone());
                    node.title.clone()
                } else if image_node.is_some() {
                    format!("the {project_name} Library because the original image target is unavailable")
                } else {
                    project_name
                };
                target.assets.push(*asset);
                if self.save() {
                    self.notice = format!("Imported {name} into {destination}");
                }
            }
            (Target::Project { active }, file_tasks::Output::Project(project)) => {
                let keep_focus = self.p().id != active;
                let current = self.w.active;
                let name = project.name.clone();
                if let Err(error) = project_io::import(&mut self.w, *project) {
                    self.notice = error.to_string();
                    return;
                }
                if keep_focus {
                    self.w.active = current;
                } else {
                    self.reset_selection();
                }
                if self.save() {
                    self.notice = format!("Imported project {name}");
                }
            }
            (
                Target::Script {
                    project,
                    scene,
                    collection,
                },
                file_tasks::Output::Script(text),
            ) => {
                let paragraphs: Vec<_> = text
                    .split("\n\n")
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .collect();
                if paragraphs.len() > 1000 {
                    self.notice = "Import up to 1,000 script paragraphs at a time. Split this script into smaller files.".into();
                    return;
                }
                let Some(index) = self.w.projects.iter().position(|p| p.id == project) else {
                    self.notice =
                        "The original script project is no longer open; no shots were added."
                            .into();
                    return;
                };
                if scene
                    .as_ref()
                    .is_some_and(|id| !self.w.projects[index].scenes.iter().any(|s| &s.id == id))
                {
                    self.notice = "The original script scene changed; choose its destination again. No shots were added.".into();
                    return;
                }
                if paragraphs.is_empty() {
                    self.notice = "No shot paragraphs found in the script".into();
                    return;
                }
                let scene_id = scene.unwrap_or_else(|| {
                    let target = &mut self.w.projects[index];
                    let scene = Scene {
                        id: id(),
                        title: format!("Scene {}", target.scenes.len() + 1),
                        collection: if collection.is_empty() {
                            "Storyboard".into()
                        } else {
                            collection.clone()
                        },
                        ..Default::default()
                    };
                    let id = scene.id.clone();
                    target.scenes.push(scene);
                    id
                });
                let target = &mut self.w.projects[index];
                let mut selected = None;
                for paragraph in &paragraphs {
                    let shot = Shot {
                        id: id(),
                        scene: scene_id.clone(),
                        title: format!("Shot {:02}", target.shots.len() + 1),
                        description: (*paragraph).into(),
                        duration: 4.,
                        ..Default::default()
                    };
                    selected = Some(shot.id.clone());
                    target.shots.push(shot);
                }
                if index == self.w.active
                    && self.collection == collection
                    && self.selected_scene.as_ref().is_none_or(|s| s == &scene_id)
                {
                    self.selected_shot = selected;
                }
                if self.save() {
                    self.notice =
                        format!("Imported {} shots from script paragraphs", paragraphs.len());
                }
            }
            (Target::FilmCraft, file_tasks::Output::FilmCraftExported(path)) => {
                self.notice = format!("FilmCraft edit saved to {}", path.display());
                self.sequence_editor.filmcraft_result = Some(path);
            }
            (Target::Export, file_tasks::Output::Exported) => {
                self.notice = "Export complete".into()
            }
            (
                Target::Reference {
                    project,
                    shot,
                    node,
                    kind,
                    backend,
                },
                file_tasks::Output::Reference(path),
            ) => {
                if self.p().id == project
                    && self.generation_shot == shot
                    && self.generation_node == node
                    && self.kind == kind
                    && self.w.backend == backend
                {
                    self.reference = Some(path);
                    self.preparing = None;
                    self.prepared = None;
                    self.confirm = false;
                    self.notice =
                        "Reference image selected. Review the generation to attach it.".into();
                } else {
                    self.notice = "The generation context changed. Choose the reference again for the intended shot.".into();
                }
            }
            _ => {
                self.notice =
                    "File action returned a different result; no document change was applied."
                        .into()
            }
        }
    }

    pub(super) fn pick_reference(&mut self) {
        let target = Target::Reference {
            project: self.p().id.clone(),
            shot: self.generation_shot.clone(),
            node: self.generation_node.clone(),
            kind: self.kind.clone(),
            backend: self.w.backend,
        };
        self.begin_file_task(
            "Select reference",
            target,
            file_tasks::Request::PickReference,
        );
    }

    pub(super) fn export_original(&mut self, asset: &Asset) {
        self.begin_file_task(
            "Export original",
            Target::Export,
            file_tasks::Request::ExportOriginal {
                filename: asset.name.clone(),
                source: asset.path.clone().into(),
            },
        );
    }

    pub(super) fn export_edit_list(&mut self) {
        match serde_json::to_string_pretty(&self.visible_cut()) {
            Ok(contents) => self.begin_file_task(
                "Export edit list",
                Target::Export,
                file_tasks::Request::Export {
                    filename: "storyboard.json".into(),
                    contents,
                },
            ),
            Err(error) => self.notice = format!("Cannot export the edit list: {error}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (tempfile::TempDir, App) {
        let directory = tempfile::tempdir().unwrap();
        let store = store::Store::open(&directory.path().join("workspace.sqlite")).unwrap();
        let app = App::with_context(
            &egui::Context::default(),
            directory.path().into(),
            store,
            Workspace::default(),
        );
        (directory, app)
    }

    fn pending(app: &mut App, target: Target) {
        app.file_task = Some(Pending {
            id: "file-test".into(),
            label: "Import media",
            target,
        });
    }

    #[test]
    fn imported_variant_attaches_to_original_node_after_switching_concepts() {
        let (_directory, mut app) = fixture();
        let project = app.p().id.clone();
        let cog = app.pm().add_concept(ConceptKind::Prop);
        let crew = app.pm().add_concept(ConceptKind::Character);
        crate::concepts::append_reference_image(&mut app.pm().nodes[0], "primary".into());
        pending(
            &mut app,
            Target::Media {
                project,
                image_node: Some(cog.clone()),
            },
        );
        app.selected = Some(crew.clone());
        app.finish_file_task(
            "file-test",
            Ok(Some(file_tasks::Output::Media(Box::new(Asset {
                id: "cog-variant".into(),
                name: "Cog variation".into(),
                kind: Kind::Image,
                ..Default::default()
            })))),
        );
        let node = app.p().nodes.iter().find(|n| n.id == cog).unwrap();
        assert_eq!(node.reference_asset_ids(), ["primary", "cog-variant"]);
        assert_eq!(node.selected_image_id(), Some("primary"));
        assert_eq!(app.selected, Some(crew));
    }

    #[test]
    fn media_result_belongs_to_original_project_after_user_switches() {
        let (_directory, mut app) = fixture();
        let original = app.p().id.clone();
        pending(
            &mut app,
            Target::Media {
                project: original.clone(),
                image_node: None,
            },
        );
        app.w.projects.push(Project::new("Other"));
        app.w.active = 1;
        let asset = Asset {
            id: "imported".into(),
            name: "Imported".into(),
            ..Default::default()
        };
        app.finish_file_task(
            "file-test",
            Ok(Some(file_tasks::Output::Media(Box::new(asset)))),
        );
        assert_eq!(app.w.active, 1);
        assert_eq!(app.w.projects[0].assets.len(), 1);
        assert!(app.w.projects[1].assets.is_empty());
        assert!(app.file_task.is_none());
    }

    #[test]
    fn script_result_appends_to_captured_scene_without_replacing_concurrent_edits() {
        let (_directory, mut app) = fixture();
        let scene = app.add_scene();
        let original = app.p().id.clone();
        let collection = app.collection.clone();
        pending(
            &mut app,
            Target::Script {
                project: original,
                scene: Some(scene.clone()),
                collection,
            },
        );
        app.pm().notes = "Edited while picker is open".into();
        app.w.projects.push(Project::new("Other"));
        app.w.active = 1;
        app.finish_file_task(
            "file-test",
            Ok(Some(file_tasks::Output::Script(
                "First shot\n\nSecond shot".into(),
            ))),
        );
        assert_eq!(app.w.active, 1);
        assert_eq!(app.w.projects[0].shots.len(), 2);
        assert!(app.w.projects[0].shots.iter().all(|s| s.scene == scene));
        assert_eq!(app.w.projects[0].notes, "Edited while picker is open");
        assert!(app.w.projects[1].shots.is_empty());
    }

    #[test]
    fn cancelled_file_action_clears_pending_without_changing_document() {
        let (_directory, mut app) = fixture();
        let before = serde_json::to_value(&app.w).unwrap();
        pending(&mut app, Target::Export);
        app.finish_file_task("file-test", Ok(None));
        assert!(app.file_task.is_none());
        assert_eq!(serde_json::to_value(&app.w).unwrap(), before);
        assert!(app.notice.contains("cancelled"));
    }

    #[test]
    fn project_import_preserves_current_focus_after_a_project_switch() {
        let (_directory, mut app) = fixture();
        let original = app.p().id.clone();
        pending(&mut app, Target::Project { active: original });
        app.w.projects.push(Project::new("Other"));
        app.w.active = 1;
        app.finish_file_task(
            "file-test",
            Ok(Some(file_tasks::Output::Project(Box::new(Project::new(
                "Imported",
            ))))),
        );
        assert_eq!(app.w.projects.len(), 3);
        assert_eq!(app.w.active, 1);
        assert_eq!(app.w.projects[2].name, "Imported");
    }

    #[test]
    fn stale_reference_cannot_attach_to_different_generation_context() {
        let (_directory, mut app) = fixture();
        let original = app.p().id.clone();
        let backend = app.w.backend;
        pending(
            &mut app,
            Target::Reference {
                project: original,
                shot: Some("first".into()),
                node: None,
                kind: Kind::Image,
                backend,
            },
        );
        app.generation_shot = Some("second".into());
        app.finish_file_task(
            "file-test",
            Ok(Some(file_tasks::Output::Reference("different.png".into()))),
        );
        assert!(app.reference.is_none());
        assert!(app.file_task.is_none());
        assert!(app.notice.contains("changed"));
    }

    #[test]
    fn new_reference_invalidates_an_older_in_flight_preparation() {
        let (_directory, mut app) = fixture();
        let target = Target::Reference {
            project: app.p().id.clone(),
            shot: None,
            node: None,
            kind: app.kind.clone(),
            backend: app.w.backend,
        };
        pending(&mut app, target);
        app.preparing = Some("old-review".into());
        app.finish_file_task(
            "file-test",
            Ok(Some(file_tasks::Output::Reference("new.png".into()))),
        );
        assert!(app.preparing.is_none());
        let notice = app.notice.clone();
        app.tx
            .send(Event::GenerationPrepared(
                "old-review".into(),
                Box::new(Err("stale review".into())),
            ))
            .unwrap();
        app.events();
        assert_eq!(app.notice, notice);
        assert!(app.prepared.is_none());
    }

    #[test]
    fn a_panicking_picker_releases_file_actions_and_reports_failure() {
        let (_directory, mut app) = fixture();
        app.start_file_future("Test picker", Target::Export, async {
            panic!("Synthetic picker failure")
        });
        let deadline = Instant::now() + Duration::from_millis(500);
        while app.file_task.is_some() && Instant::now() < deadline {
            app.events();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(app.file_task.is_none());
        assert!(app.notice.contains("failed"));
    }
}
