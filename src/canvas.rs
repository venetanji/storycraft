use super::*;

fn curve(from: Pos2, to: Pos2) -> [Pos2; 4] {
    let reach = ((to.x - from.x).abs() * 0.45).clamp(48., 160.);
    [
        from,
        from + Vec2::new(reach, 0.),
        to - Vec2::new(reach, 0.),
        to,
    ]
}

fn near_curve(point: Pos2, points: [Pos2; 4]) -> bool {
    let mut previous = points[0];
    (1..=40).any(|i| {
        let t = i as f32 / 40.;
        let u = 1. - t;
        let sample = points[0].to_vec2() * u.powi(3)
            + points[1].to_vec2() * (3. * u * u * t)
            + points[2].to_vec2() * (3. * u * t * t)
            + points[3].to_vec2() * t.powi(3);
        let sample = sample.to_pos2();
        let segment = sample - previous;
        let projection =
            ((point - previous).dot(segment) / segment.length_sq().max(f32::EPSILON)).clamp(0., 1.);
        let hit = point.distance(previous + segment * projection) < 9.;
        previous = sample;
        hit
    })
}

fn fit_nodes(nodes: &[Node], size: Vec2) -> (Vec2, f32) {
    let Some(first) = nodes.first() else {
        return (Vec2::ZERO, 1.);
    };
    let mut bounds = Rect::from_min_size(Pos2::new(first.x, first.y), Vec2::new(244., 168.));
    for node in &nodes[1..] {
        bounds = bounds.union(Rect::from_min_size(
            Pos2::new(node.x, node.y),
            Vec2::new(244., 168.),
        ));
    }
    let scale = (((size.x - 80.).max(1.) / bounds.width())
        .min((size.y - 80.).max(1.) / bounds.height()))
    .clamp(0.01, 1.);
    (size * 0.5 - bounds.center().to_vec2() * scale, scale)
}

fn concept_icon(painter: &egui::Painter, center: Pos2, kind: Option<ConceptKind>, scale: f32) {
    let stroke = Stroke::new(1.5_f32, Color32::from_gray(185));
    let p = |x, y| center + Vec2::new(x, y) * scale;
    match kind {
        Some(ConceptKind::Character) => {
            painter.circle_stroke(p(0., -3.), 3. * scale, stroke);
            painter.line_segment([p(-6., 7.), p(-5., 3.)], stroke);
            painter.line_segment([p(-5., 3.), p(5., 3.)], stroke);
            painter.line_segment([p(5., 3.), p(6., 7.)], stroke);
        }
        Some(ConceptKind::Location) => {
            painter.circle_stroke(p(0., -2.), 5. * scale, stroke);
            painter.line_segment([p(-4., 1.), p(0., 8.)], stroke);
            painter.line_segment([p(0., 8.), p(4., 1.)], stroke);
            painter.circle_filled(p(0., -2.), 1.5 * scale, stroke.color);
        }
        Some(ConceptKind::Style) => {
            painter.line_segment(
                [p(-5., 5.), p(5., -5.)],
                Stroke::new(3. * scale, stroke.color),
            );
            painter.line_segment([p(-7., 8.), p(-3., 8.)], stroke);
        }
        Some(ConceptKind::Moodboard) => {
            for (x, y) in [(-7., -6.), (1., -6.), (-7., 2.), (1., 2.)] {
                painter.rect_stroke(
                    Rect::from_min_size(p(x, y), Vec2::splat(6. * scale)),
                    1.,
                    stroke,
                    egui::StrokeKind::Inside,
                );
            }
        }
        Some(ConceptKind::Prop) | None => {
            painter.rect_stroke(
                Rect::from_center_size(center, Vec2::new(13., 12.) * scale),
                2.,
                stroke,
                egui::StrokeKind::Inside,
            );
            painter.line_segment([p(-6., -2.), p(6., -2.)], stroke);
        }
    }
}

fn compatible_nodes(project: &Project, from: &str, to: &Node) -> bool {
    let Some(source) = project.nodes.iter().find(|n| n.id == from) else {
        return false;
    };
    if source.id == to.id {
        return false;
    }
    if source.graph_scope.is_some() || to.graph_scope.is_some() {
        return match (source.graph_scope.as_deref(), to.graph_scope.as_deref()) {
            (Some(a), Some(b)) => a == b && to.design_role == Some(DesignRole::Generator),
            (Some(a), None) => {
                to.id == a
                    && to.concept_kind.is_some()
                    && source.design_role == Some(DesignRole::Generator)
            }
            (None, Some(_)) => {
                source.concept_kind.is_some() && to.design_role == Some(DesignRole::Generator)
            }
            _ => false,
        };
    }
    source.id != to.id
        && source.shot_id.is_none()
        && to.concept_kind.is_none()
        && (source.concept_kind.is_none() || to.shot_id.is_some())
        && to
            .shot_id
            .as_ref()
            .is_none_or(|id| project.shots.iter().any(|shot| &shot.id == id))
}

impl App {
    fn visible_canvas_nodes(&self, scope: Option<&str>) -> Vec<Node> {
        let mut external = 0;
        self.p()
            .nodes
            .iter()
            .filter(|n| {
                self.p().node_in_graph(n, scope)
                    || (scope.is_some()
                        && n.concept_kind.is_some()
                        && self.link_from.as_ref() == Some(&n.id))
            })
            .cloned()
            .map(|mut n| {
                if let Some(scope) = scope {
                    if n.id == scope {
                        let p = n.graph_position.unwrap_or([1060., 240.]);
                        n.x = p[0];
                        n.y = p[1];
                    } else if n.concept_kind.is_some() && n.graph_scope.is_none() {
                        n.x = -280.;
                        n.y = 40. + external as f32 * 220.;
                        external += 1;
                    }
                }
                n
            })
            .collect()
    }
    fn restore_canvas_snapshot(&mut self, snapshot: Project) {
        for shot in &mut self.pm().shots {
            if let Some(old) = snapshot.shots.iter().find(|s| s.id == shot.id) {
                shot.concept_variants = old.concept_variants.clone();
            }
        }
        self.pm().nodes = snapshot.nodes;
        self.pm().edges = snapshot.edges;
        self.pm().design_categories = snapshot.design_categories;
        self.selected_edge = None;
    }
    pub(super) fn canvas(&mut self, ui: &mut egui::Ui) {
        if self.design.view == design_library::DesignView::Library {
            self.design_library(ui);
            return;
        }
        let scope = self.design.active_scope().map(str::to_owned);
        if scope.as_ref().is_some_and(|id| {
            !self
                .p()
                .nodes
                .iter()
                .any(|n| &n.id == id && n.concept_kind.is_some())
        }) {
            self.design.view = design_library::DesignView::Library;
            self.design_library(ui);
            return;
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button("Back to canvases").clicked(){self.design.view=design_library::DesignView::Library;self.selected=None;self.selected_edge=None;self.link_from=None;}
            let title=scope.as_ref().and_then(|id|self.p().nodes.iter().find(|n|&n.id==id)).map(|n|n.title.as_str()).unwrap_or("Project graph");
            ui.label(RichText::new(title).strong());
            if let Some(id)=scope.as_deref(){if ui.button("Save category workflow").on_hover_text("Use this editable graph as the starting workflow for new concepts in this category").clicked(){self.checkpoint();match self.pm().save_concept_workflow(id){Ok(())=>self.notice="Saved category workflow. Existing concept graphs are unchanged.".into(),Err(error)=>self.notice=error}}}
        });
        ui.add_space(8.);
        if self
            .link_from
            .as_ref()
            .is_some_and(|key| !self.p().nodes.iter().any(|node| &node.id == key))
        {
            self.link_from = None;
        }
        let mut fit = std::mem::take(&mut self.design.fit_requested);
        ui.horizontal_wrapped(|ui| {
            if ui.available_width() >= 650. {
                ui.heading("Design canvas");
                ui.add_space(6.);
            }
            ui.menu_button(
                if scope.is_some() {
                    "Add stage"
                } else {
                    "Add concept"
                },
                |ui| {
                    if let Some(owner) = scope.as_deref() {
                        for role in [
                            DesignRole::Generator,
                            DesignRole::References,
                            DesignRole::Prompt,
                            DesignRole::Style,
                        ] {
                            if ui.button(role.label()).clicked() {
                                self.checkpoint();
                                match self.pm().add_design_node(owner, role, role.label()) {
                                    Ok(key) => {
                                        self.selected = Some(key);
                                        self.selected_edge = None;
                                        self.show_inspector = Some(true);
                                        fit = true;
                                    }
                                    Err(error) => self.notice = error,
                                }
                                ui.close_menu();
                            }
                        }
                        ui.separator();
                        ui.menu_button("Use another concept", |ui| {
                            for concept in self
                                .p()
                                .nodes
                                .iter()
                                .filter(|n| n.concept_kind.is_some() && n.id != owner)
                                .cloned()
                                .collect::<Vec<_>>()
                            {
                                if ui.button(&concept.title).clicked() {
                                    self.link_from = Some(concept.id);
                                    ui.close_menu();
                                }
                            }
                        });
                    } else {
                        for category in self.p().concept_categories() {
                            if ui.button(&category.name).clicked() {
                                self.checkpoint();
                                if let Ok(key) = self.pm().add_concept_in_category(&category.id) {
                                    self.open_concept_graph(&key);
                                }
                                fit = true;
                                ui.close_menu();
                            }
                        }
                        ui.separator();
                        ui.menu_button("Media and notes", |ui| {
                            for (kind, label) in [
                                (Kind::Image, "Image card"),
                                (Kind::Video, "Video card"),
                                (Kind::Text, "Note"),
                            ] {
                                if ui.button(label).clicked() {
                                    self.checkpoint();
                                    self.selected = Some(self.pm().add_node(kind));
                                    self.selected_edge = None;
                                    fit = true;
                                    ui.close_menu();
                                }
                            }
                        });
                    }
                },
            );
            if scope.is_none() {
                ui.menu_button("Add shot", |ui| {
                    if self.p().shots.is_empty() {
                        ui.label("Create a storyboard shot first.");
                        if ui.button("Open storyboard").clicked() {
                            self.page = Page::Storyboard;
                            ui.close_menu();
                        }
                    }
                    egui::ScrollArea::vertical()
                        .max_height(280.)
                        .show(ui, |ui| {
                            for shot in self.p().shots.clone() {
                                let existing = self
                                    .p()
                                    .nodes
                                    .iter()
                                    .any(|n| n.shot_id.as_ref() == Some(&shot.id));
                                let title = format!(
                                    "{} / {}{}",
                                    shot.title,
                                    self.p().scene_title(&shot.scene),
                                    if existing { " (on canvas)" } else { "" }
                                );
                                if ui.add(egui::Button::new(title).wrap()).clicked() {
                                    if !existing {
                                        self.checkpoint();
                                    }
                                    match self.pm().add_shot_node(&shot.id) {
                                        Ok(key) => {
                                            self.selected = Some(key);
                                            self.selected_edge = None;
                                            self.show_inspector = Some(true);
                                        }
                                        Err(error) => self.notice = error,
                                    }
                                    fit = true;
                                    ui.close_menu();
                                }
                            }
                        });
                });
            }
            ui.menu_button("View", |ui| {
                if ui.button("Fit all").clicked() {
                    fit = true;
                    ui.close_menu();
                }
                if ui.button("Arrange nodes").clicked() {
                    self.checkpoint();
                    let visible = self.visible_canvas_nodes(scope.as_deref());
                    for (i, visible) in visible.iter().enumerate() {
                        if let Some(node) = self.pm().nodes.iter_mut().find(|n| n.id == visible.id)
                        {
                            let position =
                                [40. + (i % 3) as f32 * 290., 40. + (i / 3) as f32 * 220.];
                            if scope.as_deref() == Some(node.id.as_str()) {
                                node.graph_position = Some(position);
                            } else if node.graph_scope.is_some() || scope.is_none() {
                                node.x = position[0];
                                node.y = position[1];
                            }
                        }
                    }
                    fit = true;
                    ui.close_menu();
                }
            });
            if ui
                .add_enabled(!self.undo.is_empty(), egui::Button::new("Undo"))
                .clicked()
            {
                let old = self.undo.pop().unwrap();
                self.redo.push(self.p().clone());
                self.restore_canvas_snapshot(old);
            }
            if ui
                .add_enabled(!self.redo.is_empty(), egui::Button::new("Redo"))
                .clicked()
            {
                let next = self.redo.pop().unwrap();
                self.undo.push(self.p().clone());
                self.restore_canvas_snapshot(next);
            }
        });
        ui.add_space(8.);
        ui.horizontal(|ui| {
            if let Some(key) = self.link_from.clone() {
                let name = self
                    .p()
                    .nodes
                    .iter()
                    .find(|n| n.id == key)
                    .map(|n| n.title.as_str())
                    .unwrap_or("node");
                let concept = self
                    .p()
                    .nodes
                    .iter()
                    .any(|n| n.id == key && n.concept_kind.is_some());
                ui.label(
                    RichText::new(format!(
                        "Link from {name}: choose {}",
                        if concept {
                            "a shot input"
                        } else {
                            "an input port"
                        }
                    ))
                    .color(Color32::from_rgb(120, 190, 235)),
                );
                if ui.button("Cancel").clicked() {
                    self.link_from = None;
                }
            } else {
                ui.label(
                    RichText::new(if scope.is_some(){"Connect references and instructions to generators, then publish to the output."}else{"Connect concepts to shots. Double-click a concept to open its production graph."})
                        .color(Color32::from_gray(165)),
                );
            }
        });
        ui.add_space(12.);
        let (rect, response) =
            ui.allocate_exact_size(ui.available_size(), egui::Sense::click_and_drag());
        let visible_nodes = self.visible_canvas_nodes(scope.as_deref());
        if fit {
            (self.pan, self.zoom) = fit_nodes(&visible_nodes, rect.size());
        }
        if response.dragged() && self.link_from.is_none() {
            self.pan += response.drag_delta();
        }
        if response.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll.abs() > 0.1 {
                let old = self.zoom;
                self.zoom = (self.zoom * (scroll * 0.002).exp()).clamp(0.3, 1.8);
                if let Some(pos) = ui.input(|i| i.pointer.hover_pos()) {
                    let local = pos - rect.min;
                    self.pan = local - (local - self.pan) * (self.zoom / old);
                }
            }
        }
        if !self.ui.settings_open && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.link_from = None;
        }
        if !self.ui.settings_open
            && !ui.ctx().wants_keyboard_input()
            && ui.input(|i| i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace))
        {
            if let Some((from, to)) = self.selected_edge.take() {
                self.checkpoint();
                self.pm().disconnect(&from, &to);
            }
        }
        let mut canvas_ui = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        canvas_ui.set_clip_rect(rect);
        let ui = &mut canvas_ui;
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 12., Color32::from_rgb(16, 17, 18));
        let step = (30. * self.zoom).max(12.);
        let origin = rect.min + self.pan;
        let mut x = rect.min.x + self.pan.x.rem_euclid(step);
        while x < rect.max.x {
            let mut y = rect.min.y + self.pan.y.rem_euclid(step);
            while y < rect.max.y {
                painter.circle_filled(Pos2::new(x, y), 0.8, Color32::from_gray(39));
                y += step;
            }
            x += step;
        }
        let pointer = if self.ui.settings_open {
            None
        } else {
            ui.input(|i| i.pointer.hover_pos())
        };
        for (from, to) in self.p().edges.clone() {
            let nodes = &visible_nodes;
            let Some(a) = nodes.iter().find(|n| n.id == from) else {
                continue;
            };
            let Some(b) = nodes.iter().find(|n| n.id == to) else {
                continue;
            };
            let points = curve(
                origin + Vec2::new(a.x + 244., a.y + 84.) * self.zoom,
                origin + Vec2::new(b.x, b.y + 84.) * self.zoom,
            );
            let hovered = pointer.is_some_and(|p| rect.contains(p) && near_curve(p, points));
            let selected = self.selected_edge.as_ref() == Some(&(from.clone(), to.clone()));
            let color = if selected || hovered {
                Color32::from_rgb(102, 185, 241)
            } else {
                Color32::from_rgb(65, 119, 153)
            };
            painter.add(egui::epaint::CubicBezierShape::from_points_stroke(
                points,
                false,
                Color32::TRANSPARENT,
                Stroke::new(if selected { 3.0_f32 } else { 2.0_f32 }, color),
            ));
            if let Some(kind) = a.concept_kind.filter(|_| b.shot_id.is_some()) {
                if self.zoom >= 0.6 || selected || hovered {
                    let center = points[0].lerp(points[3], 0.5);
                    let label = kind.label();
                    painter.rect_filled(
                        Rect::from_center_size(
                            center,
                            Vec2::new(label.len() as f32 * 6.5 + 14., 20.),
                        ),
                        4.,
                        Color32::from_gray(24),
                    );
                    painter.text(
                        center,
                        egui::Align2::CENTER_CENTER,
                        label,
                        egui::FontId::proportional(11.),
                        color,
                    );
                }
            }
            if hovered && ui.input(|i| i.pointer.primary_clicked()) {
                self.selected_edge = Some((from, to));
                self.selected = None;
            }
        }
        if let Some(source) = self
            .link_from
            .as_ref()
            .and_then(|key| visible_nodes.iter().find(|n| &n.id == key))
        {
            if let Some(pointer) = pointer {
                let points = curve(
                    origin + Vec2::new(source.x + 244., source.y + 84.) * self.zoom,
                    pointer,
                );
                painter.add(egui::epaint::CubicBezierShape::from_points_stroke(
                    points,
                    false,
                    Color32::TRANSPARENT,
                    Stroke::new(2.0_f32, Color32::from_rgb(102, 185, 241)),
                ));
            }
        }
        let mut connection = None;
        for node in visible_nodes.clone() {
            let r = Rect::from_min_size(
                origin + Vec2::new(node.x, node.y) * self.zoom,
                Vec2::new(244., 168.) * self.zoom,
            );
            if !r.intersects(rect) {
                continue;
            }
            let hit = ui.interact(
                r.shrink(12. * self.zoom),
                egui::Id::new((&node.id, "body")),
                egui::Sense::click_and_drag(),
            );
            if hit.clicked() {
                self.selected = Some(node.id.clone());
                self.selected_edge = None;
            }
            if hit.double_clicked() && node.concept_kind.is_some() {
                self.open_concept_graph(&node.id);
            }
            if hit.drag_started() {
                self.checkpoint();
                self.selected = Some(node.id.clone());
                self.selected_edge = None;
            }
            if hit.dragged()
                && self.link_from.is_none()
                && !(scope.is_some()
                    && node.graph_scope.is_none()
                    && scope.as_deref() != Some(node.id.as_str()))
            {
                let delta = hit.drag_delta() / self.zoom;
                if let Some(n) = self.pm().nodes.iter_mut().find(|n| n.id == node.id) {
                    if scope.as_deref() == Some(n.id.as_str()) {
                        n.graph_position = Some([node.x + delta.x, node.y + delta.y]);
                    } else {
                        n.x += delta.x;
                        n.y += delta.y;
                    }
                }
            }
            let selected = self.selected.as_ref() == Some(&node.id);
            painter.rect_filled(r, 12., Color32::from_rgb(29, 30, 32));
            painter.rect_stroke(
                r,
                12.,
                Stroke::new(
                    if selected { 2.0_f32 } else { 1.0_f32 },
                    if selected {
                        Color32::from_rgb(70, 155, 213)
                    } else {
                        Color32::from_gray(57)
                    },
                ),
                egui::StrokeKind::Inside,
            );
            let shot = node
                .shot_id
                .as_ref()
                .and_then(|id| self.p().shots.iter().find(|s| &s.id == id));
            let title = shot.map(|s| s.title.as_str()).unwrap_or(&node.title);
            let typed =
                node.concept_kind.is_some() || node.shot_id.is_some() || node.design_role.is_some();
            if typed {
                concept_icon(
                    &painter,
                    r.min + Vec2::new(21., 25.) * self.zoom,
                    node.concept_kind,
                    self.zoom,
                );
            }
            let short_title = if title.chars().count() > 24 {
                format!("{}...", title.chars().take(21).collect::<String>())
            } else {
                title.into()
            };
            painter.text(
                r.min + Vec2::new(if typed { 37. } else { 17. }, 18.) * self.zoom,
                egui::Align2::LEFT_TOP,
                short_title,
                egui::FontId::proportional(16. * self.zoom),
                Color32::from_gray(235),
            );
            hit.clone().on_hover_text(title);
            let content = Rect::from_min_size(
                r.min + Vec2::new(16., 47.) * self.zoom,
                Vec2::new(212., 78.) * self.zoom,
            );
            painter.rect_filled(content, 7., Color32::from_gray(19));
            let references = node.reference_asset_ids();
            let preview_ids = if let Some(shot) = shot {
                shot.anchor_asset
                    .as_ref()
                    .or(shot.video_asset.as_ref())
                    .or(shot.asset.as_ref())
                    .map(|id| vec![id.as_str()])
                    .unwrap_or_default()
            } else if node.concept_kind.is_some() || node.design_role == Some(DesignRole::Generator)
            {
                node.selected_image_id()
                    .map(|id| vec![id])
                    .unwrap_or_default()
            } else {
                references.clone()
            };
            if !preview_ids.is_empty() {
                let count = preview_ids.len().min(3);
                let gap = 4. * self.zoom;
                let width = (content.width() - gap * (count - 1) as f32) / count as f32;
                for (i, id) in preview_ids.iter().take(count).enumerate() {
                    let thumbnail = Rect::from_min_size(
                        content.min + Vec2::new(i as f32 * (width + gap), 0.),
                        Vec2::new(width, content.height()),
                    );
                    if let Some(asset) = self.p().assets.iter().find(|a| &a.id == id) {
                        if let Some(path) = asset.preview_path() {
                            ui.put(
                                thumbnail,
                                egui::Image::from_uri(format!("file://{}", path.display()))
                                    .fit_to_exact_size(thumbnail.size()),
                            );
                        } else {
                            painter.text(
                                thumbnail.center(),
                                egui::Align2::CENTER_CENTER,
                                asset.kind.label(),
                                egui::FontId::proportional(11. * self.zoom),
                                Color32::from_gray(185),
                            );
                        }
                    } else {
                        painter.text(
                            thumbnail.center(),
                            egui::Align2::CENTER_CENTER,
                            "Missing image",
                            egui::FontId::proportional(11. * self.zoom),
                            Color32::from_rgb(230, 161, 150),
                        );
                    }
                }
            } else {
                let text = if let Some(shot) = shot {
                    format!(
                        "{} / {:.1}s\n{} concepts",
                        self.p().scene_title(&shot.scene),
                        shot.duration,
                        self.p().concepts_for_shot(&shot.id).len()
                    )
                } else if node.prompt.is_empty() {
                    if node.concept_kind.is_some() {
                        "Add images or describe this concept".to_string()
                    } else {
                        "Select to add a reference".to_string()
                    }
                } else {
                    node.prompt.chars().take(64).collect()
                };
                let galley = painter.layout(
                    text,
                    egui::FontId::proportional(13. * self.zoom),
                    Color32::from_gray(174),
                    (content.width() - 20. * self.zoom).max(1.),
                );
                painter.galley(
                    content.min + Vec2::splat(10. * self.zoom),
                    galley,
                    Color32::from_gray(174),
                );
            }
            let category = if node.design_role == Some(DesignRole::Generator) {
                format!("{} variants", references.len())
            } else if node.concept_kind.is_some() {
                format!(
                    "{} / {} image{}",
                    self.p().concept_category_name(&node),
                    references.len(),
                    if references.len() == 1 { "" } else { "s" }
                )
            } else if let Some(shot) = shot {
                format!(
                    "Shot / {} concepts",
                    self.p().concepts_for_shot(&shot.id).len()
                )
            } else if let Some(role) = node.design_role {
                role.label().into()
            } else if node.shot_id.is_some() {
                "Missing storyboard shot".into()
            } else {
                node.kind.label().into()
            };
            painter.text(
                r.left_bottom() + Vec2::new(17., -17.) * self.zoom,
                egui::Align2::LEFT_BOTTOM,
                category,
                egui::FontId::proportional(11. * self.zoom),
                Color32::from_gray(170),
            );
            if node.design_role == Some(DesignRole::Generator) && self.zoom >= 0.5 {
                let button = Rect::from_min_size(
                    r.right_bottom() - Vec2::new(84., 32.),
                    Vec2::new(76., 26.),
                );
                if ui
                    .put(button, egui::Button::new("Generate"))
                    .on_hover_text(
                        "Review one image generation using this stage and its connected inputs",
                    )
                    .clicked()
                {
                    self.review_canvas_generator(&node.id);
                }
            }
            for (input, center) in [(true, r.left_center()), (false, r.right_center())] {
                let own_output =
                    scope.as_deref() == Some(node.id.as_str()) && node.concept_kind.is_some();
                let input_stage = matches!(
                    node.design_role,
                    Some(DesignRole::References | DesignRole::Prompt | DesignRole::Style)
                );
                if (input && node.concept_kind.is_some() && !own_output)
                    || (input && input_stage)
                    || (!input && (node.shot_id.is_some() || own_output))
                {
                    continue;
                }
                let pin = ui.interact(
                    Rect::from_center_size(center, Vec2::splat(26.)),
                    egui::Id::new((&node.id, input)),
                    egui::Sense::click_and_drag(),
                );
                let compatible = input
                    && self
                        .link_from
                        .as_ref()
                        .is_some_and(|id| compatible_nodes(self.p(), id, &node));
                let color = if pin.hovered() || compatible {
                    Color32::from_rgb(117, 198, 249)
                } else {
                    Color32::from_gray(135)
                };
                painter.circle_filled(center, 6., Color32::from_gray(22));
                painter.circle_stroke(center, 6., Stroke::new(2.0_f32, color));
                pin.clone().on_hover_text(if own_output {
                    "Publish the selected image from a connected generator"
                } else if node.design_role == Some(DesignRole::Generator) && input {
                    "References, style, prompt or generated image inputs"
                } else if input && node.shot_id.is_some() {
                    "Concept inputs: click or drop a concept reference here"
                } else if input {
                    "Organizational input: click or drop a link here"
                } else if node.concept_kind.is_some() {
                    "Concept references: drag or click, then choose a shot input"
                } else {
                    "Organizational output: drag or click to start a link"
                });
                if !input && (pin.clicked() || pin.drag_started()) {
                    self.link_from = Some(node.id.clone());
                }
                if !self.ui.settings_open
                    && input
                    && compatible
                    && (pin.clicked()
                        || (pin.contains_pointer() && ui.input(|i| i.pointer.primary_released())))
                {
                    connection = self.link_from.clone().map(|from| (from, node.id.clone()));
                }
            }
        }
        if let Some((from, to)) = connection {
            let semantic = self
                .p()
                .nodes
                .iter()
                .any(|n| n.id == from && n.concept_kind.is_some())
                && self
                    .p()
                    .nodes
                    .iter()
                    .any(|n| n.id == to && n.shot_id.is_some());
            if !self
                .p()
                .edges
                .iter()
                .any(|edge| edge == &(from.clone(), to.clone()))
            {
                self.checkpoint();
                if semantic {
                    let shot_id = self
                        .p()
                        .nodes
                        .iter()
                        .find(|n| n.id == to)
                        .and_then(|n| n.shot_id.clone());
                    if let Some(shot_id) = shot_id {
                        let variant=self.p().selected_concept_variant(&from,None).and_then(|asset|asset.map(|a|a.id.clone()).ok_or_else(||"Generate or import a concept output image before binding it to a shot".into()));
                        match variant {
                            Ok(asset) => {
                                if let Err(error) =
                                    self.pm().bind_concept_variant(&from, &shot_id, &asset)
                                {
                                    self.notice = error;
                                }
                            }
                            Err(error) => self.notice = error,
                        }
                    }
                } else {
                    if !self.pm().connect(&from, &to) {
                        self.notice="These stages cannot be connected. Check graph scopes and dependency cycles.".into();
                    }
                }
            }
            self.link_from = None;
            if semantic {
                self.selected = Some(to);
                self.selected_edge = None;
                self.show_inspector = Some(true);
            } else {
                self.selected_edge = Some((from, to));
            }
        }
        if visible_nodes.is_empty() {
            painter.text(
                rect.center() - Vec2::new(0., 20.),
                egui::Align2::CENTER_CENTER,
                "Build your visual world",
                egui::FontId::proportional(24.),
                Color32::from_gray(230),
            );
            painter.text(
                rect.center() + Vec2::new(0., 18.),
                egui::Align2::CENTER_CENTER,
                "Add a concept and a storyboard shot, then connect their ports.",
                egui::FontId::proportional(14.),
                Color32::from_gray(165),
            );
        }
        painter.text(
            rect.right_bottom() - Vec2::splat(16.),
            egui::Align2::RIGHT_BOTTOM,
            format!("{}%", (self.zoom * 100.).round()),
            egui::FontId::proportional(12.),
            Color32::from_gray(165),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drawer_fixture() -> (tempfile::TempDir, egui::Context, App) {
        let directory = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut project = Project::new("Drawer keyboard isolation");
        let from = project.add_node(Kind::Image);
        let to = project.add_node(Kind::Video);
        assert!(project.connect(&from, &to));
        let workspace = Workspace {
            projects: vec![project],
            active: 0,
            ..Default::default()
        };
        let store = store::Store::open(&directory.path().join("workspace.sqlite")).unwrap();
        let mut app = App::with_context(&ctx, directory.path().into(), store, workspace);
        app.page = Page::Canvas;
        app.design.view = design_library::DesignView::Project;
        app.selected_edge = Some((from.clone(), to));
        app.link_from = Some(from);
        (directory, ctx, app)
    }

    fn canvas_frame(app: &mut App, ctx: &egui::Context, key: Option<egui::Key>) {
        let mut input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1440., 900.))),
            focused: true,
            ..Default::default()
        };
        if let Some(key) = key {
            input.events.push(egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            });
        }
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| app.canvas(ui));
            app.settings_drawer(ctx);
        });
    }

    #[test]
    fn settings_drawer_blocks_destructive_canvas_keys() {
        let (_directory, ctx, mut app) = drawer_fixture();
        app.ui.settings_open = true;
        canvas_frame(&mut app, &ctx, None);
        canvas_frame(&mut app, &ctx, Some(egui::Key::Delete));
        assert_eq!(
            app.p().edges.len(),
            1,
            "Delete must not edit the graph behind settings"
        );
        app.ui.settings_open = false;
        canvas_frame(&mut app, &ctx, Some(egui::Key::Delete));
        assert!(
            app.p().edges.is_empty(),
            "The canvas shortcut must still work after closing settings"
        );
    }

    #[test]
    fn escape_closes_settings_without_cancelling_the_canvas_connection() {
        let (_directory, ctx, mut app) = drawer_fixture();
        app.ui.settings_open = true;
        canvas_frame(&mut app, &ctx, None);
        canvas_frame(&mut app, &ctx, Some(egui::Key::Escape));
        assert!(!app.ui.settings_open);
        assert!(
            app.link_from.is_some(),
            "Settings owns Escape while the drawer is open"
        );
    }

    #[test]
    fn settings_navigation_retains_the_current_workspace() {
        let (_directory, _ctx, mut app) = drawer_fixture();
        app.control_command("ui.navigate", serde_json::json!({"page":"settings"}))
            .unwrap();
        assert!(matches!(app.page, Page::Canvas));
        assert!(app.ui.settings_open);
        app.control_command("ui.navigate", serde_json::json!({"page":"storyboard"}))
            .unwrap();
        assert!(matches!(app.page, Page::Storyboard));
        assert!(!app.ui.settings_open);
    }

    #[test]
    fn concept_ports_accept_only_existing_shot_inputs() {
        let mut project = Project::new("Ports");
        let concept = project.add_concept(ConceptKind::Character);
        let legacy = project.add_node(Kind::Image);
        assert!(!compatible_nodes(&project, &concept, &project.nodes[1]));
        project.shots.push(Shot {
            id: "shot".into(),
            ..Default::default()
        });
        let target = project.add_shot_node("shot").unwrap();
        assert!(compatible_nodes(&project, &concept, &project.nodes[2]));
        assert!(compatible_nodes(&project, &legacy, &project.nodes[2]));
        assert!(!compatible_nodes(&project, &target, &project.nodes[1]));
        project.shots.clear();
        assert!(!compatible_nodes(&project, &concept, &project.nodes[2]));
    }

    #[test]
    fn long_wire_is_selectable_between_curve_samples() {
        let points = curve(Pos2::new(0., 0.), Pos2::new(800., 0.));
        assert!(near_curve(Pos2::new(412., 0.), points));
        assert!(!near_curve(Pos2::new(412., 20.), points));
    }

    #[test]
    fn fit_includes_negative_positions_and_vertical_extent() {
        let mut project = Project::new("Canvas");
        project.add_node(Kind::Image);
        project.add_node(Kind::Video);
        project.nodes[0].x = -400.;
        project.nodes[0].y = -200.;
        project.nodes[1].x = 1200.;
        project.nodes[1].y = 900.;
        let (pan, zoom) = fit_nodes(&project.nodes, Vec2::new(800., 500.));
        for node in &project.nodes {
            let min = pan + Vec2::new(node.x, node.y) * zoom;
            let max = min + Vec2::new(244., 168.) * zoom;
            assert!(min.x >= 20. && min.y >= 20.);
            assert!(max.x <= 780. && max.y <= 480.);
        }
    }
}
