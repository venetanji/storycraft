//! A request-scoped editor. Closing it invalidates an in-flight freeze; only the
//! explicit action for that frozen request may submit a job.
use super::*;
pub(super) struct ComposerSnapshot {
    kind: Kind,
    prompt: String,
    camera: String,
    model: String,
    aspect_ratio: String,
    resolution: String,
    seconds: u32,
    reference: Option<PathBuf>,
    anchor: Option<String>,
    shot: Option<String>,
    node: Option<String>,
    variants: std::collections::BTreeMap<String, String>,
}
impl ComposerSnapshot {
    pub fn capture(a: &App) -> Self {
        Self {
            kind: a.kind.clone(),
            prompt: a.prompt.clone(),
            camera: a.camera.clone(),
            model: a.model.clone(),
            aspect_ratio: a.aspect_ratio.clone(),
            resolution: a.resolution.clone(),
            seconds: a.seconds,
            reference: a.reference.clone(),
            anchor: a.anchor_asset_id.clone(),
            shot: a.generation_shot.clone(),
            node: a.generation_node.clone(),
            variants: a.generation_variants.clone(),
        }
    }
    fn restore(self, a: &mut App) {
        a.kind = self.kind;
        a.prompt = self.prompt;
        a.camera = self.camera;
        a.model = self.model;
        a.aspect_ratio = self.aspect_ratio;
        a.resolution = self.resolution;
        a.seconds = self.seconds;
        a.reference = self.reference;
        a.anchor_asset_id = self.anchor;
        a.generation_shot = self.shot;
        a.generation_node = self.node;
        a.generation_variants = self.variants;
    }
}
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
            if let Some(saved) = self.ui.composer.take() {
                saved.restore(self);
            }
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
        egui::SidePanel::right("regenerate_draft")
            .exact_width(interface::drawer_width(ctx))
            .frame(interface::drawer_frame(ctx))
            .show(ctx, |ui| {
                let opened = *self.ui.drawer_opened.get_or_insert_with(|| ui.input(|i| i.time));
                interface::drawer_reveal(ui, Some(opened), self.ui.reduce_motion);
                if interface::drawer_title(ui, "Regenerate shot", "Close and discard unsubmitted changes") {
                    self.close_regen();
                }
                if self.ui.regen.is_none() {
                    return;
                }
                ui.small(&shot.title);
                ui.separator();
                let pending = self.preparing.is_some();
                let mut valid = false;
                let footer = if ui.available_width() < 420. { 123. } else { 106. }
                    + if self.notice.is_empty() { 0. } else { 26. };
                egui::ScrollArea::vertical()
                    .auto_shrink([true, false])
                    .max_height((ui.available_height() - footer).max(48.))
                    .show(ui, |ui| {
                        ui.add_enabled_ui(!pending, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.strong("Prompt");
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    ui.small("@ Mention a concept");
                                });
                            });
                            let mut text = std::mem::take(&mut self.prompt);
                            self.concept_prompt_editor(
                                ui,
                                &mut text,
                                None,
                                ui.make_persistent_id(("draft-prompt", &shot_id)),
                            );
                            self.prompt = text;
                            if self.kind == Kind::Video {
                                ui.add_space(8.);
                                ui.strong("Camera direction");
                                interface::camera_editor(ui, &mut self.camera);
                            }
                            let inputs = inputs::compile_with_options(
                                self.p(),
                                Some(&shot_id),
                                None,
                                &self.kind,
                                &self.model,
                                &self.prompt,
                                inputs::CompileOptions { variants: &self.generation_variants, camera: (self.kind == Kind::Video).then_some(self.camera.as_str()) },
                            );
                            match inputs {
                                Err(e) => {
                                    ui.colored_label(egui::Color32::LIGHT_RED, e);
                                }
                                Ok(input) => {
                                    valid = !self.prompt.trim().is_empty();
                                    ui.add_space(16.);
                                    ui.strong("Appearance references");
                                    for r in input
                                        .first_frame
                                        .iter()
                                        .chain(input.timed_keyframes.iter().map(|k| &k.image))
                                        .chain(&input.references)
                                    {
                                        ui.horizontal(|ui| {
                                            interface::reference_preview(ui, &r.path.to_string_lossy(), Vec2::new(88., 60.));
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
                    ui.small(if self.w.backend==Backend::BflStudio{"Once queued, your external Studio agent uploads these exact inputs. Existing video cuts keep their trim."}else{"Submits these inputs once to Easel. Existing video cuts keep their trim."});
                }
                if ui
                    .add_enabled(
                        valid && !pending && !blocked && occupied.is_none(),
                        interface::primary_button(if pending {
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn switching_projects_clears_camera_even_after_restoring_a_regeneration_draft() {
        for drawer in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let ctx = egui::Context::default();
            let mut app = App::with_context(
                &ctx,
                dir.path().into(),
                store::Store::open(&dir.path().join("state.sqlite")).unwrap(),
                Workspace::default(),
            );
            app.kind = Kind::Video;
            app.prompt = "Old project prompt.".into();
            app.camera = "Close on @old-project-character.".into();
            if drawer {
                app.pm().shots.push(Shot {
                    id: "old-shot".into(),
                    camera: "Old shot camera.".into(),
                    ..Default::default()
                });
                app.stage_shot_generation(0, Kind::Video);
                app.camera = "Request-only camera.".into();
            }
            app.w.projects.push(Project::new("Another project"));
            app.w.active = 1;
            app.reset_selection();
            assert!(app.camera.is_empty());
            assert!(app.prompt.is_empty());
            assert!(app.ui.regen.is_none());
            assert!(app.generation_shot.is_none());
            assert!(inputs::compile_with_options(
                app.p(),
                None,
                None,
                &Kind::Video,
                "flux-3-omni",
                "Wait.",
                inputs::CompileOptions {
                    variants: &app.generation_variants,
                    camera: Some(&app.camera)
                }
            )
            .is_ok());
        }
    }

    #[test]
    fn shot_drawer_paints_final_action_on_screen_at_both_sizes_and_discards_request() {
        for (width, height) in [(1280., 720.), (720., 600.)] {
            let dir = tempfile::tempdir().unwrap();
            let ctx = egui::Context::default();
            let mut p = Project::new("Review fixture");
            p.scenes.push(Scene {
                id: "scene".into(),
                title: "Morning".into(),
                ..Default::default()
            });
            p.shots.push(Shot {
                id: "shot".into(),
                scene: "scene".into(),
                title: "Harbour".into(),
                description: "At dawn".into(),
                camera: "Locked wide shot.".into(),
                duration: 2.,
                ..Default::default()
            });
            let mut app = App::with_context(
                &ctx,
                dir.path().into(),
                store::Store::open(&dir.path().join("state.sqlite")).unwrap(),
                Workspace {
                    projects: vec![p],
                    ..Default::default()
                },
            );
            app.prompt = "Separate unfinished standalone prompt".into();
            app.camera = "Standalone camera draft.".into();
            let before = serde_json::to_value(app.p()).unwrap();
            app.stage_shot_generation(0, Kind::Video);
            assert_eq!(app.camera, "Locked wide shot.");
            app.prompt = "Another direction".into();
            app.camera = "Draft-only push.".into();
            app.generation_variants
                .insert("draft-only".into(), "other".into());
            let run = || egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(width, height))),
                ..Default::default()
            };
            let _ = ctx.run(run(), |ctx| {
                app.header(ctx);
                app.inspector(ctx);
            });
            let out = ctx.run(run(), |ctx| {
                app.header(ctx);
                app.inspector(ctx);
            });
            let button = out
                .shapes
                .iter()
                .find_map(|s| {
                    if let egui::Shape::Text(t) = &s.shape {
                        (t.galley.text() == "Generate new take")
                            .then(|| t.visual_bounding_rect().intersect(s.clip_rect))
                    } else {
                        None
                    }
                })
                .expect("drawer action should be painted");
            assert!(
                button.is_positive() && ctx.screen_rect().contains_rect(button),
                "{button:?}"
            );
            app.close_regen();
            assert_eq!(app.prompt, "Separate unfinished standalone prompt");
            assert_eq!(app.camera, "Standalone camera draft.");
            assert!(app.generation_variants.is_empty());
            assert_eq!(serde_json::to_value(app.p()).unwrap(), before);
            app.stage_shot_generation(0, Kind::Video);
            assert_eq!(app.prompt, "At dawn");
            assert_eq!(app.camera, "Locked wide shot.");
            assert!(app.p().jobs.is_empty());
        }
    }
}
