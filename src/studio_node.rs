use super::*;
use crate::board_library::BoardCard;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    io::Write,
    process::{Command, Stdio},
    sync::mpsc,
    time::Instant,
};

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct NodeRun {
    pub(super) operation: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) batch: Option<crate::canvas_batch::BatchEntry>,
    #[serde(default)]
    pub(super) run_id: String,
    #[serde(default)]
    pub(super) status: String,
    #[serde(default)]
    pub(super) mode: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) steps: Vec<Value>,
    #[serde(default)]
    pub(super) outputs: Vec<Value>,
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Target {
    project: String,
    board: String,
    node: String,
}

#[derive(Default)]
struct Editor {
    read: Option<Value>,
    draft: Value,
    quote: Option<Value>,
    error: String,
    pending: Option<(String, mpsc::Receiver<Result<Value, String>>)>,
    next_poll: Option<Instant>,
    last_progress: Option<Value>,
    unchanged_polls: u32,
    preview: Option<String>,
    library_id: String,
    recovery_id: String,
    scope: String,
    pending_mention: Option<(egui::Id, std::ops::Range<usize>)>,
}
#[derive(Default)]
pub(super) struct NodeControls {
    editors: BTreeMap<Target, Editor>,
    inspected: Option<Target>,
}

fn remote(action: &Value) -> Result<Value, String> {
    if action["action"] == "add_concept_reference" {
        let socket = action["socket"].as_str().ok_or("The native bridge path is missing.")?;
        let out = Command::new("node")
            .arg(platform::resource("scripts/storycraft-mcp.mjs"))
            .args(["--socket", socket, "--call", "canvas.add_concept_reference"])
            .arg(action["params"].to_string())
            .output().map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().chars().take(500).collect());
        }
        return serde_json::from_slice(&out.stdout).map_err(|e| format!("Invalid Studio response: {e}"));
    }
    let script = platform::resource("scripts/studio-node.mjs");
    let server = std::env::var("STORYCRAFT_CANVAS_SERVER").unwrap_or_else(|_| "bfl-studio".into());
    let mut child = Command::new("node")
        .arg(script)
        .arg(server)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    {
        let mut stdin = child.stdin.take().ok_or("Cannot open Studio request")?;
        serde_json::to_writer(&mut stdin, action).map_err(|e| e.to_string())?;
        stdin.flush().map_err(|e| e.to_string())?;
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr)
            .trim()
            .chars()
            .take(500)
            .collect());
    }
    serde_json::from_slice(&out.stdout).map_err(|e| format!("Invalid Studio response: {e}"))
}

impl Editor {
    fn start(&mut self, target: &Target, mut args: Value, ctx: &egui::Context) {
        if self.pending.is_some() {
            return;
        }
        args["projectId"] = json!(target.board);
        args["nodeId"] = json!(target.node);
        self.error.clear();
        let (send, recv) = mpsc::channel();
        self.pending = Some((args["action"].as_str().unwrap_or_default().to_owned(), recv));
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = send.send(remote(&args));
            ctx.request_repaint();
        });
    }
}

fn active(status: &str) -> bool {
    matches!(
        status,
        "pending"
            | "submitted"
            | "queued"
            | "running"
            | "processing"
            | "in_progress"
            | "active"
            | "starting"
    )
}

fn poll_backoff(previous: Option<&Value>, progress: &Value, unchanged: u32) -> (u32, Duration) {
    let unchanged = if previous == Some(progress) {
        unchanged.saturating_add(1)
    } else {
        0
    };
    (
        unchanged,
        Duration::from_secs(30 * (1_u64 << unchanged.min(2))),
    )
}
fn field_name(name: &str) -> String {
    let mut label = String::new();
    for (i, c) in name.chars().enumerate() {
        if i == 0 {
            label.extend(c.to_uppercase());
        } else if c.is_uppercase() {
            label.push(' ');
            label.extend(c.to_lowercase());
        } else {
            label.push(c);
        }
    }
    label
}

fn settings_field(
    ui: &mut egui::Ui,
    name: &str,
    schema: &Value,
    value: &mut Value,
    inputs: &[(String, String)],
) {
    let title = field_name(name);
    if let Some(items) = schema["enum"].as_array() {
        let mut choice = value.as_str().unwrap_or("").to_string();
        ui.label(&title);
        egui::ComboBox::from_id_salt(name)
            .width(ui.available_width())
            .selected_text(if choice.is_empty() {
                "Default"
            } else {
                &choice
            })
            .show_ui(ui, |ui| {
                for v in items.iter().filter_map(Value::as_str) {
                    if ui.selectable_value(&mut choice, v.into(), v).changed() {
                        *value = json!(v);
                    }
                }
            });
        return;
    }
    match schema["type"].as_str().unwrap_or("string") {
        "object" => {
            ui.collapsing(title, |ui| {
                if let Some(fields) = schema["properties"].as_object() {
                    for (key, field) in fields {
                        let mut entry = value.get(key).cloned().unwrap_or(Value::Null);
                        let before = entry.clone();
                        ui.push_id(key, |ui| settings_field(ui, key, field, &mut entry, inputs));
                        if before != entry {
                            value[key] = entry;
                        }
                    }
                } else {
                    let mut entries = value.as_object().cloned().unwrap_or_default();
                    let before = entries.clone();
                    for (k, v) in entries.iter_mut() {
                        ui.push_id(k, |ui| {
                            settings_field(
                                ui,
                                k,
                                &json!({"type":if v.is_boolean(){"boolean"}else{"string"}}),
                                v,
                                inputs,
                            )
                        });
                    }
                    let field = ui.make_persistent_id(("new-setting", name));
                    let mut key = ui.data_mut(|d| d.get_temp::<String>(field).unwrap_or_default());
                    ui.add(interface::line_edit(&mut key).hint_text("Setting name"));
                    if ui
                        .add_enabled(!key.trim().is_empty(), egui::Button::new("Add setting"))
                        .clicked()
                    {
                        entries.entry(key.trim().to_owned()).or_insert(json!(""));
                        key.clear();
                    }
                    ui.data_mut(|d| d.insert_temp(field, key));
                    if before != entries {
                        *value = Value::Object(entries);
                    }
                }
            });
        }
        "array" if name == "inputs" => {
            ui.collapsing("Reference inputs", |ui| {
                let mut ids: Vec<String> = value
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect();
                let old = ids.clone();
                for (i, id) in old.iter().enumerate() {
                    let label = inputs
                        .iter()
                        .find(|(k, _)| k == id)
                        .map(|(_, n)| n.as_str())
                        .unwrap_or(id);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(label);
                        if i > 0 && interface::control_button(ui, "Up").clicked() {
                            ids.swap(i - 1, i);
                        }
                        if interface::control_button(ui, "Remove").clicked() {
                            ids.retain(|x| x != id);
                        }
                    });
                }
                ui.menu_button("Add reference", |ui| {
                    egui::ScrollArea::vertical()
                        .max_height(240.)
                        .show(ui, |ui| {
                            for (id, name) in inputs {
                                if !ids.contains(id) && ui.button(name).clicked() {
                                    ids.push(id.clone());
                                    ui.close_menu();
                                }
                            }
                        });
                });
                if old != ids {
                    *value = json!(ids);
                }
            });
        }
        "boolean" => {
            let mut v = value
                .as_bool()
                .or(schema["default"].as_bool())
                .unwrap_or(false);
            if ui.checkbox(&mut v, title).changed() {
                *value = json!(v);
            }
        }
        "integer" | "number" => {
            ui.label(title);
            let mut v = value
                .as_f64()
                .or(schema["default"].as_f64())
                .unwrap_or(schema["minimum"].as_f64().unwrap_or(0.));
            let integer = schema["type"] == "integer";
            let mut control = egui::DragValue::new(&mut v).range(
                schema["minimum"].as_f64().unwrap_or(-1e8)
                    ..=schema["maximum"].as_f64().unwrap_or(1e8),
            );
            if integer {
                control = control.fixed_decimals(0);
            }
            if ui.add(control).changed() {
                *value = if integer { json!(v as i64) } else { json!(v) };
            }
        }
        _ => {
            ui.label(title);
            let mut v = value.as_str().unwrap_or_default().to_owned();
            let edit = if name == "prompt" {
                interface::text_area(&mut v).desired_rows(12)
            } else if matches!(name, "text" | "camera" | "sheetInstruction") {
                interface::text_area(&mut v).desired_rows(3)
            } else {
                interface::line_edit(&mut v)
            };
            if ui.add(edit.desired_width(f32::INFINITY)).changed() {
                *value = json!(v);
            }
        }
    }
}

fn fill_missing_aliases(cards: &mut [BoardCard], aliases: &serde_json::Map<String, Value>) -> bool {
    let mut changed = false;
    for card in cards {
        if card.alias.as_deref().unwrap_or_default().is_empty() {
            if let Some(alias) = aliases.get(&card.id).and_then(Value::as_str).filter(|a| !a.is_empty()) {
                card.alias = Some(alias.to_owned());
                changed = true;
            }
        }
    }
    changed
}

impl App {
    pub(super) fn poll_studio_nodes(&mut self, ctx: &egui::Context) {
        let mut alias_updates = Vec::new();
        for (key, editor) in &mut self.ui.studio_nodes.editors {
            let Some(card) = self
                .w
                .projects
                .iter_mut()
                .find(|p| p.id == key.project)
                .and_then(|p| {
                    p.board_library
                        .boards
                        .iter_mut()
                        .find(|b| b.id == key.board)
                })
                .and_then(|b| b.cards.iter_mut().find(|c| c.id == key.node))
            else {
                continue;
            };
            if let Some((action, rx)) = &editor.pending {
                let response = match rx.try_recv() {
                    Ok(v) => Some(v),
                    Err(mpsc::TryRecvError::Empty) => None,
                    Err(_) => Some(Err("Studio worker closed.".into())),
                };
                if let Some(response) = response {
                    let action = action.clone();
                    editor.pending = None;
                    match response {
                        Err(e) => {
                            editor.error = e;
                            editor.pending_mention = None;
                            editor.next_poll = None;
                            editor.quote = None;
                        }
                        Ok(r) if action == "add_concept_reference" => {
                            let range = editor.pending_mention.take();
                            if let (true, Some((editor_id, range)), Some(alias), Some(reference), Some(revision), Some(prompt)) = (
                                r["projectId"] == key.board && r["cached"] == true,
                                range, r["alias"].as_str(), r["reference_id"].as_str(), r["revision"].as_u64(), editor.draft["prompt"].as_str(),
                            ) {
                                let mut text = prompt.to_owned();
                                if text.get(range.clone()).is_some() {
                                    let cursor = crate::mentions::insert_mention(&mut text, range, alias);
                                    let mut state = egui::text_edit::TextEditState::load(ctx, editor_id).unwrap_or_default();
                                    state.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(cursor))));
                                    state.store(ctx, editor_id);
                                    editor.draft["prompt"] = json!(text);
                                    let inputs = editor.draft["inputs"].as_array().cloned().unwrap_or_default();
                                    let mut inputs = inputs;
                                    if !inputs.iter().any(|input| input == reference) { inputs.push(json!(reference)); }
                                    editor.draft["inputs"] = json!(inputs);
                                    if let Some(read) = &mut editor.read { read["revision"] = json!(revision); }
                                    editor.quote = None;
                                }
                            } else {
                                editor.error = r["recovery"].as_str().unwrap_or("The canvas reference could not be attached. Refresh the node and try again.").into();
                            }
                        }
                        Ok(r) if r["projectId"] != key.board || r["nodeId"] != key.node => {
                            editor.error = "Studio returned a different canvas node.".into();
                        }
                        Ok(r) => match action.as_str() {
                            "quote" if r["mode"] == editor.scope => editor.quote = Some(r),
                            "quote" => editor.quote = None,
                            "run" | "status" => {
                                let run_id = r["runId"].as_str().unwrap_or_default();
                                let run = if action == "run" {
                                    card.runs.last_mut()
                                } else {
                                    card.runs
                                        .iter_mut()
                                        .find(|x| x.run_id == run_id || x.run_id.is_empty())
                                };
                                if let Some(run) = run {
                                    run.run_id = run_id.into();
                                    if let Some(steps) = r["steps"].as_array() {
                                        run.steps = steps.clone();
                                    }
                                    run.status = r["status"].as_str().unwrap_or("submitted").into();
                                    if let Some(outputs) = r["outputs"].as_array() {
                                        run.outputs = outputs.clone();
                                    }
                                    if let Some(batch) = &mut run.batch {
                                        batch.error.clear();
                                    }
                                    let progress = json!({"status":run.status,"outputs":run.outputs,"steps":run.steps});
                                    let (unchanged, delay) = poll_backoff(
                                        editor.last_progress.as_ref(),
                                        &progress,
                                        editor.unchanged_polls,
                                    );
                                    editor.unchanged_polls = unchanged;
                                    editor.last_progress = Some(progress);
                                    editor.next_poll =
                                        active(&run.status).then(|| Instant::now() + delay);
                                }
                            }
                            _ => {
                                let selected = r["selected"].as_str().map(str::to_owned);
                                if selected != card.selected_asset {
                                    card.local_asset = None;
                                    card.selected_asset = selected;
                                }
                                if let Some(name) = r["node"]["name"].as_str() {
                                    card.name = name.into();
                                }
                                if let Some(text) =
                                    r["node"]["text"].as_str().or(r["node"]["prompt"].as_str())
                                {
                                    card.text = text.into();
                                }
                                if let Some(inputs) = r["node"]["inputs"].as_array() {
                                    card.inputs = inputs
                                        .iter()
                                        .filter_map(|v| v.as_str().map(str::to_owned))
                                        .collect();
                                }
                                if let Some(aliases) = r["aliases"].as_object() {
                                    alias_updates.push((key.project.clone(),key.board.clone(),aliases.clone()));
                                }
                                editor.draft = r["settings"].clone();
                                editor.read = Some(r);
                                editor.quote = None;
                            }
                        },
                    }
                }
            }
            if editor.pending.is_none() && editor.next_poll.is_some_and(|t| Instant::now() >= t) {
                editor.next_poll = None;
                if let Some(run) = card.runs.last().filter(|r| !r.run_id.is_empty()) {
                    editor.start(key, json!({"action":"status","runId":run.run_id,"mode":if run.mode.is_empty(){"node"}else{&run.mode}}), ctx);
                }
            }
        }
        let mut changed = false;
        for (project,board,aliases) in alias_updates {
            if let Some(b) = self.w.projects.iter_mut().find(|p|p.id==project)
                .and_then(|p|p.board_library.boards.iter_mut().find(|b|b.id==board)) {
                changed |= fill_missing_aliases(&mut b.cards,&aliases);
            }
        }
        if changed { self.save(); }
    }

    pub(super) fn review_canvas_rerun(&mut self, board: &str, node: &str) {
        let target = Target { project: self.p().id.clone(), board: board.into(), node: node.into() };
        let editor = self.ui.studio_nodes.editors.entry(target).or_default();
        editor.scope = "all".into();
        editor.quote = None;
        self.open_production_details();
    }

    pub(super) fn studio_node_inspector(
        &mut self,
        ui: &mut egui::Ui,
        board: &str,
        card: &BoardCard,
    ) {
        let key = Target {
            project: self.p().id.clone(),
            board: board.into(),
            node: card.id.clone(),
        };
        let state = &mut self.ui.studio_nodes;
        if state.inspected.as_ref() != Some(&key) {
            state.inspected = Some(key.clone());
            match card.kind.as_str() {
                "image" | "sheet" => self.ui.shot_media = interface::ShotMedia::Image,
                "video" => self.ui.shot_media = interface::ShotMedia::Video,
                _ => {}
            }
        }
        ui.add(egui::Label::new(RichText::new(&card.name).size(17.).strong()).truncate())
            .on_hover_text(&card.name);
        ui.separator();
        if card.kind == "audio" {
            egui::ScrollArea::vertical().id_salt(("studio_audio", board, &card.id))
                .show(ui, |ui| self.canvas_audio_editor(ui, board, card));
        } else {
            self.studio_node_editor(ui, board, card, key);
        }
    }

    fn studio_node_editor(&mut self, ui: &mut egui::Ui, board: &str, card: &BoardCard, key: Target) {
        let inputs = self
            .p()
            .board_library
            .boards
            .iter()
            .find(|b| b.id == board)
            .map(|b| {
                b.cards
                    .iter()
                    .filter(|c| c.id != card.id)
                    .map(|c| (c.id.clone(), c.name.clone()))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let missing_aliases=self.p().board_library.boards.iter().find(|b|b.id==board)
            .is_some_and(|b|b.cards.iter().any(|c|c.kind!="text" && c.alias.as_deref().unwrap_or_default().is_empty()));
        let mentions:Vec<_>=self.p().board_library.boards.iter().find(|b|b.id==board).into_iter()
            .flat_map(|b|&b.cards).filter(|c|c.id!=card.id)
            .filter_map(|c|c.alias.as_ref().filter(|a|!a.is_empty()).map(|alias|(c.id.clone(),c.name.clone(),alias.clone()))).collect();
        let concept_mentions: Vec<_> = self.p().nodes.iter().rev()
            .filter(|n| n.concept_kind.is_some())
            .filter_map(|n| {
                let alias = crate::mentions::concept_handle(n);
                let asset = self.p().selected_concept_variant(&n.id, None).ok().flatten()?;
                let bound = asset.remote_asset_id.is_some() || n.bfl_library.iter().any(|binding| {
                    binding.status == "mcp_bound" && binding.variant_asset_id == asset.id
                });
                (bound && asset.sha256.is_some() && crate::mentions::valid_handle(&alias)
                    && !mentions.iter().any(|(_, _, current)| current == &alias))
                    .then(|| (n.id.clone(), n.title.clone(), alias))
            }).collect();
        let socket = self.root.join("storycraft.sock");
        let asset = card.local_asset.as_ref().or_else(|| {
            card.selected_asset.as_ref().and_then(|rid| {
                self.p()
                    .assets
                    .iter()
                    .find(|a| a.remote_asset_id.as_ref() == Some(rid))
                    .map(|a| &a.id)
            })
        });
        let concept = card
            .local_concept
            .as_ref()
            .and_then(|id| {
                self.p()
                    .nodes
                    .iter()
                    .position(|n| &n.id == id && n.concept_kind.is_some())
            })
            .or_else(|| {
                asset.and_then(|id| {
                    self.p()
                        .nodes
                        .iter()
                        .position(|n| n.concept_kind.is_some() && n.asset.as_ref() == Some(id))
                })
            });
        let scroll = egui::ScrollArea::vertical().id_salt(("studio-node", board, &card.id));
        let preview = self.ui.studio_nodes.editors.get(&key)
            .and_then(|editor| editor.preview.clone())
            .or_else(|| card.selected_asset.clone());
        let key_id = (&key.project, board, &card.id);
        let mut request = None;
        let studio_concepts = self.viewing_studio_concepts();
        if let Some(index) = concept.filter(|_| studio_concepts) {
            if interface::control_button(ui, "Edit linked concept").clicked() {
                let id = self.p().nodes[index].id.clone();
                self.ui.story.graph = false;
                self.open_concept_editor(&id);
                return;
            }
        }
        scroll.show(ui, |ui| {
        if let Some(asset_id) = preview.as_deref() {
            let local = (card.selected_asset.as_deref() == Some(asset_id))
                .then_some(card.local_asset.as_deref()).flatten();
            let kind = self.ui.studio_nodes.editors.get(&key)
                .and_then(|editor| editor.read.as_ref())
                .and_then(|read| read["outputs"].as_array())
                .and_then(|outputs| outputs.iter().find(|o| o["assetId"].as_str() == Some(asset_id)))
                .and_then(|o| o["kind"].as_str())
                .unwrap_or(&card.kind).to_owned();
            self.canvas_output_media(ui, board, &card.id, asset_id, &kind, local);
            ui.add_space(8.);
        }
        let editor = self.ui.studio_nodes.editors.entry(key.clone()).or_default();
        if editor.scope.is_empty() {
            editor.scope = "node".into();
            editor.quote = None;
        }
        {
            if !editor.error.is_empty() {
                ui.colored_label(egui::Color32::LIGHT_RED, &editor.error);
            }
            let busy = editor.pending.is_some();
            if busy {
                let action = &editor.pending.as_ref().unwrap().0;
                ui.weak(if action == "read" {
                    "Loading node settings…".into()
                } else {
                    format!("Studio · {action}")
                });
            }
            if editor.read.is_none() && !busy && editor.error.is_empty() && !cfg!(test) {
                request = Some(json!({"action":"read","includeAliases":missing_aliases}));
            }
            let read = editor.read.as_ref();
            let version = read.and_then(|r| r["revision"].as_u64());
            let dirty = read.is_some_and(|r| r["settings"] != editor.draft);
            ui.add_enabled_ui(!busy,|ui|{
                if !editor.error.is_empty() && ui.button("Retry loading node").clicked() {
                    request=Some(json!({"action":"read","includeAliases":missing_aliases}));
                }
                if let Some(read)=read{
                    if let Some(schema) = read["schema"]["properties"].as_object() {
                        let editable = read["generatable"] == true || card.kind == "text";
                        if !editable {
                            ui.weak("Supplied media. Enable regeneration under Advanced to create a new take.");
                        }
                        for field in ["prompt", "text", "sheetInstruction"].into_iter().filter(|field| editable && schema.contains_key(*field)) {
                            if field == "prompt" {
                                ui.label(if card.kind == "video" { "Video prompt" } else { "Image prompt" });
                                let mut text = editor.draft[field].as_str().unwrap_or_default().to_owned();
                                let editor_id = ui.make_persistent_id((key_id, field));
                                match crate::mentions::canvas_prompt_editor(ui, &mut text, editor_id, &mentions, &concept_mentions) {
                                    Some(crate::mentions::CanvasPromptReference::Card(id)) => {
                                        let mut ordered = editor.draft["inputs"].as_array().cloned().unwrap_or_default();
                                        if !ordered.iter().any(|input| input.as_str() == Some(&id)) {
                                            ordered.push(json!(id));
                                            editor.draft["inputs"] = json!(ordered);
                                        }
                                        editor.quote = None;
                                    }
                                    Some(crate::mentions::CanvasPromptReference::Concept { id: concept_id, range }) => {
                                        editor.pending_mention = Some((editor_id, range));
                                        request = Some(json!({"action":"add_concept_reference","socket":socket,"params":{
                                            "project_id":key.project,"canvas_id":board,"concept_id":concept_id,"operation_id":id(),"expected_revision":version,
                                        }}));
                                    }
                                    None => {}
                                }
                                if text != editor.draft[field].as_str().unwrap_or_default() {
                                    editor.draft[field] = json!(text);
                                    editor.quote = None;
                                }
                            } else {
                                let mut value = editor.draft[field].clone();
                                settings_field(ui, field, &schema[field], &mut value, &inputs);
                                if value != editor.draft[field] {
                                    editor.draft[field] = value;
                                    editor.quote = None;
                                }
                            }
                        }
                        egui::CollapsingHeader::new("Advanced")
                            .id_salt((key_id, "settings")).show(ui, |ui| {
                                if ui.button(if dirty {"Discard edits and reload"} else {"Refresh node"}).clicked() {
                                    request=Some(json!({"action":"read","includeAliases":missing_aliases}));
                                }
                                if read["generatable"] != true && matches!(card.kind.as_str(),"image"|"video"|"sheet"|"tool")
                                    && ui.add_enabled(!dirty,egui::Button::new("Enable regeneration on this node")).clicked()
                                {
                                    request=Some(json!({"action":"save","settings":{"supplied":false},"operationId":id(),"expectedRevision":version}));
                                }
                                ui.horizontal_wrapped(|ui| {
                                    ui.label("Run scope");
                                    egui::ComboBox::from_id_salt((key_id,"scope"))
                                        .selected_text(match editor.scope.as_str(){"all"=>"Entire canvas","downstream"=>"From this node",_=>"This node"})
                                        .show_ui(ui, |ui| {
                                            for (v,label) in [("node","This node"),("downstream","From this node")] {
                                                if ui.selectable_value(&mut editor.scope,v.into(),label).changed(){editor.quote=None;}
                                            }
                                        });
                                });
                                for (field, definition) in schema {
                                    if matches!(field.as_str(), "prompt" | "text" | "sheetInstruction") { continue; }
                                    let mut value = editor.draft[field].clone();
                                    ui.push_id((key_id, field), |ui| settings_field(ui, field, definition, &mut value, &inputs));
                                    if value != editor.draft[field] {
                                        editor.draft[field] = value;
                                        editor.quote = None;
                                    }
                                }
                            });
                    }
                    if editor.draft != read["settings"] && ui.button("Save changes").clicked() {
                        let patch = editor.draft.as_object().into_iter().flatten()
                            .filter(|(k,v)| read["settings"].get(*k) != Some(*v))
                            .map(|(k,v)| (k.clone(),v.clone())).collect::<serde_json::Map<_,_>>();
                        request = Some(json!({"action":"save","expectedRevision":version,"settings":patch,"operationId":id()}));
                    }
                    let changes=editor.draft!=read["settings"];
                    if editor.scope == "all" {
                        ui.weak("Scope: entire canvas");
                        if interface::control_button(ui, "Return to this node").clicked() {
                            editor.scope = "node".into();
                            editor.quote = None;
                        }
                    }
                    if editor.scope=="node" && read["generatable"]!=true {
                        // Supplied media has no paid action until explicitly enabled above.
                    } else if let Some(q)=&editor.quote {
                        let credits=q["maxCredits"].as_f64().unwrap_or(0.);
                        let steps=q["steps"].as_array().map(Vec::len).unwrap_or(0);
                        ui.label(format!("{steps} steps · {} waiting",q["waiting"]));
                        let label=match editor.scope.as_str(){"all"=>"Run entire canvas","downstream"=>"Run from this node",_=>"Regenerate"};
                        if ui.add_enabled(!changes,interface::primary_button(&format!("{label} · {credits} credits"))).clicked(){
                            request=Some(json!({"action":"run","mode":editor.scope,"approvedQuote":q,"operationId":id()}));
                        }
                    }else if ui.add_enabled(!changes,interface::primary_button(match editor.scope.as_str(){"all"=>"Quote entire canvas","downstream"=>"Quote downstream steps",_=>"Regenerate…"})).clicked(){
                        request=Some(json!({"action":"quote","mode":editor.scope,"fresh":true}));
                    }
                    ui.separator();ui.strong("Outputs");
                    let mut outputs=Vec::new();
                    for (i,run) in card.runs.iter().enumerate().rev(){
                        ui.horizontal_wrapped(|ui|{
                            ui.label(format!("Run {} · {}",i+1,run.status));
                            if !run.run_id.is_empty() && interface::control_button(ui, "Check status").clicked(){request=Some(json!({"action":"status","runId":run.run_id,"mode":if run.mode.is_empty(){"node"}else{&run.mode}}));}
                        });
                        if run.run_id.is_empty(){
                            ui.label(format!("Operation {}",run.operation));
                            ui.add(interface::line_edit(&mut editor.recovery_id).hint_text("Recover by run ID"));
                            if ui.add_enabled(uuid::Uuid::parse_str(&editor.recovery_id).is_ok(),egui::Button::new("Check run")).clicked(){request=Some(json!({"action":"status","runId":editor.recovery_id}));}
                        }
                        if run.steps.len()>1 {
                            ui.collapsing(format!("{} run steps",run.steps.len()),|ui|{
                                for step in &run.steps{
                                    let id=step["nodeId"].as_str().unwrap_or_default();
                                    let label=inputs.iter().find(|(i,_)|i==id).map(|(_,n)|n.as_str()).unwrap_or(&card.name);
                                    ui.label(format!("{} · {}",label,step["status"].as_str().unwrap_or_default()));
                                }
                            });
                        }
                        for o in &run.outputs{outputs.push((o,Some(run.run_id.as_str())));}
                    }
                    for o in read["outputs"].as_array().into_iter().flatten(){outputs.push((o,None));}
                    let mut seen=std::collections::BTreeSet::new();
                    for (o,run) in outputs {
                        let Some(asset)=o["assetId"].as_str() else{continue};
                        if !seen.insert(asset){continue;}
                        let chosen=read["selected"]==asset;
                        ui.horizontal_wrapped(|ui|{
                            let label=o["label"].as_str().unwrap_or(&card.kind);
                            if ui.selectable_label(editor.preview.as_deref()==Some(asset),format!("{label} · {}",asset.get(..8).unwrap_or(asset))).on_hover_text(asset).clicked(){editor.preview=Some(asset.into());}
                            if chosen{ui.weak("Selected");}
                            else if ui.add_enabled(!changes,egui::Button::new("Use on node")).clicked(){
                                request=Some(json!({"action":"select","assetId":asset,"runId":run,"expectedRevision":version,"operationId":id()}));
                            }
                        });
                    }
                    if read["node"]["supplied"]==true || card.kind=="audio" {
                        ui.collapsing("Replace with Library asset", |ui| {
                        ui.add(interface::line_edit(&mut editor.library_id).desired_width(f32::INFINITY).hint_text("Library asset ID"));
                        if ui.add_enabled(!changes&&uuid::Uuid::parse_str(editor.library_id.trim()).is_ok(),egui::Button::new("Use library asset")).clicked(){
                            request=Some(json!({"action":"select","libraryAsset":true,"assetId":editor.library_id.trim(),"operationId":id(),"expectedRevision":version}));
                        }
                        });
                    }
                }
            });
        }
        if let Some(index) = concept.filter(|_| !studio_concepts) {
            ui.collapsing("Linked concept", |ui| self.concept_inspector(ui, index));
        }
        if let Some(shot) = card
            .local_shot
            .as_ref()
            .and_then(|id| self.p().shots.iter().find(|s| &s.id == id))
        {
            let scene = shot.scene.clone();
            let id = shot.id.clone();
            if ui.button("Open storyboard shot").clicked() {
                self.collection = self
                    .p()
                    .scenes
                    .iter()
                    .find(|s| s.id == scene)
                    .map(|s| s.collection.clone())
                    .unwrap_or_default();
                self.selected_shot = Some(id);
                self.selected_scene = None;
                self.page = Page::Storyboard;
                self.ui.storyboard_view = interface::StoryboardView::Generations;
            }
        }
        });
        if let Some(args) = request {
            if args["action"] == "run" {
                let target = self
                    .pm()
                    .board_library
                    .boards
                    .iter_mut()
                    .find(|b| b.id == board)
                    .and_then(|b| b.cards.iter_mut().find(|c| c.id == card.id))
                    .unwrap();
                target.runs.push(NodeRun {
                    operation: args["operationId"].as_str().unwrap().into(),
                    status: "Submitting".into(),
                    mode: args["mode"].as_str().unwrap_or("node").into(),
                    ..Default::default()
                });
                if !self.save() {
                    target_last_error(self, &key);
                    return;
                }
            }
            let editor = self.ui.studio_nodes.editors.get_mut(&key).unwrap();
            editor.quote = None;
            editor.start(&key, args, ui.ctx());
        }

    }
}

fn target_last_error(app: &mut App, key: &Target) {
    if let Some(editor) = app.ui.studio_nodes.editors.get_mut(key) {
        editor.error = "Could not save the generation operation locally.".into();
    }
}

#[cfg(test)]
mod alias_compatibility_tests {
    use super::*;

    #[test]
    fn unchanged_studio_progress_uses_bounded_backoff_and_progress_resets_it() {
        let progress = json!({"status":"submitted","outputs":[]});
        assert_eq!(poll_backoff(None, &progress, 0).1.as_secs(), 30);
        let (count, delay) = poll_backoff(Some(&progress), &progress, 0);
        assert_eq!((count, delay.as_secs()), (1, 60));
        assert_eq!(
            poll_backoff(Some(&progress), &progress, count).1.as_secs(),
            120
        );
        assert_eq!(
            poll_backoff(Some(&progress), &progress, u32::MAX)
                .1
                .as_secs(),
            120
        );
        let changed = json!({"status":"ready","outputs":["take"]});
        assert_eq!(poll_backoff(Some(&progress), &changed, 99).1.as_secs(), 30);
        assert!(!active("ready"));
    }

    #[test]
    fn old_saved_board_gains_only_missing_aliases() {
        let old = json!({"id":"b","title":"Board","groups":[],"cards":[
            {"id":"rig","kind":"image","name":"Rigging","xy":[21.,53.],"inputs":["a"],"text":"Local note"},
            {"id":"a","kind":"video","name":"Anchor","xy":[-10.,12.],"alias":"existing"}
        ]});
        let mut board:crate::board_library::Board=serde_json::from_value(old).unwrap();
        let before=serde_json::to_value(&board).unwrap();
        let aliases=json!({"rig":"storm-rig","a":"different","another":"outside"});
        assert!(fill_missing_aliases(&mut board.cards,aliases.as_object().unwrap()));
        let mut expected=before;
        expected["cards"][0]["alias"]=json!("storm-rig");
        assert_eq!(serde_json::to_value(&board).unwrap(),expected);
        assert!(!fill_missing_aliases(&mut board.cards,aliases.as_object().unwrap()));
    }
}
