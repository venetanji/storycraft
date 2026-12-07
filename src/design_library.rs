use super::*;

#[derive(Clone, Default, PartialEq)]
pub(super) enum DesignView {
    #[default]
    Library,
    Project,
    Concept(String),
}

pub(super) struct DesignState {
    pub view: DesignView,
    pub category: String,
    pub fit_requested: bool,
    pub generator_variants:
        std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>>,
    search: String,
    category_name: String,
    category_kind: ConceptKind,
    import_review: bool,
    import_mapping: std::collections::BTreeMap<String, String>,
}

impl Default for DesignState {
    fn default() -> Self {
        Self {
            view: DesignView::Library,
            category: "characters".into(),
            fit_requested: false,
            generator_variants: Default::default(),
            search: String::new(),
            category_name: String::new(),
            category_kind: ConceptKind::Prop,
            import_review: false,
            import_mapping: Default::default(),
        }
    }
}

impl DesignState {
    pub fn active_scope(&self) -> Option<&str> {
        if let DesignView::Concept(id) = &self.view {
            Some(id)
        } else {
            None
        }
    }
}

impl App {
    pub(super) fn design_library(&mut self, ui: &mut egui::Ui) {
        if let Some((project, concept)) = self.ui.story.record.clone() {
            if project == self.p().id {
                self.concept_record(ui, &concept);
                return;
            }
            self.ui.story.record = None;
        }
        ui.horizontal_wrapped(|ui| {
            ui.heading("Concepts");
            ui.add_space(8.);
            ui.selectable_value(&mut self.ui.story.graph, false, "List");
            ui.selectable_value(&mut self.ui.story.graph, true, "Story canvas");
        });
        if self.ui.story.graph {
            self.story_graph(ui);
            return;
        }
        ui.separator();
        ui.add_space(8.);
        let categories = self.p().concept_categories();
        if !categories.iter().any(|c| c.id == self.design.category) {
            self.design.category = "characters".into();
        }
        ui.horizontal_wrapped(|ui| {
            for category in &categories {
                let count = self
                    .p()
                    .nodes
                    .iter()
                    .filter(|n| {
                        n.concept_kind.is_some() && self.p().concept_category_id(n) == category.id
                    })
                    .count();
                ui.selectable_value(
                    &mut self.design.category,
                    category.id.clone(),
                    format!("{}  {count}", category.name),
                );
            }
        });
        ui.add_space(8.);
        let category = categories
            .iter()
            .find(|c| c.id == self.design.category)
            .cloned()
            .unwrap();
        ui.horizontal_wrapped(|ui| {
            ui.menu_button("New concept", |ui| {
                for (workflow, label) in [
                    (ConceptWorkflow::Blank, "Blank canvas"),
                    (ConceptWorkflow::Simple, "Simple generator"),
                    (ConceptWorkflow::CharacterSheet, "Character sheet"),
                    (ConceptWorkflow::CategoryDefault, "Saved category workflow"),
                ] {
                    if ui
                        .add_enabled(
                            workflow != ConceptWorkflow::CharacterSheet
                                || category.kind == ConceptKind::Character,
                            egui::Button::new(label),
                        )
                        .clicked()
                    {
                        self.checkpoint();
                        match self.pm().add_concept_in_category(&category.id) {
                            Ok(id) => match self.pm().create_concept_graph(&id, workflow) {
                                Ok(()) => self.open_concept_graph(&id),
                                Err(error) => self.notice = error,
                            },
                            Err(error) => self.notice = error,
                        }
                        ui.close_menu();
                    }
                }
                ui.separator();
                ui.menu_button("From saved prompt", |ui| {
                    let prompts = self
                        .p()
                        .prompts
                        .iter()
                        .filter(|p| crate::concept_import::eligible(self.p(), p))
                        .cloned()
                        .collect::<Vec<_>>();
                    if prompts.is_empty() {
                        ui.label("No saved prompts in this project.");
                    }
                    egui::ScrollArea::vertical()
                        .max_height(280.)
                        .show(ui, |ui| {
                            for prompt in prompts {
                                if ui
                                    .add(
                                        egui::Button::new(format!(
                                            "{} / {}",
                                            prompt.title, prompt.category
                                        ))
                                        .wrap(),
                                    )
                                    .clicked()
                                {
                                    self.checkpoint();
                                    if let Ok(id) = self.pm().add_concept_in_category(&category.id)
                                    {
                                        if let Some(node) =
                                            self.pm().nodes.iter_mut().find(|n| n.id == id)
                                        {
                                            node.title = prompt.title.clone();
                                            node.source_prompt_ids = vec![prompt.id.clone()];
                                        }
                                        if let Err(error) = self
                                            .pm()
                                            .create_concept_graph(&id, ConceptWorkflow::Simple)
                                        {
                                            self.notice = error;
                                        }
                                        self.open_concept_graph(&id);
                                        let generator = self
                                            .p()
                                            .nodes
                                            .iter()
                                            .find(|n| {
                                                n.graph_scope.as_deref() == Some(id.as_str())
                                                    && n.design_role == Some(DesignRole::Generator)
                                            })
                                            .map(|n| n.id.clone());
                                        if let Some(key) = generator {
                                            self.pm()
                                                .nodes
                                                .iter_mut()
                                                .find(|n| n.id == key)
                                                .unwrap()
                                                .prompt = prompt.text;
                                            self.selected = Some(key);
                                        }
                                    }
                                    ui.close_menu();
                                }
                            }
                        });
                });
            });
            ui.menu_button("Manage", |ui| {
                if ui
                    .button("Import saved concepts")
                    .on_hover_text("Review saved prompts and category mappings before import")
                    .clicked()
                {
                    self.design.import_mapping = crate::concept_import::default_mapping(self.p());
                    self.design.import_review = true;
                    ui.close_menu();
                }
                if ui
                    .button("Project graph")
                    .on_hover_text("Open the preserved global graph and concept-to-shot bindings")
                    .clicked()
                {
                    self.design.view = DesignView::Project;
                    self.selected = None;
                    self.selected_edge = None;
                    self.design.fit_requested = true;
                    ui.close_menu();
                }
                ui.menu_button("Categories", |ui| {
                    ui.label("New category");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.design.category_name)
                            .hint_text("Category name"),
                    );
                    egui::ComboBox::from_id_salt("new_category_role")
                        .selected_text(self.design.category_kind.label())
                        .show_ui(ui, |ui| {
                            for kind in ConceptKind::ALL {
                                ui.selectable_value(
                                    &mut self.design.category_kind,
                                    kind,
                                    kind.label(),
                                );
                            }
                        });
                    ui.label(
                        RichText::new("The role guides generation; the category name is yours.")
                            .small(),
                    );
                    if ui
                        .add_enabled(
                            !self.design.category_name.trim().is_empty(),
                            egui::Button::new("Add category"),
                        )
                        .clicked()
                    {
                        let definition = DesignCategory {
                            id: id(),
                            name: self.design.category_name.trim().into(),
                            kind: self.design.category_kind,
                            workflow: None,
                        };
                        self.checkpoint();
                        match self.pm().upsert_design_category(definition.clone()) {
                            Ok(()) => {
                                self.design.category = definition.id;
                                self.design.category_name.clear();
                            }
                            Err(error) => self.notice = error,
                        }
                        ui.close_menu();
                    }
                    ui.separator();
                    ui.label("Rename current category");
                    let rename_id = egui::Id::new(("category_rename", &category.id));
                    let mut name = ui.ctx().data_mut(|d| {
                        d.get_temp::<String>(rename_id)
                            .unwrap_or_else(|| category.name.clone())
                    });
                    ui.text_edit_singleline(&mut name);
                    ui.ctx()
                        .data_mut(|d| d.insert_temp(rename_id, name.clone()));
                    if ui
                        .add_enabled(
                            !name.trim().is_empty() && name != category.name,
                            egui::Button::new("Rename category"),
                        )
                        .clicked()
                    {
                        let mut definition = category.clone();
                        definition.name = name.trim().into();
                        self.checkpoint();
                        if let Err(error) = self.pm().upsert_design_category(definition) {
                            self.notice = error;
                        }
                        ui.close_menu();
                    }
                });
            });
        });
        if self.design.import_review {
            self.saved_concept_import_review(ui);
        }
        ui.add_space(10.);
        ui.add(
            egui::TextEdit::singleline(&mut self.design.search)
                .hint_text("Search concepts")
                .desired_width(ui.available_width().min(360.)),
        );
        ui.add_space(14.);
        let concepts: Vec<_> = self
            .p()
            .nodes
            .iter()
            .filter(|n| {
                n.concept_kind.is_some()
                    && self.p().concept_category_id(n) == self.design.category
                    && n.title
                        .to_lowercase()
                        .contains(&self.design.search.to_lowercase())
            })
            .cloned()
            .collect();
        egui::ScrollArea::vertical()
            .id_salt("design_concept_library")
            .show(ui, |ui| {
                if concepts.is_empty() {
                    ui.heading(if self.design.search.is_empty() {
                        format!("No concepts in {}", category.name)
                    } else {
                        "No matching concepts".into()
                    });
                    return;
                }
                let (columns, width) = interface::gallery_columns(ui.available_width(), 314.);
                for row in concepts.chunks(columns) {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 16.;
                        for concept in row {
                            let card = interface::media_card().show(ui, |ui| {
                                ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                                    let inner = (width - 16.).max(1.);
                                    ui.set_width(inner);
                                    let size = Vec2::new(inner, inner * 0.62);
                                    if let Ok(Some(asset)) =
                                        self.p().selected_concept_variant(&concept.id, None)
                                    {
                                        interface::reference_preview(ui, &asset.path, size);
                                    } else {
                                        let (rect, _) =
                                            ui.allocate_exact_size(size, egui::Sense::hover());
                                        ui.painter().rect_filled(rect, 4., interface::FIELD);
                                        ui.painter().text(
                                            rect.center(),
                                            egui::Align2::CENTER_CENTER,
                                            "No selected image",
                                            egui::FontId::proportional(13.),
                                            interface::MUTED,
                                        );
                                    }
                                    ui.add(
                                        egui::Label::new(RichText::new(&concept.title).strong())
                                            .truncate(),
                                    );
                                    let count = concept.reference_asset_ids().len();
                                    let noun = if count == 1 { "variant" } else { "variants" };
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(format!(
                                                "@{}  ·  {count} {noun}",
                                                crate::mentions::concept_handle(concept)
                                            ))
                                            .small()
                                            .color(interface::MUTED),
                                        )
                                        .truncate(),
                                    );
                                });
                            });
                            let response = ui
                                .interact(
                                    card.response.rect,
                                    ui.id().with(("concept_card", &concept.id)),
                                    egui::Sense::click(),
                                )
                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                            response.widget_info(|| {
                                egui::WidgetInfo::labeled(
                                    egui::WidgetType::Button,
                                    ui.is_enabled(),
                                    format!("Open {}", concept.title),
                                )
                            });
                            if response.has_focus() || response.hovered() {
                                ui.painter().rect_stroke(
                                    response.rect,
                                    7.,
                                    Stroke::new(1.5_f32, interface::BLUE),
                                    egui::StrokeKind::Inside,
                                );
                            }
                            if response.clicked() {
                                self.ui.story.record =
                                    Some((self.p().id.clone(), concept.id.clone()));
                            }
                        }
                    });
                }
            });
    }
    pub(super) fn open_concept_graph(&mut self, concept_id: &str) {
        let initialized = self
            .p()
            .nodes
            .iter()
            .any(|n| n.id == concept_id && n.design_role == Some(DesignRole::Output));
        if !initialized {
            self.checkpoint();
        }
        match self.pm().ensure_concept_graph(concept_id) {
            Ok(()) => {
                self.design.view = DesignView::Concept(concept_id.into());
                self.selected = Some(concept_id.into());
                self.selected_edge = None;
                self.link_from = None;
                self.pan = Vec2::new(20., 20.);
                self.zoom = 0.65;
                self.page = Page::Canvas;
                self.show_inspector = Some(true);
                self.design.fit_requested = true;
            }
            Err(error) => self.notice = error,
        }
    }
    fn saved_concept_import_review(&mut self, ui: &mut egui::Ui) {
        ui.add_space(12.);
        egui::Frame::new().fill(Color32::from_gray(24)).corner_radius(10).inner_margin(12).show(ui,|ui| {
            ui.heading("Import saved concepts");
            ui.label("Map saved image prompts to concept categories. Matching titles in one category become one concept with all saved source versions.");
            ui.add_space(8.);
            let categories=self.p().concept_categories();
            for (source,count) in crate::concept_import::source_categories(self.p()) {
                let mut target=self.design.import_mapping.get(&source).cloned().unwrap_or_default();
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!("{source} / {count} image prompts"));
                    egui::ComboBox::from_id_salt(("concept_import_category",&source)).selected_text(categories.iter().find(|c|c.id==target).map(|c|c.name.as_str()).unwrap_or("Skip")).show_ui(ui,|ui|{ui.selectable_value(&mut target,String::new(),"Skip");for category in &categories {ui.selectable_value(&mut target,category.id.clone(),&category.name);}});
                });
                self.design.import_mapping.insert(source,target);
            }
            match crate::concept_import::plan(self.p(),&self.design.import_mapping) {
                Ok(preview)=> {
                    ui.add_space(8.);ui.label(RichText::new(format!("{} image prompts / {} grouped concepts",preview.source_count,preview.groups.len())).strong());
                    ui.label(format!("{} shot or anchor prompts and {} other non-image prompts stay in the prompt library.",preview.excluded_shot_count,preview.excluded_other_count));
                    if preview.unmapped_count>0 {ui.label(format!("{} unmapped image prompts will be skipped.",preview.unmapped_count));}
                    ui.collapsing("Review grouped concepts",|ui| {egui::ScrollArea::vertical().max_height(200.).show(ui,|ui| {for group in &preview.groups {let category=categories.iter().find(|c|c.id==group.category_id).map(|c|c.name.as_str()).unwrap_or("Unknown category");ui.label(format!("{} / {} / {} saved versions",group.title,category,group.source_prompt_ids.len()));}});});
                    ui.add_space(8.);
                    ui.horizontal_wrapped(|ui| {
                        if ui.add_enabled(!preview.groups.is_empty(),egui::Button::new("Apply import")).clicked() {
                            let mapping=self.design.import_mapping.clone();self.checkpoint();
                            match self.pm().import_saved_concepts(&mapping) {
                                Ok(report)=>{self.design.import_review=false;self.notice=format!("Created {} concepts; updated {} histories; {} already present. {} source image prompts retained. No media generated.",report.created,report.updated,report.existing,report.source_count);self.save();}
                                Err(error)=>self.notice=error,
                            }
                        }
                        if ui.button("Cancel").clicked(){self.design.import_review=false;}
                    });
                }
                Err(error)=>{ui.colored_label(Color32::from_rgb(231,166,155),error);if ui.button("Cancel").clicked(){self.design.import_review=false;}}
            }
        });
    }
}
