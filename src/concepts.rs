use super::*;

fn set_reference_order(node: &mut Node, ids: Vec<String>) {
    let mut ordered = Vec::new();
    for id in ids {
        if !ordered.contains(&id) {
            ordered.push(id);
        }
    }
    node.asset = ordered.first().cloned();
    node.reference_assets = ordered.into_iter().skip(1).collect();
    if node
        .selected_variant
        .as_ref()
        .is_some_and(|id| !node.reference_asset_ids().contains(&id.as_str()))
    {
        node.selected_variant = node.asset.clone();
    }
}

pub(super) fn append_reference_image(node: &mut Node, image: String) {
    let mut ids: Vec<_> = node
        .reference_asset_ids()
        .into_iter()
        .map(str::to_owned)
        .collect();
    ids.push(image);
    set_reference_order(node, ids);
}

#[derive(Clone, Copy, Default, PartialEq)]
enum ConceptTab {
    #[default]
    Details,
    Variants,
    Workflow,
}

#[derive(Clone, Default)]
struct Combination {
    name: String,
    search: String,
    inputs: Vec<String>,
}

fn create_combination(
    project: &mut Project,
    source: &Node,
    draft: &Combination,
) -> Result<(String, String), String> {
    let name = draft.name.trim();
    if name.is_empty() || draft.inputs.is_empty() {
        return Err("Name the combination and select another concept.".into());
    }
    let inputs = std::iter::once(&source.id).chain(&draft.inputs);
    for id in inputs.clone() {
        if project.selected_concept_variant(id, None)?.is_none() {
            return Err("Choose an image variant for each source concept first.".into());
        }
    }
    let category = project.concept_category_id(source).to_owned();
    let output = project.add_concept_in_category(&category)?;
    project.nodes.last_mut().unwrap().title = name.into();
    project.create_concept_graph(&output, ConceptWorkflow::Blank)?;
    let generator = project.add_design_node(&output, DesignRole::Generator, "Combine concepts")?;
    let stage = project.nodes.last_mut().unwrap();
    stage.x = 370.;
    stage.y = 240.;
    for id in inputs {
        if !project.connect(id, &generator) {
            return Err("Could not connect the selected concepts.".into());
        }
    }
    if !project.connect(&generator, &output) {
        return Err("Could not connect the combination output.".into());
    }
    Ok((output, generator))
}

fn move_binding(
    edges: &mut [(String, String)],
    concept: &str,
    shot_node: &str,
    up: bool,
    concepts: &[String],
) -> bool {
    let indices: Vec<_> = edges
        .iter()
        .enumerate()
        .filter(|(_, (from, to))| to == shot_node && concepts.contains(from))
        .map(|(i, _)| i)
        .collect();
    let Some(position) = indices.iter().position(|&i| edges[i].0 == concept) else {
        return false;
    };
    let neighbor = if up {
        position.checked_sub(1)
    } else {
        position.checked_add(1).filter(|&i| i < indices.len())
    };
    let Some(neighbor) = neighbor else {
        return false;
    };
    edges.swap(indices[position], indices[neighbor]);
    true
}

fn field(ui: &mut egui::Ui, label: &str) {
    ui.add_space(8.);
    ui.label(
        RichText::new(label)
            .size(13.)
            .color(Color32::from_gray(175)),
    );
}

fn sheet_layout_name(preset: &str) -> &str {
    match preset {
        "front-back" => "Front and back",
        "ref4" => "Four views",
        "turnaround5" => "Five-view turnaround",
        "face-sheet" => "Face sheet",
        "expressions" => "Expressions",
        "hero" => "Hero",
        "video-pack" => "Video pack",
        "two-row" => "Two rows",
        _ => preset,
    }
}

impl App {
    fn bind_selected_canvas_concept(
        &mut self,
        concept_id: &str,
        shot_id: &str,
    ) -> Result<(), String> {
        let variant = self
            .p()
            .selected_concept_variant(concept_id, None)?
            .map(|a| a.id.clone())
            .ok_or("Generate or import an output image before binding this concept")?;
        self.pm()
            .bind_concept_variant(concept_id, shot_id, &variant)
    }
    pub(super) fn review_canvas_generator(&mut self, node_id: &str) {
        if self.preparing.is_some() {
            self.notice =
                "Checking and syncing reference images. Wait for the generation review.".into();
            return;
        }
        let Some(node) = self
            .p()
            .nodes
            .iter()
            .find(|n| n.id == node_id && n.design_role == Some(DesignRole::Generator))
            .cloned()
        else {
            return;
        };
        if node.generator_task != Some(GeneratorTask::CharacterSheet)
            && node.prompt.trim().is_empty()
        {
            self.notice = "Describe the image this generator should create.".into();
            return;
        }
        if self
            .p()
            .jobs
            .iter()
            .any(|j| j.node.as_deref() == Some(node_id) && !j.terminal())
        {
            self.notice="This generator already has a running request. Review its status before submitting another.".into();
            return;
        }
        let generation = Generation {
            model: self.w.backend.default_model(&Kind::Image).into(),
            resolution: "2k".into(),
            ..Default::default()
        };
        let variants = self
            .design
            .generator_variants
            .get(node_id)
            .cloned()
            .unwrap_or_default();
        self.prepare_generation(
            node.prompt,
            Kind::Image,
            generation,
            None,
            Some(node.id.clone()),
        );
        self.generation_variants = variants;
        self.selected = Some(node.id);
        self.page = Page::Canvas;
        self.show_inspector = Some(true);
        self.review_generation();
    }
    fn design_stage_inspector(&mut self, ui: &mut egui::Ui, index: usize) {
        let node = self.p().nodes[index].clone();
        let role = node.design_role.unwrap();
        ui.label(RichText::new(role.label()).strong().size(16.));
        let mut title = node.title.clone();
        let mut prompt = node.prompt.clone();
        field(ui, "Name");
        let mut changed = ui
            .add(interface::line_edit(&mut title).desired_width(f32::INFINITY))
            .changed();
        let mut task = node.generator_task.unwrap_or(GeneratorTask::Image);
        if role == DesignRole::Generator {
            let image_tool = if self.w.backend == Backend::BflStudio {
                "FLUX 3.1 Image"
            } else {
                "Easel image"
            };
            field(ui, "Production tool");
            egui::ComboBox::from_id_salt(("generator_task", &node.id))
                .width(ui.available_width())
                .selected_text(if task == GeneratorTask::CharacterSheet {
                    "BFL Character Sheet"
                } else {
                    image_tool
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut task, GeneratorTask::Image, image_tool);
                    ui.selectable_value(
                        &mut task,
                        GeneratorTask::CharacterSheet,
                        "BFL Character Sheet",
                    );
                });
        }
        let sheet = role == DesignRole::Generator && task == GeneratorTask::CharacterSheet;
        let mut sheet_options = node.character_sheet_options.clone().unwrap_or_default();
        let before_options = sheet_options.clone();
        if sheet {
            field(ui, "Sheet layout");
            egui::ComboBox::from_id_salt(("sheet_preset", &node.id))
                .width(ui.available_width())
                .selected_text(sheet_layout_name(&sheet_options.preset))
                .show_ui(ui, |ui| {
                    for preset in crate::character_sheet::PRESETS {
                        ui.selectable_value(
                            &mut sheet_options.preset,
                            preset.into(),
                            sheet_layout_name(preset),
                        );
                    }
                });
            ui.horizontal(|ui| {
                ui.label("Mode");
                ui.selectable_value(&mut sheet_options.mode, "fast".into(), "Fast");
                ui.selectable_value(&mut sheet_options.mode, "quality".into(), "Quality");
            });
            if sheet_options.preset != "front-back" && sheet_options.preset != before_options.preset
            {
                sheet_options.headless = false;
            }
            ui.add_enabled(
                sheet_options.preset == "front-back",
                egui::Checkbox::new(&mut sheet_options.headless, "Headless body views"),
            );
            field(ui, "Additional instructions (optional)");
            ui.add(
                interface::text_area(&mut sheet_options.instruction)
                    .desired_rows(3)
                    .desired_width(f32::INFINITY)
                    .hint_text("Preserve the selected identity, outfit and materials"),
            );
            if let Err(error) = sheet_options.clone().validate() {
                ui.colored_label(Color32::from_rgb(231, 166, 155), error);
            }
        }
        if !sheet {
            field(
                ui,
                if role == DesignRole::Generator {
                    "Image prompt"
                } else {
                    "Instructions"
                },
            );
            if role == DesignRole::Generator {
                let before = prompt.clone();
                let previous = self.generation_variants.clone();
                self.generation_variants = self
                    .design
                    .generator_variants
                    .get(&node.id)
                    .cloned()
                    .unwrap_or_default();
                self.concept_prompt_editor(
                    ui,
                    &mut prompt,
                    None,
                    egui::Id::new(("design_generator_prompt", &node.id)),
                );
                self.design
                    .generator_variants
                    .insert(node.id.clone(), self.generation_variants.clone());
                self.generation_variants = previous;
                changed |= prompt != before;
            } else {
                changed |= ui
                    .add(
                        interface::text_area(&mut prompt)
                            .desired_rows(6)
                            .desired_width(f32::INFINITY)
                            .hint_text(if role == DesignRole::Generator {
                                "Describe this stage's output image"
                            } else {
                                "Optional instructions for connected generators"
                            }),
                    )
                    .changed();
            }
        }
        if changed
            || task != node.generator_task.unwrap_or(GeneratorTask::Image)
            || sheet_options != before_options
        {
            self.checkpoint();
            let target = &mut self.pm().nodes[index];
            target.title = title;
            target.prompt = prompt;
            if role == DesignRole::Generator {
                target.generator_task = Some(task);
                if sheet {
                    target.character_sheet_options = Some(sheet_options.clone());
                }
            }
        }
        if role == DesignRole::Generator {
            let sheet_ready = if sheet {
                field(ui, "Selected source image");
                match crate::character_sheet::compile(
                    self.p(),
                    &node.id,
                    None,
                    &sheet_options.instruction,
                ) {
                    Ok(inputs) => {
                        let source = &inputs.references[0];
                        ui.add(
                            egui::Image::from_uri(format!("file://{}", source.path.display()))
                                .max_size(Vec2::new(ui.available_width(), 150.)),
                        );
                        if let Some(asset) = self
                            .p()
                            .assets
                            .iter()
                            .find(|asset| asset.id == source.asset_id)
                        {
                            ui.label(&asset.name);
                        }
                        ui.label(
                            RichText::new(
                                "One composed image supplies identity, clothing and accessories.",
                            )
                            .small()
                            .color(Color32::from_gray(170)),
                        );
                        true
                    }
                    Err(error) => {
                        ui.colored_label(Color32::from_rgb(231, 166, 155), error);
                        false
                    }
                }
            } else {
                true
            };
            field(ui, "Connected inputs");
            self.workflow_inputs(ui, &node);
            match self
                .p()
                .upstream_reference_nodes(&node.id)
                .map(|nodes| nodes.into_iter().cloned().collect::<Vec<_>>())
            {
                Ok(inputs) => {
                    if inputs.is_empty() {
                        ui.label("Connect references, style or a prompt input, or write a standalone image prompt.");
                    }
                    for input in inputs {
                        ui.horizontal_wrapped(|ui| {
                            if ui.button(&input.title).clicked() {
                                if input.concept_kind.is_some() {
                                    self.open_concept_editor(&input.id);
                                } else {
                                    self.selected = Some(input.id.clone());
                                }
                                self.selected_edge = None;
                            }
                            ui.label(
                                RichText::new(
                                    input
                                        .design_role
                                        .map(|r| r.label())
                                        .unwrap_or("Concept output"),
                                )
                                .small(),
                            );
                            if ui.small_button("Unlink").clicked() {
                                self.checkpoint();
                                self.pm().disconnect(&input.id, &node.id);
                            }
                        });
                    }
                }
                Err(error) => {
                    ui.colored_label(Color32::from_rgb(231, 166, 155), error);
                }
            }
            ui.add_space(10.);
            if ui
                .add_enabled(
                    if sheet {
                        sheet_ready
                            && self.w.backend == Backend::BflStudio
                            && sheet_options.clone().validate().is_ok()
                    } else {
                        !self.p().nodes[index].prompt.trim().is_empty()
                    },
                    egui::Button::new(if sheet {
                        "Create character sheet..."
                    } else {
                        "Generate image..."
                    })
                    .min_size(Vec2::new(ui.available_width(), 34.)),
                )
                .clicked()
            {
                self.review_canvas_generator(&node.id);
            }
            if sheet && self.w.backend != Backend::BflStudio {
                ui.label("Choose BFL Studio in Settings to create a character sheet.");
            }
            ui.label(RichText::new("Opens the existing generation review. Connecting stages never generates automatically.").small().color(Color32::from_gray(170)));
            self.concept_images(ui, index);
        } else if matches!(role, DesignRole::References | DesignRole::Style) {
            self.concept_images(ui, index);
        }
    }
    fn workflow_inputs(&mut self, ui: &mut egui::Ui, target: &Node) {
        let choices: Vec<_> = self
            .p()
            .nodes
            .iter()
            .filter(|n| canvas::compatible_nodes(self.p(), &n.id, target))
            .map(|n| {
                (
                    n.id.clone(),
                    n.title.clone(),
                    self.p()
                        .edges
                        .iter()
                        .any(|(from, to)| from == &n.id && to == &target.id),
                )
            })
            .collect();
        ui.menu_button(
            if target.concept_kind.is_some() {
                "Output generators"
            } else {
                "Edit inputs"
            },
            |ui| {
                if choices.is_empty() {
                    ui.weak("No compatible stages");
                }
                egui::ScrollArea::vertical()
                    .max_height(250.)
                    .show(ui, |ui| {
                        for (id, name, connected) in choices {
                            if ui.selectable_label(connected, name).clicked() {
                                self.checkpoint();
                                if connected {
                                    self.pm().disconnect(&id, &target.id);
                                } else if !self.pm().connect(&id, &target.id) {
                                    self.notice = "This connection would create a cycle.".into();
                                }
                                ui.close_menu();
                            }
                        }
                    });
            },
        );
    }

    fn concept_workflow(&mut self, ui: &mut egui::Ui, node: &Node) {
        if node.design_role != Some(DesignRole::Output) {
            if ui.button("Set up workflow").clicked() {
                self.checkpoint();
                if let Err(e) = self.pm().ensure_concept_graph(&node.id) {
                    self.notice = e;
                }
            }
            return;
        }
        let stages: Vec<_> = self
            .p()
            .nodes
            .iter()
            .filter(|n| n.graph_scope.as_ref() == Some(&node.id))
            .map(|n| (n.id.clone(), n.title.clone()))
            .collect();
        for (id, title) in stages {
            if ui.button(title).clicked() {
                self.selected = Some(id);
            }
        }
        ui.horizontal_wrapped(|ui| {
            ui.menu_button("Add stage", |ui| {
                for role in [
                    DesignRole::Generator,
                    DesignRole::References,
                    DesignRole::Prompt,
                    DesignRole::Style,
                ] {
                    if ui.button(role.label()).clicked() {
                        self.checkpoint();
                        match self.pm().add_design_node(&node.id, role, role.label()) {
                            Ok(key) => self.selected = Some(key),
                            Err(e) => self.notice = e,
                        }
                        ui.close_menu();
                    }
                }
            });
            self.workflow_inputs(ui, node);
            if ui.button("Save category workflow").clicked() {
                self.checkpoint();
                match self.pm().save_concept_workflow(&node.id) {
                    Ok(()) => self.notice = "Category workflow saved.".into(),
                    Err(e) => self.notice = e,
                }
            }
        });
    }

    pub(super) fn set_concept_default_from_library(&mut self, concept_id: &str, asset_id: &str) -> Result<(), String> {
        if !self.p().assets.iter().any(|asset| asset.id == asset_id && asset.kind == Kind::Image) {
            return Err("Choose an image from the Library.".into());
        }
        let index = self.p().nodes.iter().position(|node| node.id == concept_id && node.concept_kind.is_some())
            .ok_or("That concept is no longer available.")?;
        let current = &self.p().nodes[index];
        let handle = mentions::concept_handle(current);
        let mut references = current.reference_asset_ids().into_iter().map(str::to_owned).collect::<Vec<_>>();
        if !references.iter().any(|id| id == asset_id) {
            references.push(asset_id.into());
        }
        self.checkpoint();
        let concept = &mut self.pm().nodes[index];
        set_reference_order(concept, references);
        concept.selected_variant = Some(asset_id.into());
        if !self.save() {
            return Err(self.notice.clone());
        }
        self.notice = format!("Updated the default for @{handle}. Pinned variants are unchanged.");
        Ok(())
    }

    fn prepare_concept_image_variation(&mut self, concept_id: &str, source_id: &str) -> Result<(), String> {
        let concept = self.p().nodes.iter().find(|node| node.id == concept_id && node.concept_kind.is_some())
            .ok_or("That concept no longer exists.")?;
        if !concept.reference_asset_ids().contains(&source_id) ||
            !self.p().assets.iter().any(|asset| asset.id == source_id
                && asset.kind == Kind::Image && std::path::Path::new(&asset.path).is_file())
        {
            return Err("Select an available image variant before making a new one.".into());
        }
        let handle = mentions::concept_handle(concept);
        if !mentions::valid_handle(&handle) || mentions::referenced(self.p(), &format!("@{handle}")).is_err() {
            return Err("Give this concept a unique reference handle first.".into());
        }
        let prompt = format!("A variation of @{handle}.");
        let generation = Generation {
            model: self.w.backend.default_model(&Kind::Image).into(),
            resolution: "2k".into(),
            ..Default::default()
        };
        // The existing compiler resolves this exact take. Unbound output lands in
        // the Library, so neither the concept's active image nor its graph changes.
        self.prepare_generation(prompt, Kind::Image, generation, None, None);
        self.generation_variants.insert(concept_id.into(), source_id.into());
        self.notice = "Variation draft. Describe what you want to change, or keep it open-ended.".into();
        Ok(())
    }

    fn concept_image_actions(&mut self, ui: &mut egui::Ui, concept: &Node) {
        let Some(asset) = concept.selected_image_id().and_then(|id|
            self.p().assets.iter().find(|asset| asset.id == id && asset.kind == Kind::Image))
            .cloned() else { return };
        let width = ui.available_width().min(340.);
        if interface::reference_preview(ui, &asset.path, Vec2::new(width, (width * 0.56).min(172.)))
            .interact(egui::Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("View selected image at full size")
            .clicked()
        {
            self.open_output(&asset.path);
        }
        ui.horizontal_wrapped(|ui| {
            if interface::control_button(ui, "Generate similar…").clicked() {
                if let Err(error) = self.prepare_concept_image_variation(&concept.id, &asset.id) {
                    self.notice = error;
                }
            }
            if interface::control_button(ui, "Copy rewrite brief").clicked() {
                let handle = mentions::concept_handle(concept);
                let authored = asset.generation_operation_id.as_ref().and_then(|operation|
                    self.p().jobs.iter().find(|job| &job.submission_id == operation))
                    .and_then(|job| job.input_snapshot.as_ref()).map(|i| i.authored_prompt.as_str())
                    .filter(|text| !text.trim().is_empty()).unwrap_or("");
                ui.ctx().copy_text(format!(
                    "Rewrite an editable FLUX image prompt using the selected image for @{handle} as reference. Preserve recognizable identity and any details I have not asked to change. Describe the visible change clearly. Return only a proposed prompt with @{handle} intact. Do not generate or modify the project.

Requested change: [describe the change]

Original authored prompt (if available):
{authored}"
                ));
                self.notice = "Copied a rewrite brief. Paste it into your agent, add the change you want, then review the proposed prompt.".into();
            }
        });
        ui.add_space(8.);
    }

    pub(super) fn concept_inspector(&mut self, ui: &mut egui::Ui, index: usize) {
        let Some(node) = self.p().nodes.get(index).cloned() else {
            return;
        };
        ui.push_id(&node.id, |ui| {
            if let Some(shot_id) = node.shot_id.as_deref() {
                self.canvas_shot_inspector(ui, &node.id, shot_id);
            } else if matches!(node.design_role,Some(DesignRole::Generator|DesignRole::References|DesignRole::Prompt|DesignRole::Style)) {
                if let Some(owner) = node.graph_scope.as_deref() {
                    if ui.button("Back to concept").clicked() { self.open_concept_editor(owner); }
                }
                self.design_stage_inspector(ui,index);
            } else if node.concept_kind.is_some() {
                self.concept_output_inspector(ui, index, &node);
            }
            ui.add_space(18.);
            ui.separator();
            ui.add_space(8.);
            if ui.button("Remove from canvas").on_hover_text("Removes this node and its bindings. Removing a concept also removes its production graph; library assets and generation history are kept.").clicked() {
                self.checkpoint();
                self.pm().remove_node(&node.id);
                self.selected = node.graph_scope.clone();
                self.selected_edge = None;
                self.link_from = None;
            }
        });
    }

    fn concept_output_inspector(&mut self, ui: &mut egui::Ui, index: usize, node: &Node) {
        ui.heading(&node.title);
        let tab_id = ui.make_persistent_id(("concept-tab", &self.p().id));
        let mut tab = ui
            .data(|data| data.get_temp::<ConceptTab>(tab_id))
            .unwrap_or_default();
        let mut added = false;
        ui.horizontal_wrapped(|ui| {
            added = self.add_image_menu(ui, node, "Add variant");
            self.combine_concept_menu(ui, node);
        });
        ui.horizontal_wrapped(|ui| {
            let variants = format!(
                "Variants ({})",
                self.p().nodes[index].reference_asset_ids().len()
            );
            for (value, label) in [
                (ConceptTab::Details, "Details"),
                (ConceptTab::Variants, variants.as_str()),
                (ConceptTab::Workflow, "Workflow"),
            ] {
                if interface::control_chip(ui, label, tab == value).clicked() {
                    tab = value;
                }
            }
        });
        if added {
            tab = ConceptTab::Variants;
        }
        ui.data_mut(|data| data.insert_temp(tab_id, tab));
        ui.separator();
        match tab {
            ConceptTab::Details => {
                self.concept_image_actions(ui, node);
                self.concept_fields(ui, index);
                ui.collapsing("Relationships", |ui| {
                    self.concept_relationships(ui, &node.id)
                });
                ui.collapsing("Shot bindings", |ui| self.concept_shots(ui, index));
                self.concept_audio_tools(ui, &node.id);
            }
            ConceptTab::Variants => {
                if let Some(image) = node.selected_image_id() {
                    if interface::control_button(ui, "Generate similar…").clicked() {
                        if let Err(error) = self.prepare_concept_image_variation(&node.id, image) {
                            self.notice = error;
                        }
                    }
                }
                self.concept_images(ui, index);
                self.concept_library_controls(ui, index);
            }
            ConceptTab::Workflow => {
                self.concept_workflow(ui, node);
                self.concept_source_history(ui, index);
            }
        }
    }

    fn combine_concept_menu(&mut self, ui: &mut egui::Ui, node: &Node) {
        let id = ui.make_persistent_id(("combine-concepts", &self.p().id));
        let has_image = self
            .p()
            .selected_concept_variant(&node.id, None)
            .ok()
            .flatten()
            .is_some();
        ui.add_enabled_ui(has_image, |ui| {
            ui.menu_button("Combine concepts", |ui| {
                ui.set_width(274.);
                let mut draft = ui
                    .data(|data| data.get_temp::<Combination>(id))
                    .unwrap_or_else(|| Combination {
                        name: format!("{} combination", node.title),
                        ..Default::default()
                    });
                ui.label("New concept name");
                ui.add(interface::line_edit(&mut draft.name).desired_width(f32::INFINITY));
                ui.label(format!("First reference · {}", node.title));
                ui.add(
                    interface::line_edit(&mut draft.search)
                        .hint_text("Find another concept")
                        .desired_width(f32::INFINITY),
                );
                let search = draft.search.to_lowercase();
                egui::ScrollArea::vertical()
                    .max_height(166.)
                    .show(ui, |ui| {
                        let mut found = false;
                        for source in &self.p().nodes {
                            if source.id == node.id || source.concept_kind.is_none() {
                                continue;
                            }
                            let handle = mentions::concept_handle(source);
                            if !draft.inputs.contains(&source.id)
                                && !source.title.to_lowercase().contains(&search)
                                && !handle.to_lowercase().contains(&search)
                            {
                                continue;
                            }
                            found = true;
                            let ready = self
                                .p()
                                .selected_concept_variant(&source.id, None)
                                .ok()
                                .flatten()
                                .is_some();
                            let selected = draft.inputs.contains(&source.id);
                            let response = ui.add_enabled(
                                ready || selected,
                                egui::Button::new(&source.title).selected(selected).wrap(),
                            );
                            if response
                                .on_disabled_hover_text("This concept needs an image variant.")
                                .clicked()
                            {
                                if selected {
                                    draft.inputs.retain(|id| id != &source.id);
                                } else {
                                    draft.inputs.push(source.id.clone());
                                }
                            }
                        }
                        if !found {
                            ui.weak("No matching concepts.");
                        }
                    });
                if ui
                    .add_enabled(
                        !draft.name.trim().is_empty() && !draft.inputs.is_empty(),
                        interface::primary_button("Create combination"),
                    )
                    .clicked()
                {
                    let mut project = self.p().clone();
                    match create_combination(&mut project, node, &draft) {
                        Ok((output, generator)) => {
                            self.checkpoint();
                            *self.pm() = project;
                            self.ui.story.graph = false;
                            self.open_concept_editor(&output);
                            self.selected = Some(generator);
                            self.save();
                            ui.data_mut(|data| data.remove::<Combination>(id));
                            ui.close_menu();
                            return;
                        }
                        Err(error) => self.notice = error,
                    }
                }
                ui.data_mut(|data| data.insert_temp(id, draft));
            });
        })
        .response
        .on_disabled_hover_text("Add an image variant before combining this concept.");
    }

    fn concept_fields(&mut self, ui: &mut egui::Ui, index: usize) {
        let node = self.p().nodes[index].clone();
        let mut title = node.title.clone();
        let mut category = self.p().concept_category_id(&node).to_string();
        let mut handle = node.reference_name.clone();
        let mut description = node.prompt.clone();
        field(ui, "Name");
        let mut changed = ui
            .add(interface::line_edit(&mut title).desired_width(f32::INFINITY))
            .changed();
        field(ui, "Category");
        egui::ComboBox::from_id_salt("concept_category")
            .width(ui.available_width())
            .selected_text(self.p().concept_category_name(&node))
            .show_ui(ui, |ui| {
                for kind in self.p().concept_categories() {
                    changed |= ui
                        .selectable_value(&mut category, kind.id, kind.name)
                        .changed();
                }
            });
        field(ui, "Reference name");
        changed |= ui
            .add(
                interface::line_edit(&mut handle)
                    .hint_text("klaus-front")
                    .desired_width(f32::INFINITY),
            )
            .changed();
        ui.label(
            RichText::new("A short name for this concept in shot inputs.")
                .size(12.)
                .color(Color32::from_gray(165)),
        );
        field(ui, "Description");
        changed |= ui
            .add(
                interface::text_area(&mut description)
                    .desired_rows(5)
                    .hint_text("Appearance, costume, materials or visual direction")
                    .desired_width(f32::INFINITY),
            )
            .changed();
        if changed {
            let kind = self
                .p()
                .concept_categories()
                .into_iter()
                .find(|c| c.id == category)
                .map(|c| c.kind)
                .unwrap_or(node.concept_kind.unwrap());
            self.checkpoint();
            let target = &mut self.pm().nodes[index];
            target.title = title;
            target.concept_kind = Some(kind);
            target.concept_category = category;
            target.reference_name = handle;
            target.prompt = description;
        }
    }

    fn concept_images(&mut self, ui: &mut egui::Ui, index: usize) {
        let node = self.p().nodes[index].clone();
        let mut ids: Vec<String> = node
            .reference_asset_ids()
            .into_iter()
            .map(str::to_owned)
            .collect();
        let variants =
            node.concept_kind.is_some() || node.design_role == Some(DesignRole::Generator);
        field(
            ui,
            &format!(
                "{} / {}",
                if variants {
                    "Output variants"
                } else {
                    "Reference images"
                },
                ids.len()
            ),
        );
        ui.label(
            RichText::new(if variants {
                "Choose the image that this output supplies. Shot overrides keep their own choice."
            } else {
                "These images are supplied together, in this explicit order."
            })
            .size(12.)
            .color(Color32::from_gray(165)),
        );
        if ids.is_empty() {
            ui.add_space(6.);
            ui.label(if variants {
                "Generate an output in the workflow, or choose an existing library image."
            } else {
                "Add images or instructions. Empty reference groups are optional."
            });
        }
        let mut order = None;
        for (position, id) in ids.iter().enumerate() {
            ui.add_space(8.);
            let asset = self.p().assets.iter().find(|a| &a.id == id).cloned();
            let width = ui.available_width().min(340.);
            let size = Vec2::new(width, (width * 0.56).min(172.));
            if let Some(asset) = asset.as_ref().filter(|a| a.kind == Kind::Image) {
                interface::reference_preview(ui, &asset.path, size);
            }
            ui.vertical(|ui| {
                ui.add(
                    egui::Label::new(
                        RichText::new(
                            asset
                                .as_ref()
                                .map(|a| a.name.as_str())
                                .unwrap_or("Missing image"),
                        )
                        .strong(),
                    )
                    .truncate(),
                );
                ui.label(
                    RichText::new(format!(
                        "{} / {}",
                        position + 1,
                        if variants && node.selected_image_id() == Some(id.as_str()) {
                            "Selected output"
                        } else if variants {
                            "Variant"
                        } else if position == 0 {
                            "Primary"
                        } else {
                            "Additional"
                        }
                    ))
                    .size(12.)
                    .color(Color32::from_gray(170)),
                );
            });
            ui.horizontal_wrapped(|ui| {
                if variants
                    && ui
                        .add_enabled(
                            node.selected_image_id() != Some(id.as_str()),
                            egui::Button::new(if node.selected_image_id() == Some(id.as_str()) {
                                "Selected"
                            } else {
                                "Use variant"
                            }),
                        )
                        .clicked()
                {
                    self.checkpoint();
                    self.pm().nodes[index].selected_variant = Some(id.clone());
                }
                ui.menu_button("Image actions", |ui| {
                    if ui
                        .add_enabled(position > 0, egui::Button::new("Up"))
                        .on_hover_text("Move image earlier")
                        .clicked()
                    {
                        order = Some((position, Some(position - 1)));
                        ui.close_menu();
                    }
                    if ui
                        .add_enabled(position + 1 < ids.len(), egui::Button::new("Down"))
                        .on_hover_text("Move image later")
                        .clicked()
                    {
                        order = Some((position, Some(position + 1)));
                        ui.close_menu();
                    }
                    if ui
                        .button("Remove")
                        .on_hover_text("Remove from this concept; keep the library asset")
                        .clicked()
                    {
                        order = Some((position, None));
                        ui.close_menu();
                    }
                });
            });
        }
        if let Some((from, to)) = order {
            if let Some(to) = to {
                ids.swap(from, to);
            } else {
                ids.remove(from);
            }
            self.checkpoint();
            set_reference_order(&mut self.pm().nodes[index], ids.clone());
        }
        if let Err(error) = self.p().reference_assets_for_node(&node.id) {
            ui.add_space(6.);
            ui.colored_label(Color32::from_rgb(231, 166, 155), error);
        }
        if node.concept_kind.is_none() {
            ui.add_space(8.);
            self.add_image_menu(ui, &node, "Add image");
        }
    }

    fn add_image_menu(&mut self, ui: &mut egui::Ui, node: &Node, label: &str) -> bool {
        let mut added = false;
        ui.menu_button(label, |ui| {
            ui.set_width(274.);
            if interface::control_button(ui, "Import image…").clicked() {
                self.import_image_for_node(&node.id);
                added = true;
                ui.close_menu();
            }
            ui.separator();
            let search_id = ui.make_persistent_id(("variant-search", &self.p().id, &node.id));
            let mut search = ui
                .data(|data| data.get_temp::<String>(search_id))
                .unwrap_or_default();
            if ui
                .add(
                    interface::line_edit(&mut search)
                        .hint_text("Find a Library image")
                        .desired_width(f32::INFINITY),
                )
                .changed()
            {
                ui.data_mut(|data| data.insert_temp(search_id, search.clone()));
            }
            let search = search.to_lowercase();
            let existing = node.reference_asset_ids();
            let images: Vec<_> = self
                .p()
                .assets
                .iter()
                .rev()
                .filter(|a| {
                    a.kind == Kind::Image
                        && !existing.contains(&a.id.as_str())
                        && a.name.to_lowercase().contains(&search)
                })
                .map(|a| (a.id.clone(), a.name.clone()))
                .collect();
            if images.is_empty() {
                ui.weak("No matching Library images.");
            }
            egui::ScrollArea::vertical()
                .max_height(210.)
                .show(ui, |ui| {
                    for (image, name) in images {
                        if ui.add(egui::Button::new(name).wrap()).clicked() {
                            if let Some(index) = self.p().nodes.iter().position(|n| n.id == node.id)
                            {
                                self.checkpoint();
                                append_reference_image(&mut self.pm().nodes[index], image);
                                self.save();
                                added = true;
                            }
                            ui.close_menu();
                        }
                    }
                });
        });
        added
    }

    fn concept_shots(&mut self, ui: &mut egui::Ui, index: usize) {
        let concept = self.p().nodes[index].clone();
        let bindings: Vec<_> = self
            .p()
            .edges
            .iter()
            .filter(|(from, _)| from == &concept.id)
            .filter_map(|(_, to)| {
                let target = self.p().nodes.iter().find(|n| &n.id == to)?;
                let shot = self
                    .p()
                    .shots
                    .iter()
                    .find(|s| Some(&s.id) == target.shot_id.as_ref())?;
                Some((target.id.clone(), shot.clone()))
            })
            .collect();
        field(
            ui,
            &format!(
                "Used by {} shot{}",
                bindings.len(),
                if bindings.len() == 1 { "" } else { "s" }
            ),
        );
        if bindings.is_empty() {
            ui.label("Bind this concept to a shot, or drag its output to a shot input.");
        }
        let mut remove = None;
        for (target, shot) in &bindings {
            ui.add_space(6.);
            ui.add(egui::Label::new(RichText::new(&shot.title).strong()).wrap());
            ui.label(
                RichText::new(self.p().scene_title(&shot.scene))
                    .size(12.)
                    .color(Color32::from_gray(170)),
            );
            ui.horizontal(|ui| {
                if ui.button("Inspect shot").clicked() {
                    self.selected = Some(target.clone());
                    self.selected_edge = None;
                    self.design.view = design_library::DesignView::Project;
                    self.design.fit_requested = true;
                }
                if ui.button("Unbind").clicked() {
                    remove = Some(target.clone());
                }
            });
        }
        if let Some(target) = remove {
            self.checkpoint();
            self.pm().disconnect(&concept.id, &target);
        }
        ui.add_space(8.);
        ui.menu_button("Bind to shot", |ui| {
            if self.p().shots.is_empty() {
                ui.label("Create a storyboard shot first.");
            }
            egui::ScrollArea::vertical()
                .max_height(260.)
                .show(ui, |ui| {
                    for shot in self.p().shots.clone() {
                        let bound = bindings.iter().any(|(_, s)| s.id == shot.id);
                        let label =
                            format!("{} / {}", shot.title, self.p().scene_title(&shot.scene));
                        if ui
                            .add_enabled(!bound, egui::Button::new(label).wrap())
                            .clicked()
                        {
                            self.checkpoint();
                            match self.bind_selected_canvas_concept(&concept.id, &shot.id) {
                                Ok(()) => {
                                    self.notice = format!(
                                        "Bound {} to {}. No generation submitted.",
                                        concept.title, shot.title
                                    )
                                }
                                Err(error) => self.notice = error,
                            }
                            ui.close_menu();
                        }
                    }
                });
        });
        ui.add_space(10.);
        ui.label(
            RichText::new(
                "Concept edits affect every shot using it. Binding does not submit generation.",
            )
            .size(12.)
            .color(Color32::from_gray(165)),
        );
    }

    fn canvas_shot_inspector(&mut self, ui: &mut egui::Ui, graph_id: &str, shot_id: &str) {
        let Some(shot) = self.p().shots.iter().find(|s| s.id == shot_id).cloned() else {
            ui.colored_label(Color32::from_rgb(231, 166, 155), "This storyboard shot no longer exists. Remove its canvas node or restore the shot.");
            return;
        };
        ui.add(egui::Label::new(RichText::new(&shot.title).strong().size(16.)).wrap());
        ui.label(
            RichText::new(format!(
                "{} / {:.2}s",
                self.p().scene_title(&shot.scene),
                shot.duration
            ))
            .size(12.)
            .color(Color32::from_gray(175)),
        );
        ui.add_space(8.);
        if ui.button("Open shot in storyboard").clicked() {
            self.selected_shot = Some(shot.id.clone());
            self.selected_scene = Some(shot.scene.clone());
            if let Some(scene) = self.p().scenes.iter().find(|s| s.id == shot.scene) {
                self.collection = scene.collection.clone();
            }
            self.ui.storyboard_view = interface::StoryboardView::Generations;
            self.page = Page::Storyboard;
            self.show_inspector = Some(true);
        }
        field(ui, "Concept inputs");
        let concepts: Vec<_> = self
            .p()
            .concepts_for_shot(shot_id)
            .into_iter()
            .cloned()
            .collect();
        if concepts.is_empty() {
            ui.label("Connect a character, prop, location, style or moodboard to this shot.");
        }
        let mut remove = None;
        let mut movement = None;
        for (position, concept) in concepts.iter().enumerate() {
            ui.add_space(8.);
            ui.add(
                egui::Label::new(
                    RichText::new(format!("{}. {}", position + 1, concept.title)).strong(),
                )
                .wrap(),
            );
            ui.label(
                RichText::new(format!(
                    "{} / {} images",
                    self.p().concept_category_name(concept),
                    concept.reference_asset_ids().len()
                ))
                .size(12.)
                .color(Color32::from_gray(170)),
            );
            let current = self
                .p()
                .selected_concept_variant(&concept.id, Some(shot_id))
                .ok()
                .flatten()
                .cloned();
            if let Some(image) = current.as_ref() {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::Image::from_uri(format!("file://{}", image.path))
                            .fit_to_exact_size(Vec2::new(62., 46.)),
                    );
                    ui.add(egui::Label::new(RichText::new(&image.name).small()).wrap());
                });
            }
            ui.menu_button("Image variant", |ui| {
                for asset in self
                    .p()
                    .reference_assets_for_node(&concept.id)
                    .unwrap_or_default()
                    .into_iter()
                    .cloned()
                    .collect::<Vec<_>>()
                {
                    if ui
                        .selectable_label(
                            current.as_ref().is_some_and(|a| a.id == asset.id),
                            &asset.name,
                        )
                        .clicked()
                    {
                        self.checkpoint();
                        if let Err(error) =
                            self.pm()
                                .bind_concept_variant(&concept.id, shot_id, &asset.id)
                        {
                            self.notice = error;
                        }
                        ui.close_menu();
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                if ui.button("Edit concept").clicked() {
                    self.open_concept_editor(&concept.id);
                }
                if ui
                    .add_enabled(position > 0, egui::Button::new("Up"))
                    .clicked()
                {
                    movement = Some((concept.id.clone(), true));
                }
                if ui
                    .add_enabled(position + 1 < concepts.len(), egui::Button::new("Down"))
                    .clicked()
                {
                    movement = Some((concept.id.clone(), false));
                }
                if ui.button("Unbind").clicked() {
                    remove = Some(concept.id.clone());
                }
            });
            if let Err(error) = self.p().reference_assets_for_node(&concept.id) {
                ui.colored_label(Color32::from_rgb(231, 166, 155), error);
            }
        }
        if let Some((concept, up)) = movement {
            let ids: Vec<_> = concepts.iter().map(|n| n.id.clone()).collect();
            self.checkpoint();
            move_binding(&mut self.pm().edges, &concept, graph_id, up, &ids);
        }
        if let Some(concept) = remove {
            self.checkpoint();
            self.pm().disconnect(&concept, graph_id);
        }
        ui.add_space(8.);
        ui.menu_button("Add concept input", |ui| {
            let available: Vec<_> = self
                .p()
                .nodes
                .iter()
                .filter(|n| n.concept_kind.is_some())
                .cloned()
                .collect();
            if available.is_empty() {
                ui.label("Use Add concept on the canvas first.");
            }
            egui::ScrollArea::vertical()
                .max_height(260.)
                .show(ui, |ui| {
                    for concept in available {
                        let bound = concepts.iter().any(|n| n.id == concept.id);
                        if ui
                            .add_enabled(!bound, egui::Button::new(&concept.title).wrap())
                            .clicked()
                        {
                            self.checkpoint();
                            if let Err(error) =
                                self.bind_selected_canvas_concept(&concept.id, shot_id)
                            {
                                self.notice = error;
                            }
                            ui.close_menu();
                        }
                    }
                });
        });
        ui.add_space(12.);
        ui.label(
            RichText::new(
                "Input order follows this list. Review generation settings on the storyboard shot.",
            )
            .size(12.)
            .color(Color32::from_gray(165)),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combining_cog_and_crew_keeps_original_variants_and_links_selected_images() {
        let mut project = Project::new("Klaus");
        let cog = project.add_concept(ConceptKind::Prop);
        let crew = project.add_concept(ConceptKind::Character);
        for (node, image) in [(&cog, "ship"), (&crew, "crew")] {
            project.assets.push(Asset {
                id: image.into(),
                kind: Kind::Image,
                ..Default::default()
            });
            let concept = project.nodes.iter_mut().find(|n| &n.id == node).unwrap();
            append_reference_image(concept, image.into());
        }
        let source = project.nodes[0].clone();
        let (output, generator) = create_combination(
            &mut project,
            &source,
            &Combination {
                name: "Crewed cog".into(),
                inputs: vec![crew.clone()],
                ..Default::default()
            },
        )
        .unwrap();
        let inputs = project.upstream_reference_nodes(&generator).unwrap();
        assert_eq!(
            inputs.iter().map(|n| n.id.as_str()).collect::<Vec<_>>(),
            [cog.as_str(), crew.as_str()]
        );
        assert_eq!(inputs[0].selected_image_id(), Some("ship"));
        assert_eq!(inputs[1].selected_image_id(), Some("crew"));
        assert_eq!(
            project.upstream_reference_nodes(&output).unwrap()[0].id,
            generator
        );
        assert_eq!(
            project
                .selected_concept_variant(&output, None)
                .unwrap()
                .map(|a| &a.id),
            None
        );
        assert_eq!(project.nodes[0].reference_asset_ids(), ["ship"]);
        assert!(project.jobs.is_empty());
        project.validate_canvas().unwrap();
    }

    #[test]
    fn removing_primary_promotes_next_image_without_losing_order() {
        let mut project = Project::new("References");
        project.add_concept(ConceptKind::Character);
        let node = &mut project.nodes[0];
        node.asset = Some("front".into());
        node.reference_assets = vec!["profile".into(), "detail".into()];
        set_reference_order(node, vec!["profile".into(), "detail".into()]);
        assert_eq!(node.asset.as_deref(), Some("profile"));
        assert_eq!(node.reference_assets, vec!["detail"]);
        set_reference_order(
            node,
            vec!["detail".into(), "detail".into(), "profile".into()],
        );
        assert_eq!(node.reference_asset_ids(), vec!["detail", "profile"]);
        set_reference_order(node, vec![]);
        assert!(node.asset.is_none());
        assert!(node.reference_assets.is_empty());
    }
    #[test]
    fn moving_a_binding_preserves_other_shots_and_organizational_edges() {
        let mut edges = vec![
            ("klaus".into(), "shot-a".into()),
            ("note".into(), "shot-a".into()),
            ("harbor".into(), "shot-a".into()),
            ("klaus".into(), "shot-b".into()),
        ];
        let concepts = vec!["klaus".into(), "harbor".into()];
        assert!(move_binding(
            &mut edges, "harbor", "shot-a", true, &concepts
        ));
        assert_eq!(
            edges,
            vec![
                ("harbor".into(), "shot-a".into()),
                ("note".into(), "shot-a".into()),
                ("klaus".into(), "shot-a".into()),
                ("klaus".into(), "shot-b".into())
            ]
        );
        assert!(!move_binding(
            &mut edges, "harbor", "shot-a", true, &concepts
        ));
        assert!(!move_binding(
            &mut edges, "missing", "shot-a", false, &concepts
        ));
    }
}


#[cfg(test)]
mod variation_tests {
    use super::*;

    #[test]
    fn library_change_updates_the_default_without_rebinding_pinned_takes() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let store = store::Store::open(&dir.path().join("workspace.sqlite")).unwrap();
        let mut app = App::with_context(&ctx, dir.path().into(), store, Workspace::default());
        let concept = app.pm().add_concept(ConceptKind::Character);
        for id in ["original", "new"] {
            app.pm().assets.push(Asset { id: id.into(), kind: Kind::Image, ..Default::default() });
        }
        app.set_concept_default_from_library(&concept, "original").unwrap();
        app.add_shot();
        let shot = app.selected_shot.clone().unwrap();
        app.pm().bind_concept_variant(&concept, &shot, "original").unwrap();
        app.generation_variants.insert(concept.clone(), "original".into());
        app.set_concept_default_from_library(&concept, "new").unwrap();
        assert_eq!(app.p().selected_concept_variant(&concept, None).unwrap().unwrap().id, "new");
        assert_eq!(app.p().selected_concept_variant(&concept, Some(&shot)).unwrap().unwrap().id, "original");
        assert_eq!(app.generation_variants[&concept], "original");
        assert_eq!(app.p().nodes.iter().filter(|node| node.concept_kind.is_some()).count(), 1);
        assert_eq!(app.p().assets.len(), 2);
    }

    #[test]
    fn variation_draft_uses_the_exact_image_without_changing_the_concept() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let store = store::Store::open(&dir.path().join("workspace.sqlite")).unwrap();
        let mut app = App::with_context(&ctx, dir.path().into(), store, Workspace::default());
        app.w.backend = Backend::BflStudio;
        let concept = app.pm().add_concept(ConceptKind::Character);
        for id in ["original", "other"] {
            let file = dir.path().join(id);
            std::fs::write(&file, b"image fixture").unwrap();
            app.pm().assets.push(Asset {
                id: id.into(), path: file.to_string_lossy().into_owned(),
                kind: Kind::Image, ..Default::default()
            });
        }
        let node = app.pm().nodes.iter_mut().find(|node| node.id == concept).unwrap();
        node.asset = Some("original".into());
        node.reference_assets = vec!["other".into()];
        node.selected_variant = Some("original".into());
        let handle = mentions::concept_handle(node);
        app.prepare_concept_image_variation(&concept, "other").unwrap();
        assert_eq!(app.prompt, format!("A variation of @{handle}."));
        app.prompt = format!("Give @{handle} a blue coat.");
        let input = inputs::compile_with_options(app.p(), None, None, &app.kind, &app.model,
            &app.prompt, inputs::CompileOptions { variants: &app.generation_variants, camera: None }).unwrap();
        assert_eq!(input.authored_prompt, format!("Give @{handle} a blue coat."));
        assert!(input.effective_prompt.contains("a blue coat"));
        assert!(!input.effective_prompt.contains("framing and light"));
        assert_eq!(input.references.len(), 1);
        assert_eq!(input.references[0].asset_id, "other");
        assert_eq!(app.p().nodes.iter().find(|node| node.id == concept).unwrap().selected_image_id(), Some("original"));
        assert!(app.generation_node.is_none());
        assert!(app.p().jobs.is_empty());
    }
}
