use super::*;

impl App {
    pub(super) fn generation_review(&mut self, ctx: &egui::Context) {
        if !self.confirm || self.ui.settings_open {
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.confirm = false;
            self.prepared = None;
            return;
        }
        let Some(prepared) = self.prepared.clone() else {
            self.confirm = false;
            return;
        };
        let request = &prepared.request;
        let mut action = None;
        egui::Window::new("Review generation")
            .collapsible(false).resizable(true).default_width(520.)
            .max_height((ctx.screen_rect().height()-36.).max(240.))
            .show(ctx, |ui| {
                ui.label(format!("One generation / {} / {}", prepared.backend.label(), request.model));
                ui.label(&prepared.base);
                if let Some(options)=&request.character_sheet {
                    ui.label(format!("Character Sheet / {} / {} / one selected source",options.preset,options.mode));
                    if let Some(revision)=&request.pricing_revision {ui.label(format!("Reviewed pricing revision: {revision}"));}
                }
                ui.label(format!("{} / {} / {}{}", request.kind.label(), request.aspect_ratio, request.resolution,
                    if request.kind == Kind::Video { format!(" / {}s",request.seconds) } else { String::new() }));
                if let Some(shot)=prepared.shot.as_ref().and_then(|id|self.p().shots.iter().find(|s|&s.id==id)) {
                    ui.label(format!("Shot: {}", shot.title));
                }
                if let Some(node)=prepared.node.as_ref().and_then(|id|self.p().nodes.iter().find(|node|&node.id==id)) {ui.label(format!("Stage: {}",node.title));}
                egui::ScrollArea::vertical().max_height((ctx.screen_rect().height()-280.).clamp(120.,420.)).show(ui, |ui| {
                    if let Some(frame)=&prepared.inputs.first_frame {
                        ui.separator();
                        ui.label(RichText::new("Exact first frame").strong());
                        ui.add(egui::Image::from_uri(format!("file://{}",frame.path.display())).max_size(Vec2::new(300.,170.)));
                        ui.label("This image pins the opening frame; it does not carry the preceding motion.");
                    }
                    for frame in &prepared.inputs.timed_keyframes {
                        ui.separator();
                        ui.label(RichText::new(format!("Exact keyframe at {:.2}s",frame.seconds)).strong());
                        ui.add(egui::Image::from_uri(format!("file://{}",frame.image.path.display())).max_size(Vec2::new(300.,170.)));
                    }
                    if !prepared.inputs.references.is_empty() {
                        ui.separator(); ui.label(RichText::new("Attached references").strong());
                        for (i,reference) in prepared.inputs.references.iter().enumerate() {
                            ui.horizontal(|ui| {
                                if reference.kind == Kind::Image {
                                    ui.add(egui::Image::from_uri(format!("file://{}",reference.path.display())).fit_to_exact_size(Vec2::new(64.,48.)));
                                }
                                ui.vertical(|ui| {
                                    ui.label(format!("{}. @{} / {} / {}", i+1, reference.name, reference.kind.label(), reference.role));
                                    if reference.kind != Kind::Image {
                                        if let Some(asset) = self.p().assets.iter().find(|asset| asset.id == reference.asset_id) {
                                            ui.label(&asset.name);
                                        }
                                        if let Some(hash) = &reference.sha256 {
                                            ui.label(RichText::new(hash).monospace().small());
                                        }
                                    }
                                });
                            });
                        }
                        ui.label("The request includes these references in this order.");
                    }
                    if request.reference.is_some() { ui.label("One local Easel reference image attached."); }
                    if request.anchor_asset_id.is_some() { ui.label("One BFL Studio library anchor attached as an appearance reference."); }
                    if prepared.inputs.references.is_empty() && prepared.inputs.first_frame.is_none() && request.reference.is_none() && request.anchor_asset_id.is_none() {
                        ui.label("No references attached.");
                    }
                    for note in &prepared.inputs.notes { ui.label(note); }
                    for binding in &prepared.inputs.library_bindings {
                        if binding.element_id.is_some() {ui.label(format!("BFL concept: @{} / revision {} / {}",binding.handle.as_deref().unwrap_or("unconfirmed"),binding.revision.unwrap_or(0),binding.status));}
                        else {ui.label(format!("BFL image: {} / {}",binding.asset_title.as_deref().unwrap_or("Selected reference"),binding.status));}
                    }
                    ui.separator();
                    ui.collapsing("Authored prompt", |ui| { ui.label(&prepared.inputs.authored_prompt); });
                    ui.collapsing("Full prompt sent to the model", |ui| { ui.label(&request.prompt); });
                    if request.kind == Kind::Audio { ui.collapsing("Lyrics", |ui| {ui.label(&request.lyrics);}); }
                });
                ui.separator();
                ui.label(if prepared.backend==Backend::BflStudio {"These inputs are frozen. The connected MCP agent uploads and attaches the exact selected media before generating."}else{"These inputs are frozen for this submission. Review again after changing them."});
                ui.horizontal(|ui| {
                    if ui.button(if prepared.backend==Backend::BflStudio {"Queue for MCP agent"}else{"Submit once"}).clicked() { action=Some(true); }
                    if ui.button("Cancel").clicked() { action=Some(false); }
                });
            });
        if let Some(submit) = action {
            self.confirm = false;
            if submit {
                self.submit();
            } else {
                self.prepared = None;
            }
        }
    }
}
