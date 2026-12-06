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

    pub(super) fn concept_library_controls(&mut self, ui: &mut egui::Ui, index: usize) {
        let Some(node) = self
            .p()
            .nodes
            .get(index)
            .filter(|n| n.concept_kind.is_some())
        else {
            return;
        };
        ui.add_space(12.);
        ui.separator();
        ui.label(RichText::new("Studio MCP reference").strong());
        match self
            .p()
            .selected_concept_variant(&node.id, None)
            .ok()
            .flatten()
        {
            Some(image) => {
                ui.label(format!("Selected: {}", image.name));
                ui.small("The agent attaches this exact image variant to the Studio request and uploads it when needed.");
            }
            None => {
                ui.label("Select or generate an image variant before using this concept.");
            }
        }
        ui.small(
            "A prompt mention alone does not attach an image. No browser connection is required.",
        );
    }
}
