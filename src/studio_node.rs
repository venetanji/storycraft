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
    #[serde(default)]
    pub(super) run_id: String,
    #[serde(default)]
    pub(super) status: String,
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
    preview: Option<String>,
    library_id: String,
    recovery_id: String,
}
#[derive(Default)]
pub(super) struct NodeControls {
    editors: BTreeMap<Target, Editor>,
}

fn remote(action: &Value) -> Result<Value, String> {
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
                        if i > 0 && ui.small_button("Up").clicked() {
                            ids.swap(i - 1, i);
                        }
                        if ui.small_button("Remove").clicked() {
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
            let edit = if matches!(name, "text" | "prompt" | "camera" | "sheetInstruction") {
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

impl App {
    pub(super) fn poll_studio_nodes(&mut self, ctx: &egui::Context) {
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
                            editor.next_poll = None;
                            editor.quote = None;
                        }
                        Ok(r) if r["projectId"] != key.board || r["nodeId"] != key.node => {
                            editor.error = "Studio returned a different canvas node.".into();
                        }
                        Ok(r) => match action.as_str() {
                            "quote" => editor.quote = Some(r),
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
                                    run.status = r["status"].as_str().unwrap_or("submitted").into();
                                    if let Some(outputs) = r["outputs"].as_array() {
                                        run.outputs = outputs.clone();
                                    }
                                    editor.next_poll = (action == "run" || active(&run.status))
                                        .then(|| Instant::now() + Duration::from_secs(4));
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
                    editor.start(key, json!({"action":"status","runId":run.run_id}), ctx);
                }
            }
        }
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
        let key_id = (&key.project, board, &card.id);
        let mut request = None;
        let mut media = None;
        let editor = self.ui.studio_nodes.editors.entry(key.clone()).or_default();
        ui.heading(&card.name);
        ui.weak(format!("Studio · {}", card.kind));
        {
            if !editor.error.is_empty() {
                ui.colored_label(egui::Color32::LIGHT_RED, &editor.error);
            }
            let busy = editor.pending.is_some();
            if busy {
                ui.weak(format!("Studio · {}", editor.pending.as_ref().unwrap().0));
            }
            if editor.read.is_none() && !busy && editor.error.is_empty() && !cfg!(test) {
                request = Some(json!({"action":"read"}));
            }
            let read = editor.read.as_ref();
            let version = read.and_then(|r| r["revision"].as_u64());
            let dirty = read.is_some_and(|r| r["settings"] != editor.draft);
            ui.add_enabled_ui(!busy,|ui|{
                if ui.button(if dirty {"Discard edits and reload"}else{"Refresh node"}).clicked(){request=Some(json!({"action":"read"}));}
                if let Some(read)=read{
                    ui.collapsing("Node settings",|ui|{
                    if let Some(schema)=read["schema"]["properties"].as_object(){
                        for (k,s) in schema{
                            let mut v=editor.draft.get(k).cloned().unwrap_or(Value::Null);
                            let before=v.clone();
                            ui.push_id((key_id,k),|ui| settings_field(ui,k,s,&mut v,&inputs));
                            if v!=before{editor.draft[k]=v;editor.quote=None;}
                        }
                    }
                    let changes=editor.draft!=read["settings"];
                    if ui.add_enabled(changes,egui::Button::new("Save node settings")).clicked(){
                        let patch=editor.draft.as_object().into_iter().flatten().filter(|(k,v)|read["settings"].get(*k)!=Some(*v)).map(|(k,v)|(k.clone(),v.clone())).collect::<serde_json::Map<_,_>>();
                        request=Some(json!({"action":"save","expectedRevision":version,"settings":patch,"operationId":id()}));
                    }
                    });
                    let changes=editor.draft!=read["settings"];
                    if read["generatable"]==true{
                        ui.separator();
                        if let Some(q)=&editor.quote {
                            let credits=q["maxCredits"].as_f64().unwrap_or(0.);
                            if ui.button(format!("Generate · {credits} credits")).clicked(){request=Some(json!({"action":"run","approvedQuote":q,"operationId":id()}));}
                        }else if ui.add_enabled(!changes,egui::Button::new("Generate new take…")).clicked(){request=Some(json!({"action":"quote","fresh":true}));}
                    }
                    ui.separator();ui.strong("Outputs");
                    let mut outputs=Vec::new();
                    for (i,run) in card.runs.iter().enumerate().rev(){
                        ui.horizontal_wrapped(|ui|{
                            ui.label(format!("Run {} · {}",i+1,run.status));
                            if !run.run_id.is_empty() && ui.small_button("Check status").clicked(){request=Some(json!({"action":"status","runId":run.run_id}));}
                        });
                        if run.run_id.is_empty(){
                            ui.label(format!("Operation {}",run.operation));
                            ui.add(interface::line_edit(&mut editor.recovery_id).hint_text("Recover by run ID"));
                            if ui.add_enabled(uuid::Uuid::parse_str(&editor.recovery_id).is_ok(),egui::Button::new("Check run")).clicked(){request=Some(json!({"action":"status","runId":editor.recovery_id}));}
                        }
                        for o in &run.outputs{outputs.push((o,Some(run.run_id.as_str())));}
                    }
                    for o in read["outputs"].as_array().into_iter().flatten(){outputs.push((o,None));}
                    let mut seen=std::collections::BTreeSet::new();
                    for (o,run) in outputs {
                        let Some(asset)=o["assetId"].as_str() else{continue};
                        if !seen.insert(asset){continue;}
                        let kind=o["kind"].as_str().unwrap_or(card.kind.as_str());
                        let chosen=read["selected"]==asset;
                        ui.horizontal_wrapped(|ui|{
                            let label=o["label"].as_str().unwrap_or(kind);
                            if ui.selectable_label(editor.preview.as_deref()==Some(asset),format!("{label} · {}",asset.get(..8).unwrap_or(asset))).on_hover_text(asset).clicked(){editor.preview=Some(asset.into());}
                            if chosen{ui.weak("Selected");}
                            else if ui.add_enabled(!changes,egui::Button::new("Use on node")).clicked(){
                                request=Some(json!({"action":"select","assetId":asset,"runId":run,"expectedRevision":version,"operationId":id()}));
                            }
                        });
                        if editor.preview.as_deref()==Some(asset)||(editor.preview.is_none()&&chosen){media=Some((asset.to_owned(),kind.to_owned()));}
                    }
                    if read["node"]["supplied"]==true || card.kind=="audio" {
                        ui.add(interface::line_edit(&mut editor.library_id).desired_width(f32::INFINITY).hint_text("Library asset ID"));
                        if ui.add_enabled(!changes&&uuid::Uuid::parse_str(editor.library_id.trim()).is_ok(),egui::Button::new("Use library asset")).clicked(){
                            request=Some(json!({"action":"select","libraryAsset":true,"assetId":editor.library_id.trim(),"operationId":id(),"expectedRevision":version}));
                        }
                    }
                }
            });
            if media.is_none() && read.is_none() {
                media = card
                    .selected_asset
                    .as_ref()
                    .map(|id| (id.clone(), card.kind.clone()));
            }
        }
        if let Some(concept) = card
            .local_concept
            .as_deref()
            .filter(|id| self.p().nodes.iter().any(|n| n.id == *id))
        {
            ui.collapsing("Concept audio", |ui| self.concept_audio_tools(ui, concept));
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
                self.show_inspector = Some(false);
            }
        }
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
        if let Some((asset, kind)) = media {
            let local = if card.selected_asset.as_ref() == Some(&asset) {
                card.local_asset.as_deref()
            } else {
                None
            };
            self.canvas_output_media(ui, board, &card.id, &asset, &kind, local);
        }
    }
}

fn target_last_error(app: &mut App, key: &Target) {
    if let Some(editor) = app.ui.studio_nodes.editors.get_mut(key) {
        editor.error = "Could not save the generation operation locally.".into();
    }
}
