use super::*;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, PartialEq, Eq)]
pub struct ImportGroup {
    pub title: String,
    pub category_id: String,
    pub source_prompt_ids: Vec<String>,
}
#[derive(Clone)]
pub struct ImportPlan {
    pub groups: Vec<ImportGroup>,
    pub source_count: usize,
    pub unmapped_count: usize,
    pub excluded_shot_count: usize,
    pub excluded_other_count: usize,
    project_id: String,
    mapping: BTreeMap<String, String>,
    signature: String,
}
#[derive(Default, Debug, serde::Serialize)]
pub struct ImportReport {
    pub created: usize,
    pub updated: usize,
    pub existing: usize,
    pub source_count: usize,
}

fn normalized(value: &str) -> String {
    value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn shot_prompt(project: &Project, prompt: &PromptRecord) -> bool {
    matches!(
        normalized(&prompt.category).as_str(),
        "shot prompts" | "shot anchors" | "shot anchor frames" | "anchor frames"
    ) || project
        .shots
        .iter()
        .any(|s| s.prompt_ids.contains(&prompt.id))
}

pub fn eligible(project: &Project, prompt: &PromptRecord) -> bool {
    prompt.kind == Kind::Image && !shot_prompt(project, prompt)
}

pub fn source_categories(project: &Project) -> BTreeMap<String, usize> {
    let mut result = BTreeMap::new();
    for prompt in project.prompts.iter().filter(|p| eligible(project, p)) {
        *result.entry(prompt.category.clone()).or_default() += 1;
    }
    result
}

pub fn default_mapping(project: &Project) -> BTreeMap<String, String> {
    source_categories(project)
        .into_keys()
        .filter_map(|source| {
            let target = match normalized(&source).as_str() {
                "character" | "characters" => "characters",
                "prop" | "props" | "props and ships" => "props",
                "location" | "locations" | "environment" | "environments" => "locations",
                "style" | "styles" => "styles",
                "mood" | "moods" | "moodboards" => "moods",
                _ => return None,
            };
            Some((source, target.into()))
        })
        .collect()
}

pub fn plan(project: &Project, mapping: &BTreeMap<String, String>) -> Result<ImportPlan, String> {
    let categories = project.concept_categories();
    let mut groups: BTreeMap<(String, String), ImportGroup> = BTreeMap::new();
    let mut seen = BTreeSet::new();
    let mut source_count = 0;
    let mut unmapped_count = 0;
    let mut excluded_shot_count = 0;
    let mut excluded_other_count = 0;
    for prompt in &project.prompts {
        if !seen.insert(&prompt.id) || prompt.id.is_empty() {
            return Err("Saved prompts need unique nonempty IDs before import".into());
        }
        if shot_prompt(project, prompt) {
            excluded_shot_count += 1;
            continue;
        }
        if prompt.kind != Kind::Image {
            excluded_other_count += 1;
            continue;
        }
        let Some(target) = mapping.get(&prompt.category).filter(|id| !id.is_empty()) else {
            unmapped_count += 1;
            continue;
        };
        if !categories.iter().any(|c| &c.id == target) {
            return Err(format!(
                "Choose an existing concept category for {}",
                prompt.category
            ));
        }
        let title = prompt
            .title
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if title.is_empty() {
            return Err("Give each saved image prompt a title before import".into());
        }
        groups
            .entry((target.clone(), normalized(&title)))
            .or_insert_with(|| ImportGroup {
                title,
                category_id: target.clone(),
                source_prompt_ids: vec![],
            })
            .source_prompt_ids
            .push(prompt.id.clone());
        source_count += 1;
    }
    let signature =
        serde_json::to_string(&(&project.prompts, &categories)).map_err(|e| e.to_string())?;
    Ok(ImportPlan {
        groups: groups.into_values().collect(),
        source_count,
        unmapped_count,
        excluded_shot_count,
        excluded_other_count,
        project_id: project.id.clone(),
        mapping: mapping.clone(),
        signature,
    })
}

fn stable_id(prefix: &str, parts: &[&str]) -> String {
    let mut a = 0xcbf29ce484222325u64;
    let mut b = 0x84222325cbf29ce4u64;
    for part in parts {
        for byte in (part.len() as u64)
            .to_le_bytes()
            .iter()
            .chain(part.as_bytes())
        {
            a = (a ^ u64::from(*byte)).wrapping_mul(0x100000001b3);
            b = (b ^ u64::from(*byte)).wrapping_mul(0x100000001b3);
        }
    }
    format!("{prefix}-{a:016x}{b:016x}")
}

fn unique_handle(project: &Project, title: &str, node_id: &str) -> String {
    let base = crate::mentions::handle(title);
    let base = if base.is_empty() {
        "concept".to_string()
    } else {
        base
    };
    let taken = |handle: &str| {
        project.nodes.iter().any(|n| {
            n.id != node_id
                && n.concept_kind.is_some()
                && crate::mentions::concept_handle(n) == handle
        })
    };
    if !taken(&base) {
        return base;
    }
    let suffix = stable_id("h", &[node_id]);
    let candidate = format!(
        "{}-{}",
        base.chars().take(23).collect::<String>(),
        &suffix[suffix.len() - 8..]
    );
    if !taken(&candidate) {
        return candidate;
    }
    let mut index = 2;
    loop {
        let candidate = format!("{}-{index}", base.chars().take(24).collect::<String>());
        if !taken(&candidate) {
            return candidate;
        }
        index += 1;
    }
}

pub fn apply(project: &mut Project, preview: &ImportPlan) -> Result<ImportReport, String> {
    let current = plan(project, &preview.mapping)?;
    if project.id != preview.project_id
        || current.signature != preview.signature
        || current.groups != preview.groups
    {
        return Err(
            "Saved prompts or categories changed. Review the import again before applying it."
                .into(),
        );
    }
    let mut next = project.clone();
    let mut report = ImportReport {
        source_count: preview.source_count,
        ..Default::default()
    };
    let mut assigned = BTreeSet::new();
    for group in &preview.groups {
        let mut matches: Vec<_> = next
            .nodes
            .iter()
            .filter(|n| {
                n.concept_kind.is_some()
                    && n.source_prompt_ids
                        .iter()
                        .any(|id| group.source_prompt_ids.contains(id))
            })
            .map(|n| n.id.clone())
            .collect();
        if matches.is_empty() {
            matches = next
                .nodes
                .iter()
                .filter(|n| {
                    n.concept_kind.is_some()
                        && next.concept_category_id(n) == group.category_id
                        && normalized(&n.title) == normalized(&group.title)
                })
                .map(|n| n.id.clone())
                .collect();
        }
        if matches.len() > 1 {
            return Err(format!("More than one existing concept matches {}. Resolve its source history before importing.",group.title));
        }
        let created = matches.is_empty();
        let key = if let Some(key) = matches.pop() {
            let node = next.nodes.iter().find(|n| n.id == key).unwrap();
            if next.concept_category_id(node) != group.category_id {
                return Err(format!("{} was already imported into another category. Keep that mapping or move the concept explicitly.",node.title));
            }
            key
        } else {
            let key = stable_id(
                "saved-concept",
                &[&next.id, &group.category_id, &normalized(&group.title)],
            );
            if next.nodes.iter().any(|n| n.id == key) {
                return Err("A generated concept ID conflicts with an existing node".into());
            }
            let temporary = next.add_concept_in_category(&group.category_id)?;
            let node = next.nodes.iter_mut().find(|n| n.id == temporary).unwrap();
            node.id = key.clone();
            node.title = group.title.clone();
            let handle = unique_handle(&next, &group.title, &key);
            next.nodes
                .iter_mut()
                .find(|n| n.id == key)
                .unwrap()
                .reference_name = handle;
            key
        };
        if !assigned.insert(key.clone()) {
            return Err("A previously imported concept now spans different title groups. Review its saved source history before importing.".into());
        }
        let before = next
            .nodes
            .iter()
            .find(|n| n.id == key)
            .unwrap()
            .source_prompt_ids
            .len();
        let output = next.nodes.iter_mut().find(|n| n.id == key).unwrap();
        for source in &group.source_prompt_ids {
            if !output.source_prompt_ids.contains(source) {
                output.source_prompt_ids.push(source.clone());
            }
        }
        if created {
            next.create_concept_graph(&key, ConceptWorkflow::Simple)?;
            // Prefer the latest independent source without reordering its history.
            let text = group
                .source_prompt_ids
                .iter()
                .rev()
                .filter_map(|id| next.prompts.iter().find(|p| &p.id == id))
                .find(|p| !p.needs_references)
                .or_else(|| {
                    next.prompts
                        .iter()
                        .find(|p| p.id == group.source_prompt_ids[0])
                })
                .ok_or("The selected saved source prompt is missing")?
                .text
                .clone();
            let generator = next
                .nodes
                .iter_mut()
                .find(|n| {
                    n.graph_scope.as_deref() == Some(key.as_str())
                        && n.design_role == Some(DesignRole::Generator)
                })
                .ok_or("The imported concept needs a simple image generator")?;
            generator.prompt = text;
            // Fresh graph IDs depend on source identity, not random creation order.
            let ids: BTreeMap<_, _> = next
                .nodes
                .iter()
                .filter(|n| n.graph_scope.as_deref() == Some(key.as_str()))
                .enumerate()
                .map(|(i, n)| {
                    (
                        n.id.clone(),
                        stable_id("saved-stage", &[&key, &i.to_string(), &n.title]),
                    )
                })
                .collect();
            for node in &mut next.nodes {
                if let Some(id) = ids.get(&node.id) {
                    node.id = id.clone();
                }
            }
            for (from, to) in &mut next.edges {
                if let Some(id) = ids.get(from) {
                    *from = id.clone();
                }
                if let Some(id) = ids.get(to) {
                    *to = id.clone();
                }
            }
            report.created += 1;
        } else if next
            .nodes
            .iter()
            .find(|n| n.id == key)
            .unwrap()
            .source_prompt_ids
            .len()
            > before
        {
            report.updated += 1;
        } else {
            report.existing += 1;
        }
    }
    next.validate_canvas()?;
    *project = next;
    Ok(report)
}

impl Project {
    pub fn import_saved_concepts(
        &mut self,
        mapping: &BTreeMap<String, String>,
    ) -> Result<ImportReport, String> {
        let preview = plan(self, mapping)?;
        apply(self, &preview)
    }
}
impl App {
    pub(super) fn concept_source_history(&mut self, ui: &mut egui::Ui, index: usize) {
        let Some(node) = self.p().nodes.get(index).cloned() else {
            return;
        };
        let owner = if node.concept_kind.is_some() {
            Some(node.id.clone())
        } else {
            node.graph_scope.clone()
        };
        let Some(owner) = owner else {
            return;
        };
        let Some(output) = self.p().nodes.iter().find(|n| n.id == owner).cloned() else {
            return;
        };
        if output.source_prompt_ids.is_empty() {
            return;
        }
        let sources: Vec<_> = output
            .source_prompt_ids
            .iter()
            .filter_map(|id| self.p().prompts.iter().find(|p| &p.id == id).cloned())
            .collect();
        ui.add_space(12.);
        ui.separator();
        ui.label(RichText::new(format!("Saved source prompts / {}", sources.len())).strong());
        ui.collapsing("Read source writing", |ui| {
            for prompt in &sources {
                ui.strong(&prompt.title);
                ui.label(&prompt.text);
            }
        });
        ui.label(RichText::new("Load a saved version into a generator. The original prompt and identity description stay unchanged.").small().color(Color32::from_gray(170)));
        let active_prompt = if node.design_role == Some(DesignRole::Generator) {
            Some(node.prompt.as_str())
        } else {
            self.p().edges.iter().find_map(|(from, to)| {
                if to != &owner {
                    return None;
                }
                self.p()
                    .nodes
                    .iter()
                    .find(|n| &n.id == from && n.design_role == Some(DesignRole::Generator))
                    .map(|n| n.prompt.as_str())
            })
        };
        let needs_images = active_prompt.is_some_and(|text| {
            let matching: Vec<_> = sources.iter().filter(|p| p.text == text).collect();
            !matching.is_empty() && matching.iter().all(|p| p.needs_references)
        });
        if needs_images {
            ui.colored_label(Color32::from_rgb(231,190,133),"This saved source requires reference images. Connect them as generator inputs before generation.");
        }
        let mut picked = None;
        ui.menu_button("Load saved prompt", |ui| {
            egui::ScrollArea::vertical()
                .max_height(260.)
                .show(ui, |ui| {
                    for (version, prompt) in sources.iter().enumerate() {
                        let excerpt: String = prompt.text.chars().take(96).collect();
                        if ui
                            .add(
                                egui::Button::new(format!(
                                    "{}. {} / {}\n{}",
                                    version + 1,
                                    prompt.title,
                                    if prompt.needs_references {
                                        "Needs reference images"
                                    } else {
                                        "Independent prompt"
                                    },
                                    excerpt
                                ))
                                .wrap(),
                            )
                            .clicked()
                        {
                            picked = Some(prompt.clone());
                            ui.close_menu();
                        }
                    }
                });
        });
        if let Some(prompt) = picked {
            let selected_generator =
                (node.design_role == Some(DesignRole::Generator)).then_some(node.id);
            self.open_concept_editor(&owner);
            let target =
                selected_generator.or_else(|| {
                    self.p().edges.iter().find_map(|(from, to)| {
                        (to == &owner
                            && self.p().nodes.iter().any(|n| {
                                &n.id == from && n.design_role == Some(DesignRole::Generator)
                            }))
                        .then_some(from.clone())
                    })
                });
            if let Some(target) = target {
                self.checkpoint();
                self.pm()
                    .nodes
                    .iter_mut()
                    .find(|n| n.id == target)
                    .unwrap()
                    .prompt = prompt.text;
                self.selected = Some(target);
                self.selected_edge = None;
                self.notice = if prompt.needs_references {"Loaded the saved prompt. Connect its reference images before generation. No media generated."}else{"Loaded the saved prompt into the selected generator. No media generated."}.into();
            } else {
                self.notice =
                    "Add and connect an image generator before loading a saved prompt.".into();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn prompt(id: &str, title: &str, category: &str, kind: Kind) -> PromptRecord {
        PromptRecord {
            id: id.into(),
            title: title.into(),
            category: category.into(),
            kind,
            text: format!("Exact source text for {id}"),
            sources: vec![],
            needs_references: false,
            generation: Generation::default(),
        }
    }
    fn project() -> Project {
        let mut p = Project::new("Import");
        p.prompts = vec![
            prompt("young-a", "Klaus age 14", "Characters", Kind::Image),
            prompt("young-b", " KLAUS   age 14 ", "Characters", Kind::Image),
            prompt("adult", "Klaus age 29", "Characters", Kind::Image),
            prompt("ship", "Cog", "Props and ships", Kind::Image),
            prompt("anchor", "Harbor opening", "Shot prompts", Kind::Image),
            prompt("shot", "Harbor opening", "Shot prompts", Kind::Video),
            prompt("video-source", "Harbor movement", "Locations", Kind::Video),
        ];
        p
    }
    #[test]
    fn import_groups_same_identity_keeps_every_source_and_excludes_shot_anchors() {
        let mut p = project();
        let sources = serde_json::to_string(&p.prompts).unwrap();
        let mapping = default_mapping(&p);
        let preview = plan(&p, &mapping).unwrap();
        assert_eq!(preview.source_count, 4);
        assert_eq!(preview.groups.len(), 3);
        assert_eq!(preview.excluded_shot_count, 2);
        assert_eq!(preview.excluded_other_count, 1);
        let report = apply(&mut p, &preview).unwrap();
        assert_eq!(report.created, 3);
        assert_eq!(
            p.nodes
                .iter()
                .filter(|n| n.concept_kind.is_some())
                .map(|n| n.source_prompt_ids.len())
                .sum::<usize>(),
            4
        );
        assert_eq!(serde_json::to_string(&p.prompts).unwrap(), sources);
        let young = p
            .nodes
            .iter()
            .find(|n| n.source_prompt_ids.contains(&"young-a".into()))
            .unwrap();
        assert_eq!(young.source_prompt_ids, vec!["young-a", "young-b"]);
        assert!(young.prompt.is_empty());
        assert!(p
            .nodes
            .iter()
            .any(|n| n.graph_scope.as_deref() == Some(young.id.as_str())
                && n.design_role == Some(DesignRole::Generator)
                && n.prompt == "Exact source text for young-b"));
        assert!(p
            .nodes
            .iter()
            .all(|n| !n.source_prompt_ids.contains(&"anchor".into())));
    }
    #[test]
    fn import_is_deterministic_idempotent_and_does_not_erase_edited_generators() {
        let mut a = project();
        let mut b = a.clone();
        let mapping = default_mapping(&a);
        a.import_saved_concepts(&mapping).unwrap();
        b.import_saved_concepts(&mapping).unwrap();
        assert_eq!(
            serde_json::to_string(&a).unwrap(),
            serde_json::to_string(&b).unwrap()
        );
        let original = serde_json::to_string(&a).unwrap();
        let report = a.import_saved_concepts(&mapping).unwrap();
        assert_eq!(report.created, 0);
        assert_eq!(report.existing, 3);
        assert_eq!(serde_json::to_string(&a).unwrap(), original);
        let output = a
            .nodes
            .iter()
            .find(|n| n.source_prompt_ids.contains(&"young-a".into()))
            .unwrap()
            .id
            .clone();
        a.nodes
            .iter_mut()
            .find(|n| {
                n.graph_scope.as_deref() == Some(output.as_str())
                    && n.design_role == Some(DesignRole::Generator)
            })
            .unwrap()
            .prompt = "User-edited generator".into();
        a.prompts
            .push(prompt("young-c", "Klaus age 14", "Characters", Kind::Image));
        let report = a.import_saved_concepts(&mapping).unwrap();
        assert_eq!(report.updated, 1);
        assert!(a
            .nodes
            .iter()
            .any(|n| n.graph_scope.as_deref() == Some(output.as_str())
                && n.prompt == "User-edited generator"));
    }
    #[test]
    fn stale_review_and_unknown_category_fail_without_partial_import() {
        let mut p = project();
        let mapping = default_mapping(&p);
        let preview = plan(&p, &mapping).unwrap();
        p.prompts[0].text.push_str(" changed");
        assert!(apply(&mut p, &preview).is_err());
        assert!(p.nodes.is_empty());
        let bad = BTreeMap::from([("Characters".into(), "missing".into())]);
        assert!(plan(&p, &bad).is_err());
    }
    #[test]
    fn same_title_in_different_categories_has_unique_deterministic_handles() {
        let mut a = project();
        a.prompts.push(prompt(
            "prop-klaus",
            "Klaus age 29",
            "Props and ships",
            Kind::Image,
        ));
        let mut b = a.clone();
        let mapping = default_mapping(&a);
        a.import_saved_concepts(&mapping).unwrap();
        b.import_saved_concepts(&mapping).unwrap();
        let handles: BTreeSet<_> = a
            .nodes
            .iter()
            .filter(|n| n.concept_kind.is_some())
            .map(crate::mentions::concept_handle)
            .collect();
        assert_eq!(handles.len(), 4);
        let names = |project: &Project| {
            project
                .nodes
                .iter()
                .filter(|n| n.concept_kind.is_some())
                .map(|n| (n.id.clone(), n.reference_name.clone()))
                .collect::<BTreeMap<_, _>>()
        };
        assert_eq!(names(&a), names(&b));
    }
    #[test]
    fn new_import_uses_independent_source_and_retains_both_saved_versions() {
        let mut p = Project::new("Independent source");
        let mut dependent = prompt("dependent", "Klaus age 14", "Characters", Kind::Image);
        dependent.needs_references = true;
        let independent = prompt("independent", "Klaus age 14", "Characters", Kind::Image);
        p.prompts = vec![dependent, independent];
        let originals = serde_json::to_string(&p.prompts).unwrap();
        p.import_saved_concepts(&default_mapping(&p)).unwrap();
        let output = p.nodes.iter().find(|n| n.concept_kind.is_some()).unwrap();
        assert_eq!(output.source_prompt_ids, vec!["dependent", "independent"]);
        let generator = p
            .nodes
            .iter()
            .find(|n| {
                n.graph_scope.as_deref() == Some(output.id.as_str())
                    && n.design_role == Some(DesignRole::Generator)
            })
            .unwrap();
        assert_eq!(generator.prompt, "Exact source text for independent");
        assert_eq!(serde_json::to_string(&p.prompts).unwrap(), originals);
    }
    #[test]
    fn latest_independent_source_wins_and_all_dependent_keeps_earliest_exact_source() {
        for all_dependent in [false, true] {
            let mut p = Project::new("Source preference");
            for (id, dependent) in [
                ("first", true),
                ("independent-old", all_dependent),
                ("independent-new", all_dependent),
                ("dependent-last", true),
            ] {
                let mut source = prompt(id, "Klaus age 14", "Characters", Kind::Image);
                source.needs_references = dependent;
                p.prompts.push(source);
            }
            let sources = serde_json::to_string(&p.prompts).unwrap();
            p.import_saved_concepts(&default_mapping(&p)).unwrap();
            let generator = p
                .nodes
                .iter()
                .find(|n| n.design_role == Some(DesignRole::Generator))
                .unwrap();
            assert_eq!(
                generator.prompt,
                if all_dependent {
                    "Exact source text for first"
                } else {
                    "Exact source text for independent-new"
                }
            );
            assert_eq!(serde_json::to_string(&p.prompts).unwrap(), sources);
            if all_dependent {
                assert!(p.prompts.iter().all(|p| p.needs_references));
            }
        }
    }
}
