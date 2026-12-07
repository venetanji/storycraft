//! A request-scoped editor. Closing it invalidates an in-flight freeze; only the
//! explicit action for that frozen request may submit a job.
use super::*;
impl App {
    pub(super) fn regen_matches(&self) -> bool {
        self.ui.regen.as_ref().is_some_and(|(p, s)| {
            p == &self.p().id
                && self.selected_shot.as_ref() == Some(s)
                && self.page == Page::Storyboard
                && !self.ui.settings_open
        })
    }
    pub(super) fn close_regen(&mut self) {
        if self.ui.regen.take().is_some() {
            self.show_inspector = Some(false);
            self.generation_shot = None;
            self.generation_node = None;
            self.preparing = None;
            self.prepared = None;
            self.confirm = false;
            self.ui.submit_draft = None;
            self.generation_variants.clear();
        }
    }
    pub(super) fn regeneration_drawer(&mut self, ctx: &egui::Context) {
        let Some((_, shot_id)) = self.ui.regen.clone() else {
            return;
        };
        let Some(shot) = self.p().shots.iter().find(|s| s.id == shot_id).cloned() else {
            self.close_regen();
            return;
        };
        let width = ctx.available_rect().width();
        let narrow = ctx.screen_rect().width() < 900.;
        egui::SidePanel::right("regenerate_draft")
            .exact_width(if narrow { width } else { width.min(400.) })
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.heading("Regenerate shot");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .button("Close")
                            .on_hover_text("Discard unsubmitted changes")
                            .clicked()
                        {
                            self.close_regen();
                        }
                    });
                });
                if self.ui.regen.is_none() {
                    return;
                }
                ui.small(&shot.title);
                ui.separator();
                let pending = self.preparing.is_some();
                let mut valid = false;
                egui::ScrollArea::vertical()
                    .max_height((ui.available_height() - 84.).max(48.))
                    .show(ui, |ui| {
                        ui.add_enabled_ui(!pending, |ui| {
                            ui.strong("Prompt");
                            ui.small("Type @ to choose a concept and its image.");
                            let mut text = std::mem::take(&mut self.prompt);
                            self.concept_prompt_editor(
                                ui,
                                &mut text,
                                None,
                                ui.make_persistent_id(("draft-prompt", &shot_id)),
                            );
                            self.prompt = text;
                            let inputs = inputs::compile_with_variants(
                                self.p(),
                                Some(&shot_id),
                                None,
                                &self.kind,
                                &self.model,
                                &self.prompt,
                                &self.generation_variants,
                            );
                            match inputs {
                                Err(e) => {
                                    ui.colored_label(egui::Color32::LIGHT_RED, e);
                                }
                                Ok(input) => {
                                    valid = !self.prompt.trim().is_empty();
                                    ui.strong("Inputs");
                                    for r in input
                                        .first_frame
                                        .iter()
                                        .chain(input.timed_keyframes.iter().map(|k| &k.image))
                                        .chain(&input.references)
                                    {
                                        ui.horizontal(|ui| {
                                            ui.add(
                                                egui::Image::from_uri(format!(
                                                    "file://{}",
                                                    r.path.display()
                                                ))
                                                .fit_to_exact_size(Vec2::new(56., 40.)),
                                            );
                                            ui.label(format!("@{} · {}", r.name, r.role));
                                        });
                                    }
                                    if let Some(path) = &self.reference {
                                        ui.label(format!("Easel reference: {}", path.display()));
                                    }
                                    if input.references.is_empty()
                                        && input.first_frame.is_none()
                                        && input.timed_keyframes.is_empty()
                                        && self.reference.is_none()
                                    {
                                        ui.small("Text only");
                                    }
                                    ui.collapsing("Request details", |ui| {
                                        ui.label(format!(
                                            "{} · {} · {} · {} s",
                                            self.model,
                                            self.resolution,
                                            self.aspect_ratio,
                                            self.seconds
                                        ));
                                        ui.label(input.effective_prompt);
                                    });
                                }
                            }
                        });
                    });
                ui.separator();
                let blocked = self.w.backend == Backend::BflStudio && self.controller.is_none();
                let occupied = self.p().jobs.iter().find(|j| {
                    j.shot.as_deref() == Some(&shot_id)
                        && j.node.is_none()
                        && j.kind == self.kind
                        && j.reserves_target()
                });
                if let Some(job) = occupied {
                    ui.label(format!(
                        "Existing request: {}. Finish or reconcile this request first.",
                        job.status_label()
                    ));
                } else if blocked {
                    ui.label(if cfg!(windows) {
                        platform::WINDOWS_STUDIO
                    } else {
                        "The private MCP bridge is unavailable. No Studio request can be queued."
                    });
                } else {
                    ui.small("Creates an alternate. Your cut and trim stay unchanged.");
                }
                if ui
                    .add_enabled(
                        valid && !pending && !blocked && occupied.is_none(),
                        egui::Button::new(if pending {
                            "Checking inputs…"
                        } else {
                            "Generate new take"
                        })
                        .min_size(Vec2::new(ui.available_width(), 38.)),
                    )
                    .clicked()
                {
                    self.review_generation();
                    self.ui.submit_draft = self.preparing.clone();
                }
                if !self.notice.is_empty() {
                    ui.small(&self.notice);
                }
            });
        // Let an open @ autocomplete consume Escape before the drawer.
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.close_regen();
        }
    }
}
