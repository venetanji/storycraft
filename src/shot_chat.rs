//! Native discussion UI and private, per-shot discussion records. These records
//! do not participate in production snapshots or project import/export.
use super::*;
use agent_responses::{Profile, ToolActivity, ToolState, Turn as ResponsesTurn};
use codex_chat::{bfl_agent, Action, Handle, Outcome, Update};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::borrow::Cow;
use std::collections::BTreeMap;
type Pin = (String, String);

pub(super) const PRODUCTION_GUIDE: &str =
    include_str!("../.agents/skills/storycraft/references/production.md");

const MAX_PROMPT: usize = 6000;
const MAX_CONTEXT: usize = 32000;
const MAX_PAIRS: usize = 48;

#[derive(Serialize, Deserialize)]
pub struct Conversation {
    pub id: String,
    draft: String,
    pairs: Vec<Pair>,
}
impl Default for Conversation {
    fn default() -> Self {
        Self {
            id: model::id(),
            draft: String::new(),
            pairs: vec![],
        }
    }
}
impl Conversation {
    pub fn title(&self) -> String {
        let line = self
            .pairs
            .first()
            .map(|p| p.question.as_str())
            .unwrap_or(&self.draft)
            .lines()
            .next()
            .unwrap_or_default()
            .trim();
        if line.is_empty() {
            "New discussion".into()
        } else {
            clip(line, 90)
        }
    }
}
#[derive(Serialize, Deserialize)]
struct Pair {
    question: String,
    answer: String,
    state: PairState,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    activity: Vec<ToolActivity>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    route: Option<String>,
}
#[derive(Serialize, Deserialize, PartialEq, Eq)]
enum PairState {
    Complete,
    Stopped,
    Incomplete,
}

#[derive(Default, PartialEq, Eq, Copy, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Mode {
    #[default]
    Codex,
    Responses,
    External,
}
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Preferences {
    mode: Mode,
    responses: Profile,
}
#[derive(PartialEq, Eq, Default)]
enum Ready {
    #[default]
    Disconnected,
    Checking,
    SignedOut,
    SignedIn,
}
struct Active {
    pin: Pin,
    id: String,
    question: String,
    answer: String,
    started: bool,
    stopping: bool,
    route: Option<String>,
    tool: Option<String>,
    activity: Vec<ToolActivity>,
    mcp_turn: Option<McpTurn>,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct McpTurn {
    pub operation_id: String,
    project_id: String,
    shot_id: String,
    message: String,
    status: String,
    answer: String,
    error: Option<String>,
}

#[derive(Default)]
enum StudioState {
    #[default]
    Idle,
    Checking,
    NeedSignIn,
    Waiting(String),
    Connected,
    Reading,
    Failed(&'static str),
}
#[derive(Default)]
struct StudioCatalog {
    channel: Option<bfl_agent::Channel>,
    state: StudioState,
    ids: Vec<String>,
    attach_next: bool,
}
impl StudioCatalog {
    fn reset(&mut self) {
        *self = Self::default();
    }
    fn action(&mut self, operation: bfl_agent::Operation) {
        if self.channel.is_none() {
            self.channel = Some(bfl_agent::Channel::start());
        }
        self.state = if matches!(operation, bfl_agent::Operation::ReadCatalog) {
            StudioState::Reading
        } else {
            StudioState::Checking
        };
        self.ids.clear();
        self.attach_next = false;
        if !self.channel.as_ref().is_some_and(|c| c.send(operation)) {
            self.fail("Could not start the Studio connection.");
        }
    }
    fn fail(&mut self, error: &'static str) {
        self.channel.take();
        self.ids.clear();
        self.attach_next = false;
        self.state = StudioState::Failed(error);
    }
    fn update(&mut self) {
        for _ in 0..16 {
            match self.channel.as_ref().and_then(bfl_agent::Channel::receive) {
                Some(bfl_agent::Event::NeedSignIn) => self.state = StudioState::NeedSignIn,
                Some(bfl_agent::Event::Connected) => self.state = StudioState::Connected,
                Some(bfl_agent::Event::Authorize(link)) => self.state = StudioState::Waiting(link),
                Some(bfl_agent::Event::Catalog(ids)) => {
                    self.ids = ids;
                    self.state = StudioState::Connected;
                }
                Some(bfl_agent::Event::Failed(e)) => {
                    self.fail(e);
                    break;
                }
                None => break,
            }
        }
    }
    fn decorate(&self, mode: Mode, context: &mut Value) {
        if self.attach_next
            && mode == Mode::Codex
            && matches!(self.state, StudioState::Connected)
            && !self.ids.is_empty()
        {
            context["bfl_studio_model_catalog"] =
                json!({"source":"BFL Studio MCP list_models","model_ids":self.ids});
        }
    }
}

#[derive(Default)]
pub(super) struct Chat {
    mode: Mode,
    ready: Ready,
    runtime: Option<Handle>,
    studio: StudioCatalog,
    checked_saved_studio_session: bool,
    response_turn: Option<ResponsesTurn>,
    responses: Profile,
    response_settings: Profile,
    response_key: String,
    records: BTreeMap<Pin, Conversation>,
    active: Option<Active>,
    login: Option<(String, String)>,
    notice: &'static str,
    turn_notice: Option<(Pin, Outcome)>,
    markdown: egui_commonmark::CommonMarkCache,
    mention_index: usize,
    history: bool,
}
impl Chat {
    pub(super) fn restore_studio_session(&mut self) {
        if !self.checked_saved_studio_session && std::env::var_os("STORYCRAFT_OFFLINE_QA").is_none() {
            self.checked_saved_studio_session = true;
            if matches!(self.studio.state, StudioState::Idle) {
                self.studio.action(bfl_agent::Operation::Check);
            }
        }
    }

    pub(super) fn studio_catalog_status(&self) -> &'static str {
        match self.studio.state {
            StudioState::Idle => "idle",
            StudioState::Checking => "checking",
            StudioState::Waiting(_) | StudioState::NeedSignIn => "sign_in_required",
            StudioState::Reading | StudioState::Connected => "connected",
            StudioState::Failed(message) => message,
        }
    }

    pub(super) fn load(store: &store::Store) -> Self {
        let mut c = Self::default();
        match store.chat_mode() {
            Ok(Some(s)) if s == "external" => c.mode = Mode::External,
            Ok(Some(s)) if s != "codex" => match serde_json::from_str::<Preferences>(&s) {
                Ok(preference) => {
                    c.mode = preference.mode;
                    c.responses = preference.responses;
                    c.response_settings = c.responses.clone();
                }
                Err(_) => c.notice = "Could not read the agent preference.",
            },
            Err(_) => c.notice = "Could not read the agent preference.",
            _ => {}
        }
        c
    }
    fn prepare_record(&mut self, store: &store::Store, pin: &Pin) -> bool {
        if !self.records.contains_key(pin) {
            match store.chat(&pin.0, &pin.1, None) {
                Ok(c) => {
                    self.records.insert(pin.clone(), c);
                }
                Err(_) => {
                    self.notice="Could not load this discussion. Storycraft did not open an empty replacement.";
                    return false;
                }
            }
        }
        true
    }
    fn save(&mut self, store: &store::Store, pin: &Pin) -> bool {
        let Some(c) = self.records.get(pin) else {
            return false;
        };
        if store.save_chat(&pin.0, &pin.1, c).is_err() {
            self.notice="Could not save the local discussion. Keep Storycraft open and check workspace storage.";
            false
        } else {
            true
        }
    }
    fn new_chat(&mut self, store: &store::Store, pin: &Pin) {
        if self.active.is_some() {
            return;
        }
        let new = Conversation::default();
        if store.save_chat(&pin.0, &pin.1, &new).is_err() {
            self.notice = "Could not create a new local discussion.";
            return;
        }
        self.records.insert(pin.clone(), new);
        self.turn_notice.take_if(|(shot, _)| shot == pin);
        self.notice = "";
        self.history = false;
    }
    fn open_history(&mut self, store: &store::Store, pin: &Pin, id: &str) -> bool {
        if self.active.is_some() {
            return false;
        }
        match store.chat(&pin.0, &pin.1, Some(id)) {
            Ok(c) => {
                self.records.insert(pin.clone(), c);
                self.turn_notice.take_if(|(shot, _)| shot == pin);
                self.history = false;
                self.notice = "";
                true
            }
            Err(_) => {
                self.notice = "Could not open that saved discussion.";
                false
            }
        }
    }
    pub(super) fn flush(&mut self, store: &store::Store) {
        if let (Some(turn), Some(active)) = (self.response_turn.take(), &mut self.active) {
            let snapshot = turn.progress();
            active.answer = snapshot.answer;
            active.activity = snapshot.activity;
        }
        // A message already in flight is not replayed automatically. Its draft was
        // saved before sending, so process/window exit never loses the writing.
        if let Some(id) = self.active.as_ref().map(|a| a.id.clone()) {
            self.apply(
                store,
                Update::Finished {
                    id,
                    outcome: Outcome::Interrupted,
                },
            );
        }
    }
    pub(super) fn update(&mut self, store: &store::Store) {
        self.studio.update();
        if let (Some(turn), Some(active)) = (&self.response_turn, &mut self.active) {
            let snapshot = turn.progress();
            active.started = snapshot.started;
            active.answer = snapshot.answer;
            active.tool = snapshot.tool;
            active.activity = snapshot.activity;
            if let Some(result) = snapshot.finished {
                let id = active.id.clone();
                self.response_turn.take();
                let outcome = result.map_or_else(Outcome::Failed, |_| Outcome::Complete);
                self.apply(store, Update::Finished { id, outcome });
            }
        }
        for _ in 0..192 {
            match self.runtime.as_ref().map(|r| r.updates.try_recv()) {
                Some(Ok(u)) => self.apply(store, u),
                Some(Err(mpsc::TryRecvError::Disconnected)) => {
                    if let Some(a) = &self.active {
                        self.apply(
                            store,
                            Update::Finished {
                                id: a.id.clone(),
                                outcome: Outcome::Failed(
                                    "The Codex worker closed. No request was retried.",
                                ),
                            },
                        );
                    }
                    self.runtime = None;
                    self.apply(store, Update::Offline);
                    break;
                }
                _ => break,
            }
        }
    }
    fn apply(&mut self, store: &store::Store, update: Update) {
        match update {
            Update::Checking => self.ready = Ready::Checking,
            Update::Account(signed) => {
                self.login = None;
                self.ready = if signed {
                    Ready::SignedIn
                } else {
                    Ready::SignedOut
                };
            }
            Update::Login { url, code } => {
                self.login = Some((url, code));
                self.notice = "";
            }
            Update::Offline => {
                self.ready = Ready::Disconnected;
                self.login = None;
            }
            Update::Notice(s) => self.notice = s,
            Update::Started(id) => {
                if let Some(a) = self.active.as_mut().filter(|a| a.id == id) {
                    a.started = true;
                }
            }
            Update::Text { id, answer } => {
                if let Some(a) = self.active.as_mut().filter(|a| a.id == id) {
                    a.answer = answer;
                }
            }
            Update::Finished { id, outcome } => {
                let Some(mut a) = self.active.take() else { return };
                if a.id != id {
                    self.active = Some(a);
                    return;
                }
                let external = a.mcp_turn.is_some();
                if let Some(mut turn) = a.mcp_turn.take() {
                    turn.answer.clone_from(&a.answer);
                    turn.status = match outcome {
                        Outcome::Complete => "completed",
                        Outcome::Interrupted => "stopped",
                        Outcome::Failed(_) => "failed",
                    }.into();
                    if let Outcome::Failed(error) = outcome {
                        turn.error = Some(error.into());
                    }
                    if store.save_agent_turn(&turn).is_err() {
                        self.notice = "Could not save the Agent tool receipt.";
                    }
                }
                if let Some(record) = self.records.get_mut(&a.pin) {
                    if outcome == Outcome::Complete && !external {
                        record.draft.clear();
                    }
                    // Successful exchanges or partial answers are useful history. Unsent
                    // requests stay in the editable draft, not as duplicate transcript rows.
                    if !a.answer.trim().is_empty() || !a.activity.is_empty() {
                        for item in &mut a.activity {
                            if item.state == ToolState::Running {
                                item.state = ToolState::Interrupted;
                            }
                        }
                        record.pairs.push(Pair {
                            activity: a.activity,
                            question: a.question,
                            answer: a.answer,
                            route: a.route,
                            state: match outcome {
                                Outcome::Complete => PairState::Complete,
                                Outcome::Interrupted => PairState::Stopped,
                                Outcome::Failed(_) => PairState::Incomplete,
                            },
                        });
                        if record.pairs.len() > MAX_PAIRS {
                            record.pairs.drain(..record.pairs.len() - MAX_PAIRS);
                        }
                    }
                    self.save(store, &a.pin);
                }
                if outcome != Outcome::Complete {
                    self.turn_notice = Some((a.pin, outcome));
                }
            }
        }
    }
    fn action(&mut self, a: Action) -> bool {
        if self.runtime.is_none() {
            self.runtime = Some(Handle::start());
        }
        if self.runtime.as_ref().unwrap().actions.send(a).is_err() {
            self.notice = "The Codex worker is unavailable. Recheck account status.";
            self.runtime = None;
            self.ready = Ready::Disconnected;
            false
        } else {
            true
        }
    }
    fn persist_settings(&mut self, store: &store::Store, mode: Mode, profile: &Profile) -> bool {
        let data = Preferences {
            mode,
            responses: profile.clone(),
        };
        if serde_json::to_string(&data)
            .ok()
            .is_some_and(|value| store.set_chat_mode(&value).is_ok())
        {
            true
        } else {
            self.notice = "Could not save the agent preference.";
            false
        }
    }
    fn set_mode(&mut self, store: &store::Store, mode: Mode) {
        if self.mode == mode || self.active.is_some() || self.login.is_some() {
            return;
        }
        if !self.persist_settings(store, mode, &self.responses.clone()) {
            return;
        }
        self.mode = mode;
        self.turn_notice = None;
        if mode != Mode::Codex {
            self.runtime.take();
            self.ready = Ready::Disconnected;
            self.login = None;
        }
        self.notice = "";
    }
    fn save_response_settings(&mut self, store: &store::Store) {
        if self.active.is_some() {
            return;
        }
        match self.response_settings.verified() {
            Ok(profile) => {
                if !self.persist_settings(store, self.mode, &profile) {
                    return;
                }
                if profile.endpoint != self.responses.endpoint
                    || profile.key_env != self.responses.key_env
                {
                    self.response_key.clear();
                }
                self.response_settings = profile.clone();
                self.responses = profile;
                self.turn_notice = None;
                self.notice = "";
            }
            Err(e) => self.notice = e,
        }
    }
    fn configuration_problem(&self) -> Option<&'static str> {
        match self.mode {
            Mode::Codex => {
                (self.ready != Ready::SignedIn).then_some("Sign in to Codex in Agent settings.")
            }
            Mode::Responses => {
                if let Err(error) = self.response_settings.verified() {
                    return Some(error);
                }
                if self.response_settings != self.responses {
                    return Some("Save the endpoint and model in Agent settings.");
                }
                match self.response_credential() {
                    Ok(key) => self.responses.accepts_key(&key).err().map(|error| {
                        if key.trim().is_empty() {
                            "Set an API key or an environment variable in Agent settings."
                        } else {
                            error
                        }
                    }),
                    Err(error) => Some(error),
                }
            }
            Mode::External => Some("Choose an in-app agent to send from Storycraft."),
        }
    }
    fn response_credential(&self) -> Result<Cow<'_, str>, &'static str> {
        if self.responses.key_env.is_empty() {
            Ok(Cow::Borrowed(&self.response_key))
        } else {
            self.responses.environment_key().map(Cow::Owned)
        }
    }
    fn configuration_ready(&self) -> bool {
        self.configuration_problem().is_none()
    }
    fn route(&self) -> Option<String> {
        (self.mode == Mode::Responses).then(|| self.responses.route())
    }
    fn send(
        &mut self,
        store: &store::Store,
        runtime: &tokio::runtime::Runtime,
        pin: &Pin,
        input: String,
        bridge: Option<agent_mcp::Bridge>,
    ) {
        if self.active.is_some() || !self.configuration_ready() || !self.save(store, pin) {
            return;
        }
        let id = model::id();
        let a = Active {
            pin: pin.clone(),
            id: id.clone(),
            question: self.records[pin].draft.clone(),
            answer: String::new(),
            started: false,
            stopping: false,
            route: self.route(),
            tool: None,
            activity: Vec::new(),
            mcp_turn: None,
        };
        self.notice = "";
        self.turn_notice.take_if(|(shot, _)| shot == pin);
        match self.mode {
            Mode::Codex => {
                if self.action(Action::Send { id, input }) {
                    self.active = Some(a);
                }
            }
            Mode::Responses => {
                let turn = self.response_credential().and_then(|key| {
                    ResponsesTurn::start(runtime, &self.responses, &key, input, bridge)
                });
                match turn {
                    Ok(turn) => {
                        self.response_turn = Some(turn);
                        self.active = Some(a);
                    }
                    Err(e) => self.turn_notice = Some((pin.clone(), Outcome::Failed(e))),
                }
            }
            Mode::External => {}
        }
    }
    fn stop(&mut self, store: &store::Store) {
        let Some(a) = &self.active else {
            return;
        };
        let id = a.id.clone();
        if let Some(turn) = self.response_turn.take() {
            let progress = turn.progress();
            if let Some(a) = &mut self.active {
                a.answer = progress.answer;
                a.activity = progress.activity;
            }
            drop(turn);
            let outcome = match progress.finished {
                Some(Ok(())) => Outcome::Complete,
                _ => Outcome::Interrupted,
            };
            self.apply(store, Update::Finished { id, outcome });
        } else if self.action(Action::Stop { id }) {
            if let Some(a) = &mut self.active {
                a.stopping = true;
            }
        }
    }
}

fn clip(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.into();
    }
    let end = text
        .char_indices()
        .map(|(i, _)| i)
        .take_while(|&i| i <= max)
        .last()
        .unwrap_or(0);
    format!("{}…", &text[..end])
}
fn render_reply(ui: &mut egui::Ui, cache: &mut egui_commonmark::CommonMarkCache, answer: &str) {
    use pulldown_cmark::{Event, Options, Parser, Tag};
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_DEFINITION_LIST;
    let mut display = std::borrow::Cow::Borrowed(answer);
    let mut images = Vec::new();
    cache.link_hooks_clear();
    for (event, range) in Parser::new_ext(answer, options).into_offset_iter() {
        match event {
            Event::Start(Tag::Image { .. }) => images.push(range),
            Event::Start(Tag::Link { dest_url, .. })
                if !reqwest::Url::parse(&dest_url)
                    .is_ok_and(|url| matches!(url.scheme(), "https" | "http")) =>
            {
                cache.add_link_hook(dest_url.into_string());
            }
            _ => {}
        }
    }
    // Image markup from a reply must never trigger the app's file or network loaders.
    let mut end = answer.len();
    for range in images.into_iter().rev() {
        if range.end <= end {
            end = range.start;
            display.to_mut().replace_range(range, "Image omitted");
        }
    }
    egui_commonmark::CommonMarkViewer::new()
        .show(ui, cache, &display)
        .response
        .context_menu(|ui| {
            if ui.button("Copy as Markdown").clicked() {
                ui.ctx().copy_text(answer.to_owned());
                ui.close_menu();
            }
        });
}

fn message_bubble(
    ui: &mut egui::Ui,
    sender: &str,
    from_user: bool,
    contents: impl FnOnce(&mut egui::Ui),
) {
    let available = ui.available_width();
    let width = available * if from_user { 0.82 } else { 0.92 };
    let (fill, label_color) = if from_user {
        (interface::ACTIVE, interface::BLUE)
    } else {
        (interface::FIELD, interface::MUTED)
    };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.;
        if from_user {
            ui.add_space(available - width);
        }
        ui.allocate_ui_with_layout(
            Vec2::new(width, 0.),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.set_width(width);
                egui::Frame::new()
                    .fill(fill)
                    .stroke(Stroke::new(1_f32, interface::BORDER))
                    .corner_radius(10.)
                    .inner_margin(egui::Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.label(RichText::new(sender).small().strong().color(label_color));
                        contents(ui);
                    });
            },
        );
    });
}

fn render_exchange(
    ui: &mut egui::Ui,
    cache: &mut egui_commonmark::CommonMarkCache,
    question: &str,
    answer: &str,
    responses: bool,
    status: Option<&str>,
    activity: &[ToolActivity],
) {
    message_bubble(ui, "You", true, |ui| {
        ui.add(egui::Label::new(question).wrap());
    });
    ui.add_space(4.);
    if !activity.is_empty() {
        ui.scope(|ui| {
            ui.spacing_mut().interact_size.y = 0.;
            ui.spacing_mut().item_spacing = Vec2::new(6., 3.);
            for item in activity {
                ui.horizontal_wrapped(|ui| {
                    let label: Cow<'_, str> = match item.state {
                        ToolState::Running => {
                            ui.add(egui::Spinner::new().size(12.));
                            format!("Running · {}", item.title).into()
                        }
                        ToolState::Complete | ToolState::Failed => {
                            let (rect, _) =
                                ui.allocate_exact_size(Vec2::splat(12.), egui::Sense::hover());
                            let (icon, color) = if item.state == ToolState::Failed {
                                (interface::Icon::Close, Color32::from_rgb(234, 119, 109))
                            } else {
                                (interface::Icon::Check, interface::MUTED)
                            };
                            interface::paint_icon(
                                ui.painter(),
                                rect.center(),
                                icon,
                                color,
                                0.8,
                            );
                            item.title.as_str().into()
                        }
                        ToolState::Interrupted => format!("Interrupted · {}", item.title).into(),
                    };
                    let row = ui.label(RichText::new(label.into_owned()).small().color(interface::MUTED));
                    match item.state {
                        ToolState::Complete => { row.on_hover_text("Complete"); }
                        ToolState::Failed => { row.on_hover_text("Failed"); }
                        _ => {}
                    }
                });
            }
        });
    }
    if !answer.is_empty() {
        let sender = if responses { "Responses API" } else { "Codex" };
        message_bubble(ui, sender, false, |ui| {
            render_reply(ui, cache, answer);
            if let Some(status) = status {
                ui.small(status);
            }
        });
    }
}

fn pinned_context(p: &Project, shot_id: &str, question: &str) -> Result<Value, String> {
    if question.len() > MAX_PROMPT {
        return Err("Shorten your message before sending.".into());
    }
    let nodes = mentions::referenced(p, question)?;
    let scoped = |id: &str| nodes.iter().any(|n| n.id == id);
    let concepts=nodes.iter().map(|n|json!({"id":n.id,"handle":mentions::concept_handle(n),"title":clip(&n.title,300),"backstory":clip(&n.prompt,4000)})).collect::<Vec<_>>();
    // Link note, citation and identities only. Do not walk the graph or disclose an
    // unmentioned concept’s title, text, media, or local path.
    let links=p.story_links.iter().filter(|e|scoped(&e.from)&&scoped(&e.to)).map(|e|json!({
        "from":e.from,"to":e.to,"relationship":clip(&e.relation,300),"note":clip(&e.note,1500),"source":clip(&e.source,1000)
    })).collect::<Vec<_>>();
    let mut context = json!({"project_id":p.id,"project_title":clip(&p.name,300),
        "mentioned_concepts":concepts,"relationships_between_mentions":links});
    if !shot_id.is_empty() {
        let shot = p.shots.iter().find(|s| s.id == shot_id).ok_or("The pinned shot no longer exists.")?;
        let scene = p.scenes.iter().find(|s| s.id == shot.scene).ok_or("The pinned scene no longer exists.")?;
        context["scene"] = json!({"id":scene.id,"title":clip(&scene.title,300),"description":clip(&scene.description,4000)});
        context["shot"] = json!({"id":shot.id,"title":clip(&shot.title,300),"description":clip(&shot.description,6000)});
    }
    if context.to_string().len() > MAX_CONTEXT {
        return Err("This context is too large. Mention fewer concepts.".into());
    }
    Ok(context)
}
fn envelope(question: &str, context: &Value, c: &Conversation, route: Option<&str>) -> String {
    // Replay bounded completed history only to the same service and model.
    let pairs = c
        .pairs
        .iter()
        .filter(|p| p.state == PairState::Complete && p.route.as_deref() == route)
        .rev()
        .take(5)
        .collect::<Vec<_>>();
    let history = pairs
        .iter()
        .rev()
        .map(|p| json!({"question":clip(&p.question,2000),"answer":clip(&p.answer,3500)}))
        .collect::<Vec<_>>();
    json!({"pinned_context":context,"previous_messages":history,"question":question}).to_string()
}
impl App {
    pub(super) fn agent_mcp_command(
        &mut self,
        method: &str,
        params: Value,
    ) -> Result<Value, String> {
        let id = params["operation_id"]
            .as_str()
            .filter(|id| !id.is_empty() && id.len() <= 200)
            .ok_or("Supply a stable operation_id.")?;
        if let Some(mut turn) = self
            .store
            .agent_turn(id)
            .map_err(|_| "Could not read the Agent operation.")?
        {
            if method == "agent.send"
                && (params["project_id"] != turn.project_id
                    || params["shot_id"] != turn.shot_id
                    || params["message"] != turn.message)
            {
                return Err("That operation ID belongs to a different Agent message.".into());
            }
            if turn.status == "accepted" {
                if let Some(active) = self.chat.active.as_ref().filter(|active| active.id == id) {
                    turn.answer.clone_from(&active.answer);
                    turn.status = if active.tool.is_some() {
                        "running_tool"
                    } else {
                        "responding"
                    }
                    .into();
                } else {
                    turn.status = "interrupted".into();
                }
            }
            return serde_json::to_value(turn).map_err(|e| e.to_string());
        }
        if method == "agent.status" {
            return Err("Agent operation not found.".into());
        }
        if self.chat.mode != Mode::Responses || self.controller.is_none() {
            return Err(
                "Choose Responses API in Storycraft Agent settings and open its native MCP bridge."
                    .into(),
            );
        }
        if self.chat.active.is_some() {
            return Err("The desktop Agent is already responding.".into());
        }
        if let Some(problem) = self.chat.configuration_problem() {
            return Err(problem.into());
        }
        if std::env::var_os("STORYCRAFT_OFFLINE_QA").is_some() {
            return Err("Offline QA does not contact live Responses endpoints.".into());
        }
        let project = params["project_id"]
            .as_str()
            .and_then(|id| self.w.projects.iter().find(|p| p.id == id))
            .ok_or("Project not found.")?;
        let shot = params["shot_id"].as_str().filter(|id| !id.is_empty()).ok_or("Supply the shot ID.")?;
        let message = params["message"]
            .as_str()
            .filter(|text| !text.trim().is_empty())
            .ok_or("Supply an Agent message.")?;
        let pin = (project.id.clone(), shot.to_owned());
        let context = pinned_context(project, shot, message)?;
        if !self.chat.prepare_record(&self.store, &pin) {
            return Err(self.chat.notice.into());
        }
        let mut receipt = McpTurn {
            operation_id: id.into(),
            project_id: pin.0.clone(),
            shot_id: pin.1.clone(),
            message: message.into(),
            status: "accepted".into(),
            answer: String::new(),
            error: None,
        };
        let route = self.chat.route();
        let input = envelope(
            message,
            &context,
            &self.chat.records[&pin],
            route.as_deref(),
        );
        self.store
            .save_agent_turn(&receipt)
            .map_err(|_| "Could not reserve the Agent operation.")?;
        let bridge = agent_mcp::Bridge {
            root: self.root.clone(),
            project: pin.0.clone(),
        };
        let turn = self.chat.response_credential().and_then(|key| {
            ResponsesTurn::start(
                &self.runtime,
                &self.chat.responses,
                &key,
                input,
                Some(bridge),
            )
        });
        match turn {
            Ok(turn) => {
                self.chat.turn_notice.take_if(|(shot, _)| shot == &pin);
                self.chat.response_turn = Some(turn);
                self.chat.active = Some(Active {
                    pin,
                    id: id.into(),
                    question: message.into(),
                    answer: String::new(),
                    started: false,
                    stopping: false,
                    route,
                    tool: None,
                activity: Vec::new(),
                    mcp_turn: Some(receipt.clone()),
                });
            }
            Err(error) => {
                receipt.status = "failed".into();
                receipt.error = Some(error.into());
                self.store
                    .save_agent_turn(&receipt)
                    .map_err(|_| "Could not save the Agent failure.")?;
            }
        }
        serde_json::to_value(receipt).map_err(|e| e.to_string())
    }

    pub(super) fn agent_settings(&mut self, ui: &mut egui::Ui) {
        interface::settings_section(ui, "Controller", "", |ui| {
            ui.add_enabled_ui(
                self.chat.active.is_none() && self.chat.login.is_none(),
                |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for (mode, label) in [
                            (Mode::Codex, "Codex chat"),
                            (Mode::External, "External MCP"),
                            (Mode::Responses, "Responses API"),
                        ] {
                            if ui
                                .add(
                                    egui::Button::new(label)
                                        .min_size(Vec2::new(112., 36.))
                                        .selected(self.chat.mode == mode),
                                )
                                .clicked()
                            {
                                self.chat.set_mode(&self.store, mode);
                            }
                        }
                    });
                },
            );
        });
        interface::settings_section(ui, "Connection", "", |ui| self.agent_connection(ui));
        interface::settings_section(ui, "BFL Studio", "Read-only model catalog", |ui| {
            self.studio_catalog_settings(ui)
        });
    }

    fn studio_catalog_settings(&mut self, ui: &mut egui::Ui) {
        use bfl_agent::Operation;
        let studio = &mut self.chat.studio;
        ui.label("Storycraft checks your saved Studio session for model catalog access.");
        ui.add_space(7.);
        match &studio.state {
            StudioState::Idle | StudioState::NeedSignIn | StudioState::Failed(_) => {
                if let StudioState::Failed(message) = studio.state {
                    ui.small(message);
                }
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Sign in to BFL Studio").clicked() {
                        studio.action(Operation::SignIn);
                    }
                    if ui.button("Check connection").clicked() {
                        studio.action(Operation::Check);
                    }
                });
            }
            StudioState::Checking => {
                ui.label("Checking Studio connection…");
                if ui.button("Cancel").clicked() {
                    studio.reset();
                }
            }
            StudioState::Waiting(link) => {
                ui.label("Open the official Black Forest Labs authorization page. Only model catalog access is requested.");
                ui.hyperlink_to("Continue on bfl-studio.preview.bfl.ai", link);
                if ui.button("Cancel sign-in").clicked() {
                    studio.reset();
                }
            }
            StudioState::Connected | StudioState::Reading => {
                ui.label(if matches!(studio.state, StudioState::Reading) {
                    "Reading BFL Studio catalog…"
                } else {
                    "Connected · models only"
                });
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(
                            matches!(studio.state, StudioState::Connected),
                            egui::Button::new("Read model catalog"),
                        )
                        .clicked()
                    {
                        studio.action(Operation::ReadCatalog);
                    }
                    if ui.button("Close connection").clicked() {
                        studio.reset();
                    }
                });
                if !studio.ids.is_empty() {
                    ui.label(format!(
                        "{} models available to include in a Codex discussion.",
                        studio.ids.len()
                    ));
                    ui.collapsing("Show model IDs", |ui| {
                        ui.label(studio.ids.join(", "));
                    });
                }
            }
        }
        ui.small("Only Codex chat can include the catalog. For generation access, open the saved job in Library and choose Continue confirmed request.");
        ui.small("To revoke a saved grant, use your BFL account settings.");
    }
    fn agent_connection(&mut self, ui: &mut egui::Ui) {
        if self.chat.mode == Mode::Responses {
            self.responses_settings(ui);
            return;
        }
        if self.chat.mode == Mode::External {
            ui.small("Use a separately connected agent. Storycraft does not create a chat connection or send text in this mode.");
            ui.small(if cfg!(windows) {
                platform::WINDOWS_STUDIO
            } else if self.controller.is_some() {
                "Private local MCP bridge ready for a separately configured agent."
            } else {
                "Private local MCP bridge is unavailable in this workspace."
            });
            return;
        }
        ui.strong("Codex CLI");
        ui.label("Uses your installed Codex CLI and a separate ChatGPT sign-in for Storycraft. Text only; no tools or workspace access.");
        ui.add_space(12.);
        ui.horizontal_wrapped(|ui| {
            ui.label(match self.chat.ready {
                Ready::Disconnected => "Not connected",
                Ready::Checking => "Checking Codex…",
                Ready::SignedOut => "Not signed in",
                Ready::SignedIn => "Signed in with ChatGPT",
            });
            if self.chat.active.is_none()
                && self.chat.login.is_none()
                && self.chat.ready != Ready::Checking
            {
                if ui.button("Check account").clicked() {
                    self.chat.notice = "";
                    self.chat.ready = Ready::Checking;
                    self.chat.action(Action::Check);
                }
                if self.chat.ready == Ready::SignedOut
                    && ui.button("Sign in with ChatGPT").clicked()
                {
                    self.chat.notice = "Waiting for device sign-in…";
                    self.chat.ready = Ready::Checking;
                    self.chat.action(Action::SignIn);
                }
                if self.chat.ready == Ready::SignedIn && ui.button("Sign out").clicked() {
                    self.chat.notice = "";
                    self.chat.ready = Ready::Checking;
                    self.chat.action(Action::SignOut);
                }
            }
        });
        if let Some((url, code)) = &self.chat.login {
            ui.label("Open OpenAI’s device verification page and enter this one-time code:");
            ui.monospace(code);
            ui.hyperlink_to("Open ChatGPT sign-in", url);
            if interface::control_button(ui, "Cancel sign-in").clicked() {
                self.chat.login = None;
                self.chat.action(Action::CancelSignIn);
            }
        }
        if !self.chat.notice.is_empty() {
            ui.small(self.chat.notice);
        }
    }
    fn responses_settings(&mut self, ui: &mut egui::Ui) {
        use crate::interface::{form_input, input_label};
        ui.strong("OpenAI-compatible Responses endpoint");
        ui.label("Use your provider’s full URL and model ID for shot chat. This won’t change the media provider.");
        ui.add_space(7.);
        ui.add_enabled_ui(self.chat.active.is_none(), |ui| {
            let label = input_label(ui, "Responses endpoint");
            if ui
                .add(
                    form_input(&mut self.chat.response_settings.endpoint)
                        .hint_text(RichText::new("https://api.openai.com/v1/responses").color(interface::MUTED)),
                )
                .labelled_by(label.id)
                .changed()
            {
                self.chat.response_settings.key_env.clear();
            }
            ui.add_space(5.);
            let label = input_label(ui, "Model ID");
            ui.add(
                form_input(&mut self.chat.response_settings.model)
                    .hint_text(RichText::new("Model ID from your provider").color(interface::MUTED)),
            )
            .labelled_by(label.id);
            ui.add_space(5.);
            let label = input_label(ui, "API key environment variable");
            ui.add(
                form_input(&mut self.chat.response_settings.key_env)
                    .hint_text(RichText::new("LITELLM_API_KEY").color(interface::MUTED)),
            )
            .labelled_by(label.id);
            ui.small("Enter the variable name, or leave it blank to use a session key.");
            ui.add_space(5.);
            if ui.button("Save connection settings").clicked() {
                self.chat.save_response_settings(&self.store);
            }
            ui.add_space(10.);
            let saved = self.chat.response_settings == self.chat.responses
                && self.chat.responses.verified().is_ok();
            if !self.chat.response_settings.key_env.trim().is_empty() {
                if saved {
                    match self.chat.responses.environment_key() {
                        Ok(_) => {
                            ui.small(format!("Using {}.", self.chat.responses.key_env));
                        }
                        Err(error) => {
                            ui.small(error);
                        }
                    }
                }
                return;
            }
            let label = input_label(ui, "Session API key · optional for local endpoints");
            ui.add_enabled(
                saved,
                form_input(&mut self.chat.response_key)
                    .password(true)
                    .hint_text(RichText::new("Bearer key").color(interface::MUTED)),
            )
            .labelled_by(label.id);
            ui.small(if saved {
                "Paste the key itself. It stays in memory until you change endpoints or quit."
            } else {
                "Save the endpoint and model before entering the key."
            });
            if !self.chat.response_key.is_empty() && ui.button("Clear key").clicked() {
                self.chat.response_key.clear();
            }
        });
        ui.add_space(8.);
        ui.small("Nothing is sent until you click Send. Your provider receives the previewed text and applies its own data and usage policies.");
        if !self.chat.notice.is_empty() {
            ui.small(self.chat.notice);
        }
    }
    fn agent_selection(&self) -> Option<Value> {
        let p = self.p();
        if self.page == Page::Storyboard && self.is_graph_workspace() || self.viewing_studio_concepts() {
            if let Some((board, card)) = self.selected_canvas_card() {
                return Some(json!({"kind":"canvas_node","canvas_id":board,"node_id":card.id,"title":clip(&card.name,300),"asset_id":card.selected_asset,"shot_id":card.local_shot,"concept_id":card.local_concept}));
            }
        }
        match self.page {
            Page::Canvas => p.nodes.iter().find(|n| Some(&n.id) == self.selected.as_ref()).map(|node| {
                if node.concept_kind.is_some() {
                    json!({"kind":"concept","concept_id":node.id,"title":clip(&node.title,300),"handle":mentions::concept_handle(node),"asset_id":node.selected_image_id()})
                } else {
                    json!({"kind":"node","node_id":node.id,"title":clip(&node.title,300),"concept_id":node.graph_scope})
                }
            }),
            Page::Library | Page::Generate => p.assets.iter().find(|a| Some(&a.id) == self.ui.library_selection.as_ref())
                .map(|asset| json!({"kind":"asset","asset_id":asset.id,"title":clip(&asset.name,300),"media_kind":asset.kind})),
            Page::Storyboard => p.scenes.iter().find(|s| Some(&s.id) == self.selected_scene.as_ref())
                .map(|scene| json!({"kind":"scene","scene_id":scene.id,"title":clip(&scene.title,300)})),
            _ => None,
        }
    }

    fn desktop_agent_context(&self, shot: &str, question: &str) -> Result<Value, String> {
        let mut context = pinned_context(self.p(), shot, question)?;
        if let Some(selection) = self.agent_selection() {
            context["selection"] = selection;
        }
        if context.to_string().len() > MAX_CONTEXT { return Err("This context is too large. Mention fewer concepts.".into()); }
        Ok(context)
    }

    pub(super) fn shot_chat(&mut self, ui: &mut egui::Ui, project: &str, shot: &mut String) {
        self.draw_agent_chat(ui, project, &shot.clone(), shot);
    }

    pub(super) fn workspace_chat(&mut self, ui: &mut egui::Ui, project: &str, shot: &str) {
        let mut thread = self.ui.agent_thread.clone().unwrap_or_else(|| shot.to_owned());
        self.draw_agent_chat(ui, project, shot, &mut thread);
        self.ui.agent_thread = Some(thread);
    }

    fn draw_agent_chat(&mut self, ui: &mut egui::Ui, project: &str, shot: &str, thread: &mut String) {
        let pin = (project.into(), thread.clone());
        if let Some(s) = self.p().shots.iter().find(|s| s.id == shot) {
            ui.strong(&s.title);
            ui.small(format!("Pinned to {}", self.p().scene_title(&s.scene)));
        } else if shot.is_empty() {
            let selection = self.agent_selection();
            ui.strong(selection.as_ref().and_then(|v| v["title"].as_str()).unwrap_or(&self.p().name));
            if selection.is_some() { ui.small(&self.p().name); }
        } else {
            return;
        }
        ui.separator();
        if self.chat.mode == Mode::External {
            ui.label("External MCP");
            ui.small(if cfg!(windows){platform::WINDOWS_STUDIO}else if self.controller.is_some(){"Connect your external agent to the private Storycraft MCP bridge. This drawer does not send messages."}else{"Private local bridge unavailable. You can still copy this snapshot manually."});
            if interface::control_button(ui, "Open Settings → Agent").clicked() {
                self.open_agent_settings();
            }
            if let Ok(context) = self.desktop_agent_context(shot, "") {
                ui.collapsing("View pinned snapshot", |ui| {
                    ui.label(context.to_string());
                });
                if ui.button("Copy shot context").clicked() {
                    ui.ctx().copy_text(context.to_string());
                    self.chat.notice = "Context copied. Nothing was sent.";
                }
            }
            if !self.chat.notice.is_empty() {
                ui.small(self.chat.notice);
            }
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.small(if self.chat.mode == Mode::Codex {
                "Codex · text only"
            } else if self.controller.is_some() {
                "Responses API · Storycraft MCP"
            } else {
                "Responses API · text only"
            });
            if !self.chat.configuration_ready()
                && interface::control_button(ui, "Configure connection").clicked()
            {
                self.open_agent_settings();
            }
            let label = if self.chat.history {
                "Back to chat"
            } else {
                "History"
            };
            if interface::control_button(ui, label).clicked() {
                self.chat.history = !self.chat.history;
            }
            if self.chat.history
                && ui
                    .add_enabled(self.chat.active.is_none(), egui::Button::new("New chat"))
                    .clicked()
            {
                self.chat.new_chat(&self.store, &pin);
            }
        });
        if self.chat.history {
            self.chat_history(ui, project, thread);
            return;
        }
        if !self.chat.prepare_record(&self.store, &pin) {
            ui.label(self.chat.notice);
            return;
        }
        // Reserve the composer before laying out the scrollable transcript.
        let composer_height = (ui.available_height() * 0.24).clamp(50., 76.);
        let footer_height = composer_height + 40. + 2. * ui.spacing().item_spacing.y;
        let problem = egui::TopBottomPanel::bottom(ui.make_persistent_id(("agent-composer", &pin)))
            .frame(egui::Frame::NONE)
            .show_separator_line(false)
            .exact_height(footer_height)
            .show_inside(ui, |ui| {
                ui.separator();
                self.chat_composer(ui, &pin, shot, composer_height)
            })
            .inner;

        let active = self.chat.active.as_ref().filter(|a| a.pin == pin);
        let retry_notice = self
            .chat
            .turn_notice
            .as_ref()
            .filter(|(shot, _)| shot == &pin);
        if let Some(a) = active {
            ui.weak(if a.stopping {
                "Stopping…"
            } else if let Some(tool) = &a.tool {
                tool
            } else if !a.answer.is_empty() {
                "Receiving reply…"
            } else if a.started {
                "Waiting for reply…"
            } else if a.route.is_some() {
                "Sending to Responses API…"
            } else {
                "Sending to Codex…"
            });
        } else if self.chat.active.is_some() {
            ui.weak("Another shot is waiting for a reply.");
        } else if let Some((_, outcome)) = retry_notice {
            match outcome {
                Outcome::Failed(message) => {
                    ui.colored_label(ui.visuals().error_fg_color, *message);
                }
                Outcome::Interrupted => {
                    ui.weak("Stopped. Your draft is ready to edit.");
                }
                Outcome::Complete => {}
            }
        } else if !self.chat.notice.is_empty() {
            ui.small(self.chat.notice);
        } else if let Some(problem) = problem {
            ui.small(problem);
        }

        let studio_requests = if self.chat.mode == Mode::Responses && self.controller.is_some() {
            studio_authorization_requests(self.p(), shot)
                .map(|job| {
                    let target = job.shot.as_ref()
                        .and_then(|id| self.p().shots.iter().find(|s| &s.id == id))
                        .map(|s| s.title.as_str())
                        .or_else(|| {
                            let node = self.p().nodes.iter().find(|n| Some(&n.id) == job.node.as_ref())?;
                            let output = node.graph_scope.as_ref().and_then(|id| self.p().nodes.iter().find(|n| &n.id == id));
                            Some(output.unwrap_or(node).title.as_str())
                        })
                        .unwrap_or("Saved request");
                    (
                        job.submission_id.clone(),
                        format!("{} · {target}", job.kind.label()),
                        self.busy.contains(&format!("studio:{}", job.submission_id)),
                    )
                })
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        let conversation = &self.chat.records[&pin];
        let sign_in = egui::ScrollArea::vertical()
            .id_salt(("shot-discussion", &pin))
            .stick_to_bottom(true)
            .auto_shrink([false, false])
            .min_scrolled_height(0.)
            .show(ui, |ui| {
                if conversation.pairs.is_empty() && active.is_none() && retry_notice.is_none() {
                    ui.weak(
                        "Ask about the selection, or type @ to mention a concept.",
                    );
                }
                for row in &conversation.pairs {
                    let status = match row.state {
                        PairState::Stopped => Some("Stopped"),
                        PairState::Incomplete => Some("Incomplete"),
                        PairState::Complete => None,
                    };
                    render_exchange(
                        ui,
                        &mut self.chat.markdown,
                        &row.question,
                        &row.answer,
                        row.route.is_some(),
                        status,
                        &row.activity,
                    );
                    ui.add_space(4.);
                }
                if let Some(a) = active {
                    render_exchange(
                        ui,
                        &mut self.chat.markdown,
                        &a.question,
                        &a.answer,
                        a.route.is_some(),
                        None,
                        &a.activity,
                    );
                }
                let mut sign_in = None;
                for (prep, title, working) in &studio_requests {
                    ui.push_id(prep, |ui| {
                        ui.add_space(4.);
                        message_bubble(ui, "Studio", false, |ui| {
                            ui.label(title);
                            if *working {
                                ui.weak("Working with Studio…");
                            } else {
                                ui.small("Sign in to resume this saved request.");
                                if interface::control_button(ui, "Sign in to Studio").clicked() {
                                    sign_in = Some(prep.as_str());
                                }
                            }
                        });
                    });
                }
                sign_in
            })
            .inner;
        if let Some(prep) = sign_in {
            self.run_studio_worker(project, prep, true, Some(ui.ctx().clone()));
        }
    }

    fn chat_composer(&mut self, ui: &mut egui::Ui, pin: &Pin, shot: &str, height: f32) -> Option<String> {
        let own_busy = self.chat.active.as_ref().is_some_and(|a| &a.pin == pin);
        let mut draft = self.chat.records[pin].draft.clone();
        let before = draft.clone();
        let enter = ui
            .add_enabled_ui(!own_busy, |ui| {
                self.chat_mentions(ui, &mut draft, pin, height)
            })
            .inner;
        if draft.len() > MAX_PROMPT {
            draft = clip(&draft, MAX_PROMPT - 3);
        }
        if draft != before {
            self.chat
                .records
                .get_mut(pin)
                .unwrap()
                .draft
                .clone_from(&draft);
            self.chat.save(&self.store, pin);
        }
        let context = self.desktop_agent_context(shot, &draft);
        let problem = self
            .chat
            .configuration_problem()
            .map(str::to_owned)
            .or_else(|| context.as_ref().err().cloned());
        ui.horizontal(|ui| {
            ui.menu_button("Context", |ui| {
                ui.set_max_width(300.);
                self.chat_context(ui, pin, &context);
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(a) = &self.chat.active {
                    if ui
                        .add_enabled(
                            !a.stopping,
                            egui::Button::new(if a.stopping { "Stopping…" } else { "Stop" })
                                .min_size(Vec2::new(88., 34.)),
                        )
                        .clicked()
                    {
                        self.chat.stop(&self.store);
                    }
                } else {
                    let ready = problem.is_none() && !draft.trim().is_empty();
                    let send = ui
                        .add_enabled(ready, interface::primary_button("Send"))
                        .on_hover_text("Enter to send · Ctrl+Enter for a new line")
                        .clicked();
                    if !ready || !(send || enter) {
                        return;
                    }
                    if let Ok(mut context) = context {
                        self.chat.studio.decorate(self.chat.mode, &mut context);
                        let route = self.chat.route();
                        let request =
                            envelope(&draft, &context, &self.chat.records[pin], route.as_deref());
                        let bridge = self.controller.as_ref().map(|_| agent_mcp::Bridge {
                            root: self.root.clone(),
                            project: pin.0.clone(),
                        });
                        self.chat
                            .send(&self.store, &self.runtime, pin, request, bridge);
                        if self.chat.active.is_some() {
                            self.chat.studio.attach_next = false;
                        }
                    }
                }
            });
        });
        problem
    }

    fn chat_context(&mut self, ui: &mut egui::Ui, pin: &Pin, context: &Result<Value, String>) {
        let snapshot = match context {
            Ok(context) => context,
            Err(e) => {
                ui.small(e);
                return;
            }
        };
        if self.chat.mode == Mode::Codex && !self.chat.studio.ids.is_empty() {
            ui.add_enabled(
                self.chat.active.is_none(),
                egui::Checkbox::new(
                    &mut self.chat.studio.attach_next,
                    "Include BFL Studio model catalog",
                ),
            );
        }
        let mut snapshot = snapshot.clone();
        self.chat.studio.decorate(self.chat.mode, &mut snapshot);
        ui.strong("Context sent with this message");
        egui::ScrollArea::vertical()
            .max_height(110.)
            .show(ui, |ui| {
                ui.label(snapshot.to_string());
            });
        let route = self.chat.route();
        let count = self.chat.records[pin]
            .pairs
            .iter()
            .filter(|p| p.state == PairState::Complete && p.route == route)
            .take(5)
            .count();
        if count > 0 {
            ui.small(format!(
                "{count} previous completed exchanges with this provider and model."
            ));
        }
        if self.chat.mode == Mode::Responses && self.chat.configuration_ready() {
            ui.small(format!(
                "Recipient: {} · {}",
                self.chat.responses.endpoint, self.chat.responses.model
            ));
        }
        if self.chat.mode == Mode::Responses && self.controller.is_some() {
            ui.small("The provider receives this context and the results of Storycraft tools called in this turn.");
        } else {
            ui.small("Only the previewed text and recent exchanges are sent.");
        }
    }

    fn chat_history(&mut self, ui: &mut egui::Ui, project: &str, shot: &mut String) {
        let Ok(history) = self.store.chat_history(project) else {
            ui.small("The saved discussions could not be read.");
            return;
        };
        let entries = history
            .into_iter()
            .filter_map(|(shot_id, chat, title)| {
                if shot_id.is_empty() {
                    return Some((shot_id, chat, title, "Project discussion".into()));
                }
                let s = self.p().shots.iter().find(|s| s.id == shot_id)?;
                Some((
                    s.id.clone(),
                    chat,
                    title,
                    format!("{} / {}", self.p().scene_title(&s.scene), s.title),
                ))
            })
            .collect::<Vec<_>>();
        if entries.is_empty() {
            ui.small("No saved conversations in this project.");
        }
        if self.chat.active.is_some() {
            ui.small("Stop or finish the reply before switching discussions.");
        }
        egui::ScrollArea::vertical().show(ui, |ui| {
            for (shot_id, chat, title, location) in entries {
                ui.push_id(&chat, |ui| {
                    if ui
                        .add_enabled(self.chat.active.is_none(), egui::Button::new(title))
                        .clicked()
                        && self.chat.open_history(
                            &self.store,
                            &(project.into(), shot_id.clone()),
                            &chat,
                        )
                    {
                        shot.clone_from(&shot_id);
                    }
                    ui.small(location);
                });
            }
        });
    }
    fn chat_mentions(
        &mut self,
        ui: &mut egui::Ui,
        text: &mut String,
        pin: &Pin,
        height: f32,
    ) -> bool {
        let editor = ui.make_persistent_id(("discuss", &pin));
        let marker = editor.with("mention-active");
        let intercept = ui
            .ctx()
            .data_mut(|d| d.get_temp::<bool>(marker).unwrap_or(false))
            && ui.memory(|m| m.has_focus(editor));
        let (accept, next, previous, escape) = if intercept {
            ui.input_mut(|i| {
                (
                    i.consume_key(egui::Modifiers::NONE, egui::Key::Tab)
                        || i.consume_key(egui::Modifiers::NONE, egui::Key::Enter),
                    i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
                    i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
                    i.consume_key(egui::Modifiers::NONE, egui::Key::Escape),
                )
            })
        } else {
            (false, false, false, false)
        };
        let composing_id = editor.with("ime-preedit");
        let focused = ui.is_enabled() && ui.memory(|m| m.has_focus(editor));
        let mut composing =
            focused && ui.data(|d| d.get_temp::<bool>(composing_id).unwrap_or(false));
        let submit = focused
            && ui.input_mut(|input| {
                let mut ime = composing;
                for event in &input.events {
                    match event {
                        egui::Event::Ime(egui::ImeEvent::Preedit(text)) => {
                            composing = !text.is_empty();
                            ime |= composing;
                        }
                        egui::Event::Ime(egui::ImeEvent::Commit(text)) => {
                            ime |= !text.is_empty();
                            composing = false;
                        }
                        egui::Event::Ime(egui::ImeEvent::Disabled) => composing = false,
                        _ => {}
                    }
                }
                let mut submit = false;
                if !ime && !intercept {
                    input.events.retain(|event| {
                        if let egui::Event::Key {
                            key: egui::Key::Enter,
                            pressed: true,
                            repeat,
                            modifiers,
                            ..
                        } = event
                        {
                            if *modifiers == egui::Modifiers::NONE {
                                submit |= !repeat;
                                return false;
                            }
                        }
                        true
                    });
                }
                submit
            });
        ui.data_mut(|d| d.insert_temp(composing_id, composing));
        let scroll = egui::ScrollArea::vertical()
            .id_salt(editor.with("scroll"))
            .max_height(height)
            .min_scrolled_height(0.)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                interface::text_area(text)
                    .id(editor)
                    .return_key(egui::KeyboardShortcut::new(
                        egui::Modifiers::CTRL,
                        egui::Key::Enter,
                    ))
                    .min_size(Vec2::new(0., height))
                    .desired_rows(2)
                    .desired_width(f32::INFINITY)
                    .hint_text(
                        RichText::new("Message Agent… @ to mention").color(interface::MUTED),
                    )
                    .show(ui)
            });
        let mut out = scroll.inner;
        let popup = if escape {
            out.response.surrender_focus();
            None
        } else {
            out.cursor_range
                .and_then(|c| mentions::query(text, c.primary.ccursor.index))
        };
        let Some((range, prefix)) = popup else {
            ui.ctx().data_mut(|d| d.insert_temp(marker, false));
            self.chat.mention_index = 0;
            return submit;
        };
        let hits = self
            .p()
            .nodes
            .iter()
            .rev()
            .filter(|n| n.concept_kind.is_some())
            .map(|n| (mentions::concept_handle(n), n.title.clone()))
            .filter(|(h, _)| mentions::valid_handle(h) && h.starts_with(&prefix))
            .take(6)
            .collect::<Vec<_>>();
        ui.ctx()
            .data_mut(|d| d.insert_temp(marker, !hits.is_empty()));
        if hits.is_empty() {
            return submit;
        }
        if next {
            self.chat.mention_index = (self.chat.mention_index + 1) % hits.len();
        }
        if previous {
            self.chat.mention_index = (self.chat.mention_index + hits.len() - 1) % hits.len();
        }
        let selected = self.chat.mention_index.min(hits.len() - 1);
        egui::Area::new(editor.with("candidates"))
            .order(egui::Order::Foreground)
            .pivot(egui::Align2::LEFT_BOTTOM)
            .fixed_pos(scroll.inner_rect.left_top())
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_max_width(scroll.inner_rect.width());
                    for (i, (handle, title)) in hits.iter().enumerate() {
                        if ui
                            .selectable_label(selected == i, format!("@{handle}  ·  {title}"))
                            .clicked()
                            || (accept && selected == i)
                        {
                            text.replace_range(range.clone(), &format!("@{handle} "));
                            let at = text[..range.start].chars().count() + handle.len() + 2;
                            out.state
                                .cursor
                                .set_char_range(Some(egui::text::CCursorRange::one(
                                    egui::text::CCursor::new(at),
                                )));
                            out.state.store(ui.ctx(), out.response.id);
                            out.response.request_focus();
                            ui.ctx().data_mut(|d| d.insert_temp(marker, false));
                            self.chat.mention_index = 0;
                            break;
                        }
                    }
                });
            });
        submit
    }
}

fn studio_authorization_requests<'a>(project: &'a Project, shot: &'a str) -> impl Iterator<Item = &'a Job> + 'a {
    project.jobs.iter().rev().filter(move |job| {
        job.shot.as_deref().is_none_or(|id| id == shot)
            && desktop_generation::studio_sign_in_required(job)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_only_prompts_for_saved_jobs_awaiting_studio_access() {
        let mut project = fixture();
        let blocked = Job {
            submission_id: "blocked-concept".into(),
            status: "awaiting_agent".into(),
            download_error: "The production Studio connection needs sign-in.".into(),
            mcp: Some(Box::new(control_mcp::McpJob { desktop: true, ..Default::default() })),
            ..Default::default()
        };
        project.jobs = vec![
            blocked.clone(),
            Job { submission_id: "blocked-shot".into(), shot: Some("pinned-shot".into()), ..blocked.clone() },
            Job { submission_id: "other-shot".into(), shot: Some("other".into()), ..blocked.clone() },
            Job { submission_id: "failed-reference".into(), download_error: "A frozen reference needs one exact Studio Library binding.".into(), ..blocked.clone() },
            Job { submission_id: "uncertain".into(), status: "submission_unknown".into(), ..blocked.clone() },
            Job { submission_id: "imported".into(), downloaded: true, ..blocked },
        ];
        let pending = studio_authorization_requests(&project, "pinned-shot")
            .map(|job| job.submission_id.as_str())
            .collect::<Vec<_>>();
        assert_eq!(pending, ["blocked-shot", "blocked-concept"]);
    }

    fn fixture() -> Project {
        let mut p = Project::new("Film fixture");
        p.notes = "<<unrelated secret>>".into();
        p.scenes.push(Scene {
            id: "scene".into(),
            title: "Quay".into(),
            description: "At dawn".into(),
            ..Default::default()
        });
        p.shots.push(Shot {
            id: "pinned-shot".into(),
            scene: "scene".into(),
            title: "Wide shot".into(),
            description: "People trade on the quay".into(),
            duration: 4.,
            ..Default::default()
        });
        let a = p.add_concept(ConceptKind::Character);
        let b = p.add_concept(ConceptKind::Character);
        let c = p.add_concept(ConceptKind::Character);
        for (id, handle, prompt) in [
            (&a, "writer", "A text-only author"),
            (&b, "skipper", "A local skipper"),
            (&c, "other", "<<unrelated secret>>"),
        ] {
            let node = p.nodes.iter_mut().find(|n| &n.id == id).unwrap();
            node.reference_name = handle.into();
            node.prompt = prompt.into();
        }
        p.story_links.push(storyworld::StoryLink {
            from: a.clone(),
            to: b,
            relation: "writes about".into(),
            note: "Document this as a theory, not a fact".into(),
            source: "Production bibliography".into(),
        });
        p.story_links.push(storyworld::StoryLink {
            from: a,
            to: c,
            relation: "off-limits".into(),
            note: "<<unrelated secret>>".into(),
            ..Default::default()
        });
        p
    }

    #[test]
    fn strict_snapshot_and_bounded_history_exclude_unmentioned_data_and_media() {
        let mut p = fixture();
        p.assets.push(Asset {
            id: "asset".into(),
            path: "/private/dailies/take.mov".into(),
            kind: Kind::Video,
            ..Default::default()
        });
        p.shots[0].video_asset = Some("asset".into());
        let text = "How is @writer related to @skipper?";
        let snapshot = pinned_context(&p, "pinned-shot", text).unwrap();
        let mut record = Conversation::default();
        for i in 0..7 {
            record.pairs.push(Pair {
                question: format!("earlier {i}"),
                answer: "Answer".into(),
                state: PairState::Complete,
                activity: Vec::new(),
                route: None,
            });
        }
        record.pairs.push(Pair {
            question: "stopped reply".into(),
            answer: "not in new context".into(),
            state: PairState::Stopped,
            activity: Vec::new(),
            route: None,
        });
        let v: Value = serde_json::from_str(&envelope(text, &snapshot, &record, None)).unwrap();
        assert_eq!(v["pinned_context"]["shot"]["id"], "pinned-shot");
        assert_eq!(
            v["pinned_context"]["mentioned_concepts"][0]["backstory"],
            "A text-only author"
        );
        assert_eq!(
            v["pinned_context"]["relationships_between_mentions"][0]["source"],
            "Production bibliography"
        );
        assert_eq!(
            v["pinned_context"]["relationships_between_mentions"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert_eq!(v["previous_messages"].as_array().unwrap().len(), 5);
        let payload = v.to_string();
        assert!(!payload.contains("/private/"));
        assert!(!payload.contains("<<unrelated secret>>"));
        assert!(!payload.contains("stopped reply"));
        assert!(pinned_context(&p, "pinned-shot", "@missing").is_err());
        assert!(p.shots[0].concept_variants.is_empty());
    }

    #[test]
    fn draft_and_conversations_survive_reopen_new_chat_and_stop_never_erases_draft() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("chat.sqlite");
        let pin = ("project".into(), "shot".into());
        let mut c = Chat::default();
        let first;
        {
            let store = store::Store::open(&path).unwrap();
            assert!(c.prepare_record(&store, &pin));
            let initial = c.records.get_mut(&pin).unwrap();
            initial.draft = "A draft that must survive".into();
            first = initial.id.clone();
            assert!(c.save(&store, &pin));
            c.active = Some(Active {
                pin: pin.clone(),
                id: "turn1".into(),
                question: initial_question(),
                answer: String::new(),
                started: false,
                stopping: true,
                route: None,
                tool: None,
                activity: Vec::new(),
                mcp_turn: None,
            });
            c.apply(
                &store,
                Update::Text {
                    id: "another-turn".into(),
                    answer: "Incorrect answer".into(),
                },
            );
            c.apply(
                &store,
                Update::Finished {
                    id: "turn1".into(),
                    outcome: Outcome::Interrupted,
                },
            );
            assert_eq!(c.records[&pin].draft, initial_question());
            c.new_chat(&store, &pin);
            assert_ne!(c.records[&pin].id, first);
            assert!(c.records[&pin].draft.is_empty());
            c.set_mode(&store, Mode::External);
        }
        let store = store::Store::open(&path).unwrap();
        let mut c = Chat::load(&store);
        assert!(c.mode == Mode::External);
        assert_eq!(store.chat_history(&pin.0).unwrap().len(), 2);
        assert!(c.open_history(&store, &pin, &first));
        assert_eq!(c.records[&pin].draft, initial_question());
        assert!(c.records[&pin].pairs.is_empty());
        assert!(store.chat_history("another-project").unwrap().is_empty());
    }
    #[test]
    fn responses_send_explains_which_setting_is_blocking_it() {
        let profile = Profile {
            endpoint: "https://proxy.example/v1/responses".into(),
            model: "proxy-model".into(),
            ..Default::default()
        };
        let mut chat = Chat {
            mode: Mode::Responses,
            responses: profile.clone(),
            response_settings: profile,
            ..Default::default()
        };
        assert_eq!(
            chat.configuration_problem(),
            Some("Set an API key or an environment variable in Agent settings.")
        );
        chat.response_key = "Bearer test-key".into();
        assert!(chat
            .configuration_problem()
            .unwrap()
            .contains("single printable token"));
        chat.response_key = "test-key".into();
        assert!(chat.configuration_ready());
        chat.response_settings.model = "another-model".into();
        assert_eq!(
            chat.configuration_problem(),
            Some("Save the endpoint and model in Agent settings.")
        );
    }
    #[test]
    fn responses_persists_the_variable_name_and_reports_a_missing_environment_value() {
        let temp = tempfile::tempdir().unwrap();
        let store = store::Store::open(&temp.path().join("prefs.sqlite")).unwrap();
        let mut chat = Chat::default();
        chat.set_mode(&store, Mode::Responses);
        chat.response_settings.model = "test-model".into();
        chat.response_settings.key_env = "STORYCRAFT_TEST_MISSING_RESPONSES_KEY".into();
        chat.response_key = "unused-session-secret".into();
        chat.save_response_settings(&store);
        let saved = store.chat_mode().unwrap().unwrap();
        assert!(saved.contains("STORYCRAFT_TEST_MISSING_RESPONSES_KEY"));
        assert!(!saved.contains("unused-session-secret"));
        let reloaded = Chat::load(&store);
        assert!(reloaded.response_key.is_empty());
        assert_eq!(
            reloaded.configuration_problem(),
            Some("The saved API key variable is missing from Storycraft's environment.")
        );
    }

    #[test]
    fn responses_endpoint_and_model_persist_but_not_key_and_history_never_changes_provider() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("prefs.sqlite");
        let store = store::Store::open(&path).unwrap();
        let mut c = Chat::default();
        c.set_mode(&store, Mode::Responses);
        c.response_key = "previous-secret".into();
        c.response_settings = Profile {
            endpoint: "https://models.example/v1/responses".into(),
            model: "example-model".into(),
            ..Default::default()
        };
        assert!(
            !c.configuration_ready(),
            "unsaved settings must not enable Send"
        );
        c.save_response_settings(&store);
        assert!(
            c.response_key.is_empty(),
            "switching hosts must not reuse keys"
        );
        assert!(
            !c.configuration_ready(),
            "a non-local endpoint requires an explicit key"
        );
        c.response_key = "fixture-key".into();
        assert!(c.configuration_ready());
        let route = c.route().unwrap();
        let pref = store.chat_mode().unwrap().unwrap();
        assert!(!pref.contains("fixture-key"));
        assert!(!pref.contains("previous-secret"));
        let reloaded = Chat::load(&store);
        assert!(reloaded.mode == Mode::Responses && reloaded.response_key.is_empty());
        assert_eq!(reloaded.route().as_deref(), Some(route.as_str()));
        c.set_mode(&store, Mode::Codex);
        c.set_mode(&store, Mode::Responses);
        assert_eq!(c.route(), Some(route.clone()));
        let mut record = Conversation::default();
        for (question, provider) in [
            ("Codex private", None),
            ("Other model", Some("other".into())),
            ("Same provider", Some(route.clone())),
        ] {
            record.pairs.push(Pair {
                question: question.into(),
                answer: "Answer".into(),
                state: PairState::Complete,
                activity: Vec::new(),
                route: provider,
            });
        }
        let output = envelope("Now", &json!({}), &record, Some(&route));
        assert!(output.contains("Same provider"));
        assert!(!output.contains("Codex private"));
        assert!(!output.contains("Other model"));
    }
    #[test]
    fn studio_catalog_is_attached_only_by_opted_in_codex_discussion() {
        let mut studio = StudioCatalog {
            ids: vec!["flux-3-omni".into()],
            state: StudioState::Connected,
            ..Default::default()
        };
        let mut c = json!({"shot":{"id":"A"}});
        studio.decorate(Mode::Codex, &mut c);
        assert!(c.get("bfl_studio_model_catalog").is_none());
        studio.attach_next = true;
        studio.decorate(Mode::Responses, &mut c);
        studio.decorate(Mode::External, &mut c);
        assert!(c.get("bfl_studio_model_catalog").is_none());
        studio.decorate(Mode::Codex, &mut c);
        assert_eq!(
            c["bfl_studio_model_catalog"]["model_ids"],
            json!(["flux-3-omni"])
        );
        studio.reset();
        assert!(studio.ids.is_empty() && !studio.attach_next);
    }
    fn initial_question() -> String {
        "A draft that must survive".into()
    }

    #[cfg(unix)]
    #[test]
    fn native_drawer_send_streams_saved_reply_and_external_has_no_composer() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let p = fixture();
        let pin = (p.id.clone(), "pinned-shot".into());
        let store = store::Store::open(&dir.path().join("workspace.sqlite")).unwrap();
        let mut app = App::with_context(
            &ctx,
            dir.path().into(),
            store,
            Workspace {
                projects: vec![p],
                ..Default::default()
            },
        );
        let original = serde_json::to_value(app.p()).unwrap();
        app.chat.runtime = Some(codex_chat::tests::fake(
            dir.path().canonicalize().unwrap(),
            "reply",
        ));
        assert!(app.chat.prepare_record(&app.store, &pin));
        app.chat.records.get_mut(&pin).unwrap().draft = "Discuss @writer".into();
        app.chat.action(Action::Check);
        let pump = |app: &mut App, done: fn(&App) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(6);
            while !done(app) {
                assert!(
                    Instant::now() < deadline,
                    "chat did not update: {}",
                    app.chat.notice
                );
                std::thread::sleep(Duration::from_millis(8));
                app.chat.update(&app.store);
            }
        };
        pump(&mut app, |a| a.chat.ready == Ready::SignedIn);
        let frame = |app: &mut App, events: Vec<egui::Event>| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(420., 600.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let mut id = pin.1.clone();
                        app.shot_chat(ui, &pin.0, &mut id);
                    });
                },
            )
        };
        let _ = frame(&mut app, vec![]);
        let layout = frame(&mut app, vec![]);
        let point = text_rect(&layout, "Send")
            .expect("The native Send control is visible")
            .center();
        let press = |pressed| egui::Event::PointerButton {
            pos: point,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let _ = frame(
            &mut app,
            vec![egui::Event::PointerMoved(point), press(true)],
        );
        let _ = frame(&mut app, vec![press(false)]);
        assert!(
            app.chat.active.is_some(),
            "the visible Send button must start exactly one request"
        );
        pump(&mut app, |a| a.chat.active.is_none());
        let saved = app.store.chat(&pin.0, &pin.1, None).unwrap();
        assert_eq!(saved.pairs.len(), 1);
        assert_eq!(saved.pairs[0].answer, "Pinned answer.");
        assert!(saved.draft.is_empty());
        assert_eq!(serde_json::to_value(app.p()).unwrap(), original);
        app.chat.set_mode(&app.store, Mode::External);
        let external = frame(&mut app, vec![]);
        assert!(text_rect(&external, "External MCP").is_some());
        assert!(text_rect(&external, "Send").is_none());
    }

    fn text_rect(output: &egui::FullOutput, expected: &str) -> Option<Rect> {
        fn find(shape: &egui::Shape, expected: &str) -> Option<Rect> {
            match shape {
                egui::Shape::Text(t) if t.galley.text() == expected => {
                    Some(t.visual_bounding_rect())
                }
                egui::Shape::Vec(children) => children.iter().find_map(|s| find(s, expected)),
                _ => None,
            }
        }
        output
            .shapes
            .iter()
            .find_map(|s| find(&s.shape, expected).filter(|r| s.clip_rect.contains_rect(*r)))
    }

    #[test]
    fn agent_reply_renders_markdown_and_keeps_image_sources_inert() {
        let ctx = egui::Context::default();
        let mut cache = egui_commonmark::CommonMarkCache::default();
        let output = ctx.run(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(420., 480.))),
            ..Default::default()
        }, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                render_reply(ui, &mut cache, "## Crewed cog\n\n- **Preserve the hull**\n\n![hidden](file:///example.png)");
            });
        });
        assert!(text_rect(&output, "Crewed cog").is_some());
        assert!(text_rect(&output, "Preserve the hull").is_some());
        assert!(text_rect(&output, "Image omitted").is_some());
    }

    #[test]
    fn production_drawer_shows_pending_and_streamed_responses() {
        responses_drawer(false, Vec2::new(1440., 760.));
    }

    #[test]
    fn compact_production_drawer_keeps_send_and_rejection_visible_with_long_draft() {
        responses_drawer(true, Vec2::new(740., 420.));
    }

    fn responses_drawer(reject: bool, size: Vec2) {
        use agent_responses::tests::{final_message, listen, read_request, settings};
        use std::io::Write;

        let server = listen();
        let profile = settings(&server);
        let receipt = server.try_clone().unwrap();
        let (release, hold) = mpsc::channel();
        let question = if reject {
            "Review the scene pacing.\n".repeat(35)
        } else {
            "Review the scene pacing.".into()
        };
        let expected = if reject {
            question.clone()
        } else {
            format!("{question}\n")
        };
        let worker = std::thread::spawn(move || {
            let (mut socket, _) = server.accept().unwrap();
            let (headers, request) = read_request(&mut socket);
            assert!(headers.starts_with("post /v1/responses http/1.1\r\n"));
            assert_eq!(request["model"], "fixture-model");
            let message = &request["input"][0];
            assert_eq!(message["role"], "user");
            let content = &message["content"][0];
            assert_eq!(content["type"], "input_text");
            let input: Value = serde_json::from_str(content["text"].as_str().unwrap()).unwrap();
            assert_eq!(input["question"], expected);
            assert_eq!(input["pinned_context"]["shot"]["id"], "pinned-shot");
            if reject {
                write!(
                    socket,
                    "HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\n\r\n"
                )
                .unwrap();
            } else {
                write!(
                    socket,
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n"
                )
                .unwrap();
                write!(
                    socket,
                    "data: {}\r\n\r\n",
                    json!({"type":"response.output_text.delta","output_index":0,"content_index":0,"delta":"Opening beat."})
                )
                .unwrap();
                hold.recv_timeout(Duration::from_secs(6)).unwrap();
                write!(
                    socket,
                    "data: {}\r\n\r\n",
                    json!({"type":"response.completed","response":final_message("Opening beat. Let the pause play.")})
                )
                .unwrap();
            }
        });

        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let project = fixture();
        let pin: Pin = (project.id.clone(), "pinned-shot".into());
        let store = store::Store::open(&dir.path().join("workspace.sqlite")).unwrap();
        let mut app = App::with_context(
            &ctx,
            dir.path().into(),
            store,
            Workspace {
                projects: vec![project],
                ..Default::default()
            },
        );
        app.page = Page::Storyboard;
        app.selected_shot = Some(pin.1.clone());
        app.ui.agent_open = true;
        app.chat.mode = Mode::Responses;
        app.chat.responses = profile.clone();
        app.chat.response_settings = profile;
        assert!(app.chat.prepare_record(&app.store, &pin));
        app.chat
            .records
            .get_mut(&pin)
            .unwrap()
            .draft
            .clone_from(&question);

        let frame = |app: &mut App, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::TopBottomPanel::top("test_header")
                        .exact_height(44.)
                        .show(ctx, |ui| {
                            ui.label("Production");
                        });
                    app.inspector(ctx);
                },
            )
        };
        let _ = frame(&mut app, vec![]);
        let layout = frame(&mut app, vec![]);
        let send = text_rect(&layout, "Send").expect("Send must stay visible");
        let point = if reject {
            send.center()
        } else {
            text_rect(&layout, &question)
                .expect("The draft is visible")
                .center()
        };
        let press = |pressed| egui::Event::PointerButton {
            pos: point,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let _ = frame(
            &mut app,
            vec![egui::Event::PointerMoved(point), press(true)],
        );
        let _ = frame(&mut app, vec![press(false)]);
        if !reject {
            let ctrl = egui::Modifiers::CTRL | egui::Modifiers::COMMAND;
            let key = |key, modifiers| egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            };
            let _ = frame(
                &mut app,
                vec![
                    key(egui::Key::End, egui::Modifiers::NONE),
                    key(egui::Key::Enter, ctrl),
                ],
            );
            assert!(app.chat.active.is_none());
            assert_eq!(app.chat.records[&pin].draft, format!("{question}\n"));
            let _ = frame(
                &mut app,
                vec![egui::Event::Key {
                    key: egui::Key::Enter,
                    physical_key: None,
                    pressed: false,
                    repeat: false,
                    modifiers: ctrl,
                }],
            );
            let _ = frame(
                &mut app,
                vec![
                    egui::Event::Ime(egui::ImeEvent::Disabled),
                    key(egui::Key::Enter, egui::Modifiers::NONE),
                ],
            );
        }
        assert!(app.chat.active.is_some());
        let layout = frame(&mut app, vec![]);
        assert!(text_rect(&layout, "Sending to Responses API…").is_some());
        assert!(text_rect(&layout, "Stop").is_some());

        let pump = |app: &mut App, done: fn(&Chat) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(6);
            while !done(&app.chat) {
                assert!(
                    Instant::now() < deadline,
                    "Responses request did not update"
                );
                std::thread::sleep(Duration::from_millis(8));
                app.chat.update(&app.store);
            }
        };
        if !reject {
            pump(&mut app, |c| {
                c.active.as_ref().is_some_and(|a| !a.answer.is_empty())
            });
            let _ = frame(&mut app, vec![]);
            let layout = frame(&mut app, vec![]);
            assert!(text_rect(&layout, "Opening beat.").is_some());
            assert!(
                text_rect(&layout, "You").unwrap().left()
                    > text_rect(&layout, "Responses API").unwrap().left(),
                "the user's message and the streaming reply should sit on opposite sides"
            );
            release.send(()).unwrap();
        }
        pump(&mut app, |c| c.active.is_none());
        worker.join().unwrap();
        receipt.set_nonblocking(true).unwrap();
        assert_eq!(
            receipt.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );

        let saved = app.store.chat(&pin.0, &pin.1, None).unwrap();
        let _ = frame(&mut app, vec![]);
        let layout = frame(&mut app, vec![]);
        if reject {
            assert_eq!(saved.draft, question);
            assert!(saved.pairs.is_empty());
            assert!(text_rect(&layout, "Send").is_some());
            assert!(text_rect(
                &layout,
                "The endpoint rejected access. Check the API key and model permissions."
            )
            .is_some());
        } else {
            assert!(saved.draft.is_empty());
            assert_eq!(saved.pairs.len(), 1);
            assert_eq!(saved.pairs[0].answer, "Opening beat. Let the pause play.");
            assert!(text_rect(&layout, &saved.pairs[0].answer).is_some());
            assert!(
                text_rect(&layout, "You").unwrap().left()
                    > text_rect(&layout, "Responses API").unwrap().left(),
                "the saved exchange should retain the sender alignment"
            );
        }
    }
}
