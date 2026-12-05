use super::*;

impl App {
    pub(super) fn record_library_bindings(
        &mut self,
        project_id: &str,
        bindings: &[bfl::LibraryBinding],
    ) {
        if bindings.is_empty() {
            return;
        }
        if let Some(project) = self.w.projects.iter_mut().find(|p| p.id == project_id) {
            for binding in bindings {
                if let Some(node) = project
                    .nodes
                    .iter_mut()
                    .find(|n| n.id == binding.concept_id)
                {
                    node.bfl_library
                        .retain(|old| old.variant_asset_id != binding.variant_asset_id);
                    node.bfl_library.push(binding.clone());
                }
            }
        }
        self.save();
    }

    fn sync_selected_concept(&mut self, concept_id: &str) {
        self.sync_concept_in_project(&self.p().id.clone(), concept_id);
    }
    pub(super) fn sync_concept_in_project(&mut self, project_id: &str, concept_id: &str) {
        let Some(document) = self.w.projects.iter().find(|p| p.id == project_id) else {
            return;
        };
        let Some(node) = document.nodes.iter().find(|n| n.id == concept_id).cloned() else {
            return;
        };
        let mut inputs = match inputs::compile(
            document,
            None,
            None,
            &Kind::Image,
            "flux-3-1-image",
            &format!("@{}", mentions::concept_handle(&node)),
        ) {
            Ok(inputs) => inputs,
            Err(error) => {
                self.notice = error;
                return;
            }
        };
        let project = project_id.to_owned();
        let concept = concept_id.to_owned();
        if !self.busy.insert(format!("library:{project}:{concept}")) {
            return;
        }
        self.notice = "Syncing the selected concept image with the BFL library...".into();
        let root = self.root.clone();
        let tx = self.tx.clone();
        self.runtime.spawn(async move {
            let root_copy = root.clone();
            let frozen = tokio::task::spawn_blocking(move || {
                inputs::freeze_files(&root_copy, &mut inputs)?;
                Ok::<_, String>(inputs)
            })
            .await
            .map_err(|error| error.to_string())
            .and_then(|r| r);
            let result = match frozen {
                Ok(inputs) => (bfl::Bfl { root })
                    .sync_library(&inputs)
                    .await
                    .map_err(|e| e.to_string()),
                Err(error) => Err(error),
            };
            let _ = tx.send(Event::LibrarySynced(project, concept, result));
        });
    }

    pub(super) fn concept_library_controls(&mut self, ui: &mut egui::Ui, index: usize) {
        let Some(node) = self
            .p()
            .nodes
            .get(index)
            .filter(|n| n.concept_kind.is_some())
            .cloned()
        else {
            return;
        };
        ui.add_space(12.);
        ui.separator();
        ui.label(RichText::new("BFL Studio library").strong());
        let image = self
            .p()
            .selected_concept_variant(&node.id, None)
            .ok()
            .flatten()
            .cloned();
        let generated = image.as_ref().is_some_and(|a| {
            a.backend == Backend::BflStudio && a.origin == bfl::BASE && a.remote_asset_id.is_some()
        });
        if node.concept_kind == Some(ConceptKind::Character) && !generated {
            ui.checkbox(
                &mut self.pm().nodes[index].reference_consent,
                "This is an AI-generated character or I have permission to use their likeness.",
            );
        }
        if let Some(image) = &image {
            if let Some(binding) = node
                .bfl_library
                .iter()
                .find(|b| b.variant_asset_id == image.id)
            {
                if binding.status == "synced" {
                    ui.label(format!(
                        "Published as @{} / revision {}",
                        binding.handle.as_deref().unwrap_or("unavailable"),
                        binding.revision.unwrap_or(0)
                    ));
                    ui.label(
                        RichText::new(
                            "Last confirmed publication. Checked again before generation.",
                        )
                        .small(),
                    );
                } else {
                    ui.colored_label(
                        Color32::from_rgb(231, 166, 155),
                        binding
                            .message
                            .as_deref()
                            .unwrap_or("Sync is not confirmed."),
                    );
                }
            } else {
                ui.label("Selected image has not been published from Storycraft yet.");
            }
        }
        let busy = self
            .busy
            .contains(&format!("library:{}:{}", self.p().id, node.id));
        if ui
            .add_enabled(
                image.is_some() && !busy,
                egui::Button::new(if busy {
                    "Syncing library..."
                } else {
                    "Sync selected image to BFL"
                }),
            )
            .clicked()
        {
            self.sync_selected_concept(&node.id);
        }
        ui.label(RichText::new("Uploads missing image bytes and publishes the selected variant as an Element. Generate also checks synchronization.").small());
    }
}
