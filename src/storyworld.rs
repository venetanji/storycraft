//! Editorial metadata. Story relationships are not generation wires; a writing
//! revision never owns the timeline, chooses a take or submits generation.
use super::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct StoryLink {
    pub from: String,
    pub to: String,
    pub relation: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
}
#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub struct SceneRevision {
    pub id: String,
    pub title: String,
    pub description: String,
    /// Prompt text by shot ID; never media IDs, order or timing.
    pub shots: BTreeMap<String, String>,
}
impl Project {
    fn scene_writing(&self, scene_id: &str) -> Option<SceneRevision> {
        let scene = self.scenes.iter().find(|s| s.id == scene_id)?;
        Some(SceneRevision {
            id: id(),
            title: scene.title.clone(),
            description: scene.description.clone(),
            shots: self
                .shots
                .iter()
                .filter(|s| s.scene == scene_id && !s.black_gap)
                .map(|s| (s.id.clone(), s.description.clone()))
                .collect(),
        })
    }
    fn apply_writing(&mut self, scene_id: &str, rev_id: &str) -> Result<(), String> {
        let current = self.scene_writing(scene_id).ok_or("Scene not found")?;
        let mut rev = self
            .scene_revisions
            .get(scene_id)
            .and_then(|rows| rows.iter().find(|r| r.id == rev_id))
            .cloned()
            .ok_or("Draft not found")?;
        rev.shots
            .retain(|id, _| !self.shots.iter().any(|s| &s.id == id && s.black_gap));
        if current.shots.keys().ne(rev.shots.keys()) {
            return Err(
                "The scene’s shots changed. Keep this draft for reference and start a new one."
                    .into(),
            );
        }
        if current.title == rev.title
            && current.description == rev.description
            && current.shots == rev.shots
        {
            return Ok(());
        }
        let rows = self.scene_revisions.get_mut(scene_id).unwrap();
        if !rows.iter().any(|r| {
            r.title == current.title
                && r.description == current.description
                && r.shots == current.shots
        }) {
            rows.push(current);
        }
        let s = self.scenes.iter_mut().find(|s| s.id == scene_id).unwrap();
        s.title = rev.title;
        s.description = rev.description;
        for shot in self
            .shots
            .iter_mut()
            .filter(|s| s.scene == scene_id && !s.black_gap)
        {
            shot.description = rev.shots[&shot.id].clone();
        }
        Ok(())
    }
    pub fn validate_storyworld(&self) -> Result<(), String> {
        for e in &self.story_links {
            if e.from == e.to
                || e.relation.trim().is_empty()
                || [&e.from, &e.to].into_iter().any(|id| {
                    !self
                        .nodes
                        .iter()
                        .any(|n| &n.id == id && n.concept_kind.is_some())
                })
            {
                return Err(
                    "A story link must name two distinct concepts and their relationship.".into(),
                );
            }
        }
        for (scene, rows) in &self.scene_revisions {
            let mut ids = HashSet::new();
            if !self.scenes.iter().any(|s| &s.id == scene)
                || rows.iter().any(|r| r.id.is_empty() || !ids.insert(&r.id))
            {
                return Err("Invalid scene writing revision.".into());
            }
        }
        Ok(())
    }
}

pub(super) enum Panel {
    Brief(String, String),
    Scene(String, String, Option<String>),
}
impl Panel {
    pub(super) fn matches(&self, a: &App) -> bool {
        if a.page != Page::Storyboard {
            return false;
        }
        match self {
            Self::Brief(p, s) => p == &a.p().id && a.p().shots.iter().any(|x| &x.id == s),
            Self::Scene(p, s, _) => p == &a.p().id && a.p().scenes.iter().any(|x| &x.id == s),
        }
    }
}
#[derive(Default)]
pub(super) struct StoryUi {
    pub panel: Option<Panel>,
    pub graph: bool,
    pub record: Option<(String, String)>,
    focus: String,
    link: StoryLink,
    /// Only new drafts are editable here; saved revisions are immutable snapshots.
    edit: Option<(String, String, SceneRevision)>,
}

impl App {
    pub(super) fn story_drawer(&mut self, ctx: &egui::Context) {
        let Some(mut panel) = self.ui.story.panel.take() else {
            return;
        };
        if !panel.matches(self) {
            self.show_inspector = Some(false);
            return;
        }
        let mut close = false;
        egui::SidePanel::right("story_context")
            .exact_width(interface::drawer_width(ctx))
            .frame(interface::drawer_frame(ctx))
            .show(ctx, |ui| {
                interface::drawer_reveal(ui, self.ui.drawer_opened, self.ui.reduce_motion);
                close = interface::drawer_title(
                    ui,
                    match &panel {
                        Panel::Brief(..) => "Agent",
                        Panel::Scene(..) => "Scene drafts",
                    },
                    "Close drawer",
                );
                ui.separator();
                egui::ScrollArea::vertical().show(ui, |ui| match &mut panel {
                    Panel::Brief(project, shot) => self.shot_chat(ui, project, shot),
                    Panel::Scene(p, s, selected) => {
                        ui.small("Writing alternatives. No generation, media or cut changes.");
                        let Some(current) = self.p().scene_writing(s) else {
                            return;
                        };
                        ui.strong(&current.title);
                        let rows = self.p().scene_revisions.get(s).cloned().unwrap_or_default();
                        ui.horizontal_wrapped(|ui| {
                            ui.selectable_value(selected, None, "Current");
                            for (i, r) in rows.iter().enumerate() {
                                ui.selectable_value(
                                    selected,
                                    Some(r.id.clone()),
                                    format!("Version {}", i + 1),
                                );
                            }
                        });
                        let original = selected
                            .as_ref()
                            .and_then(|v| rows.iter().find(|r| &r.id == v))
                            .unwrap_or(&current);
                        self.ui.story.edit = self
                            .ui
                            .story
                            .edit
                            .take()
                            .filter(|(pr, sc, _)| pr == p && sc == s);
                        if let Some((_, _, edit)) = &mut self.ui.story.edit {
                            ui.label("Scene title");
                            ui.text_edit_singleline(&mut edit.title);
                            ui.label("Scene notes");
                            ui.text_edit_multiline(&mut edit.description);
                            for (id, prompt) in &mut edit.shots {
                                if let Some(shot) = self.w.projects[self.w.active]
                                    .shots
                                    .iter()
                                    .find(|s| &s.id == id)
                                {
                                    ui.collapsing(&shot.title, |ui| {
                                        ui.text_edit_multiline(prompt);
                                    });
                                }
                            }
                            if ui
                                .add_enabled(
                                    !edit.title.trim().is_empty(),
                                    egui::Button::new("Save draft"),
                                )
                                .clicked()
                            {
                                let mut saved = edit.clone();
                                saved.id = id();
                                *selected = Some(saved.id.clone());
                                self.checkpoint();
                                self.pm()
                                    .scene_revisions
                                    .entry(s.clone())
                                    .or_default()
                                    .push(saved);
                                self.ui.story.edit = None;
                            } else if ui.small_button("Discard edits").clicked() {
                                self.ui.story.edit = None;
                            }
                        } else {
                            ui.label(&original.title);
                            ui.label(&original.description);
                            for (id, prompt) in &original.shots {
                                ui.collapsing(
                                    self.p()
                                        .shots
                                        .iter()
                                        .find(|s| &s.id == id)
                                        .map(|s| s.title.as_str())
                                        .unwrap_or("Removed shot"),
                                    |ui| {
                                        ui.label(prompt);
                                    },
                                );
                            }
                            if ui.button("Create writing draft").clicked() {
                                self.ui.story.edit = Some((p.clone(), s.clone(), original.clone()));
                            }
                            if let Some(id) = selected.clone() {
                                if ui.button("Use this writing").clicked() {
                                    self.checkpoint();
                                    match self.pm().apply_writing(s, &id) {
                                        Ok(()) => {
                                            *selected = None;
                                            self.notice =
                                                "Scene writing applied; media and cut unchanged."
                                                    .into();
                                        }
                                        Err(e) => self.notice = e,
                                    };
                                }
                            }
                        }
                        if !self.notice.is_empty() {
                            ui.small(&self.notice);
                        }
                    }
                });
            });
        if close || ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.show_inspector = Some(false);
            self.ui.story.edit = None;
        } else {
            self.ui.story.panel = Some(panel);
        }
    }

    pub(super) fn concept_record(&mut self, ui: &mut egui::Ui, id: &str) {
        let Some(index) = self
            .p()
            .nodes
            .iter()
            .position(|n| n.id == id && n.concept_kind.is_some())
        else {
            self.ui.story.record = None;
            return;
        };
        let node = self.p().nodes[index].clone();
        ui.horizontal_wrapped(|ui| {
            if ui.link("Back to concepts").clicked() {
                self.ui.story.record = None;
            }
            ui.heading(&node.title);
            ui.small(format!("@{}", mentions::concept_handle(&node)));
        });
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.strong("Media variants");
            let variants = self
                .p()
                .reference_assets_for_node(id)
                .map(|rows| rows.into_iter().cloned().collect::<Vec<_>>())
                .unwrap_or_default();
            if variants.is_empty() {
                ui.small("No images yet. This record can still be mentioned in a discussion.");
            }
            let (columns, width) = interface::gallery_columns(ui.available_width(), 284.);
            for row in variants.chunks(columns) {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 16.;
                    for asset in row {
                        ui.vertical(|ui| {
                            ui.set_width(width);
                            interface::reference_preview(
                                ui,
                                &asset.path,
                                Vec2::new(width, (width * 0.72).min(280.)),
                            );
                            ui.add(
                                egui::Label::new(RichText::new(&asset.name).strong()).truncate(),
                            )
                            .on_hover_text(&asset.name);
                            if node.selected_image_id() == Some(&asset.id) {
                                ui.label(
                                    RichText::new("Default reference")
                                        .small()
                                        .color(interface::BLUE),
                                );
                            } else if ui.button("Use as default").clicked() {
                                self.checkpoint();
                                self.pm().nodes[index].selected_variant = Some(asset.id.clone());
                            }
                        });
                    }
                });
            }
            self.concept_audio_tools(ui, id);
            if ui.small_button("Open generation graph").clicked() {
                self.open_concept_graph(id);
            }
            ui.separator();
            ui.strong("Backstory / description");
            ui.add(
                egui::TextEdit::multiline(&mut self.pm().nodes[index].prompt)
                    .hint_text("What should the crew and agent know about this concept?")
                    .desired_width(f32::INFINITY)
                    .margin(interface::INPUT_INSET)
                    .desired_rows(3),
            );
            if !node.source_prompt_ids.is_empty() {
                ui.collapsing("Source writing", |ui| {
                    for p in &self.p().prompts {
                        if node.source_prompt_ids.contains(&p.id) {
                            ui.strong(&p.title);
                            ui.label(&p.text);
                        }
                    }
                });
            }
            ui.separator();
            ui.strong("Relationships");
            let mut next = None;
            for e in self
                .p()
                .story_links
                .iter()
                .filter(|e| e.from == id || e.to == id)
            {
                let other = if e.from == id { &e.to } else { &e.from };
                if let Some(n) = self.p().nodes.iter().find(|n| &n.id == other) {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(if e.from == id {
                            format!("→ {}", e.relation)
                        } else {
                            format!("← {}", e.relation)
                        });
                        if ui.link(&n.title).clicked() {
                            next = Some(n.id.clone());
                        }
                    });
                    if !e.note.is_empty() {
                        ui.small(&e.note);
                    }
                    if !e.source.is_empty() {
                        ui.small(format!("Source: {}", e.source));
                    }
                }
            }
            if let Some(next) = next {
                self.ui.story.record = Some((self.p().id.clone(), next));
            }
            if ui.small_button("View in story graph").clicked() {
                self.ui.story.focus = id.into();
                self.ui.story.record = None;
                self.ui.story.graph = true;
            }
        });
    }

    pub(super) fn story_graph(&mut self, ui: &mut egui::Ui) {
        let concepts: Vec<_> = self
            .p()
            .nodes
            .iter()
            .filter(|n| n.concept_kind.is_some())
            .map(|n| (n.id.clone(), n.title.clone()))
            .collect();
        if concepts.is_empty() {
            ui.label("Add a concept in List to start connecting the story.");
            return;
        }
        let name = |id: &str| {
            concepts
                .iter()
                .find(|(k, _)| k == id)
                .map(|(_, n)| n.clone())
                .unwrap_or_default()
        };
        if !concepts.iter().any(|(id, _)| id == &self.ui.story.focus) {
            self.ui.story.focus = concepts[0].0.clone();
        }
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("focus-concept")
                .selected_text(name(&self.ui.story.focus))
                .show_ui(ui, |ui| {
                    for (k, n) in &concepts {
                        ui.selectable_value(&mut self.ui.story.focus, k.clone(), n);
                    }
                });
            if ui.button("Open concept").clicked() {
                self.ui.story.record = Some((self.p().id.clone(), self.ui.story.focus.clone()));
            }
        });
        let focus = self.ui.story.focus.clone();
        let links: Vec<_> = self
            .p()
            .story_links
            .iter()
            .enumerate()
            .filter(|(_, l)| l.from == focus || l.to == focus)
            .map(|(i, l)| (i, l.clone()))
            .collect();
        ui.separator();
        let mut neighbors = Vec::new();
        for (_, l) in &links {
            let k = if l.from == focus { &l.to } else { &l.from };
            if !neighbors.contains(k) {
                neighbors.push(k.clone());
            }
        }
        if neighbors.len() > 6 || ui.available_width() < 430. {
            ui.horizontal_wrapped(|ui| {
                for neighbor in &neighbors {
                    if ui.link(name(neighbor)).clicked() {
                        self.ui.story.focus = neighbor.clone();
                    }
                }
            });
        } else if !neighbors.is_empty() {
            let (rect, _) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), 150.), egui::Sense::hover());
            let center = rect.center();
            let painter = ui.painter_at(rect);
            let rad = Vec2::new((rect.width() / 2. - 66.).max(12.), 50.);
            for (i, k) in neighbors.iter().enumerate() {
                let theta = std::f32::consts::TAU * i as f32 / neighbors.len() as f32;
                let pos = center + Vec2::new(rad.x * theta.cos(), rad.y * theta.sin());
                painter.line_segment([center, pos], Stroke::new(1.5_f32, interface::MUTED));
                if ui
                    .put(
                        Rect::from_center_size(pos, Vec2::new(105., 26.)),
                        egui::Button::new(name(k)),
                    )
                    .clicked()
                {
                    self.ui.story.focus = k.clone();
                }
            }
            ui.put(
                Rect::from_center_size(center, Vec2::new(104., 28.)),
                egui::Label::new(
                    RichText::new(name(&focus))
                        .strong()
                        .background_color(interface::ACTIVE),
                ),
            );
        }
        egui::ScrollArea::vertical().show(ui, |ui| {
            if links.is_empty() {
                ui.small("No relationships recorded yet.");
            }
            for (i, l) in &links {
                ui.push_id(i, |ui| {
                    ui.collapsing(
                        format!("{} → {} → {}", name(&l.from), l.relation, name(&l.to)),
                        |ui| {
                            if !l.note.is_empty() {
                                ui.label(&l.note);
                            }
                            if !l.source.is_empty() {
                                ui.label(format!("Source: {}", l.source));
                            } else {
                                ui.small("No source recorded");
                            }
                            if ui.small_button("Remove relationship").clicked() {
                                self.checkpoint();
                                self.pm().story_links.retain(|e| e != l);
                            }
                        },
                    );
                });
            }
            ui.collapsing("New relationship", |ui| {
                let e = &mut self.ui.story.link;
                if e.from != focus {
                    *e = StoryLink {
                        from: focus.clone(),
                        ..Default::default()
                    };
                }
                egui::ComboBox::from_id_salt("link-to")
                    .selected_text(if e.to.is_empty() {
                        "Choose another concept".into()
                    } else {
                        name(&e.to)
                    })
                    .show_ui(ui, |ui| {
                        for (k, n) in &concepts {
                            if k != &focus {
                                ui.selectable_value(&mut e.to, k.clone(), n);
                            }
                        }
                    });
                ui.add(
                    egui::TextEdit::singleline(&mut e.relation)
                        .hint_text("Relationship, e.g. mentors"),
                );
                ui.add(
                    egui::TextEdit::multiline(&mut e.note)
                        .desired_rows(2)
                        .hint_text("Claim or story note"),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut e.source)
                        .hint_text("Source / citation (optional)"),
                );
                if ui
                    .add_enabled(
                        !e.relation.trim().is_empty()
                            && concepts.iter().any(|(k, _)| k == &e.to && k != &focus),
                        egui::Button::new("Save relationship"),
                    )
                    .clicked()
                {
                    let link = e.clone();
                    if !self.p().story_links.contains(&link) {
                        self.checkpoint();
                        self.pm().story_links.push(link);
                    }
                    self.ui.story.link = Default::default();
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> Project {
        let mut p = Project::new("Offline");
        p.scenes.push(Scene {
            id: "scene".into(),
            title: "Morning".into(),
            ..Default::default()
        });
        p.shots.push(Shot {
            id: "shot".into(),
            scene: "scene".into(),
            title: "Wide".into(),
            description: "Harbor".into(),
            duration: 2.,
            ..Default::default()
        });
        p
    }
    #[test]
    fn revisions_round_trip_without_mutating_cut_and_restore_original() {
        let mut p = fixture();
        let before = serde_json::to_value(&p).unwrap();
        let mut r = p.scene_writing("scene").unwrap();
        r.description = "Night".into();
        r.shots.insert("shot".into(), "Moonlight".into());
        let id = r.id.clone();
        p.scene_revisions.insert("scene".into(), vec![r]);
        assert_eq!(p.shots[0].description, "Harbor");
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite");
        crate::store::Store::open(&path)
            .unwrap()
            .save(&Workspace {
                projects: vec![p],
                ..Default::default()
            })
            .unwrap();
        let mut p = crate::store::Store::open(&path)
            .unwrap()
            .load()
            .unwrap()
            .projects
            .remove(0);
        p.apply_writing("scene", &id).unwrap();
        assert_eq!(p.shots[0].description, "Moonlight");
        assert!(p.jobs.is_empty());
        let old = p.scene_revisions["scene"][1].id.clone();
        p.apply_writing("scene", &old).unwrap();
        assert_eq!(serde_json::to_value(&p.shots).unwrap(), before["shots"]);
        p.shots.clear();
        assert!(p.apply_writing("scene", &id).is_err());
    }
    #[test]
    fn text_only_context_and_sourced_relationship_do_not_bind_images() {
        let mut p = fixture();
        let a = p.add_concept(ConceptKind::Character);
        let b = p.add_concept(ConceptKind::Character);
        p.nodes
            .iter_mut()
            .find(|n| n.id == a)
            .unwrap()
            .reference_name = "writer".into();
        let e = StoryLink {
            from: a.clone(),
            to: b.clone(),
            relation: "mentors".into(),
            note: "Fictional relationship".into(),
            source: "Writer’s notes".into(),
        };
        p.story_links.push(e);
        let json = serde_json::to_string(&p).unwrap();
        let mut p: Project = serde_json::from_str(&json).unwrap();
        assert_eq!(p.story_links[0].source, "Writer’s notes");
        assert_eq!(p.story_links[0].note, "Fictional relationship");
        assert!(p.edges.is_empty());
        assert!(p.shots[0].concept_variants.is_empty());
        p.remove_node(&a);
        assert!(p.story_links.is_empty());
    }
}
