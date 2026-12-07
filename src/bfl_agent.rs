//! Standalone Studio OAuth broker. It never starts an inference turn, exposes
//! OAuth to chat, reads credential files, or accepts a server/tool name from UI.
use super::*;
use std::{
    collections::BTreeSet,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::RecvTimeoutError,
        Arc,
    },
};

const NAME: &str = "storycraft_bfl_models";
const ORIGIN: &str = "https://bfl-studio.preview.bfl.ai";
const SCOPE: &str = "models:read";
const TOOL: &str = "list_models";
pub(super) const SERVER_CONFIG: &str = r#"mcp_servers = { storycraft_bfl_models = { enabled = true, url = "https://bfl-studio.preview.bfl.ai/mcp", scopes = ["models:read"], enabled_tools = ["list_models"], default_tools_approval_mode = "prompt" } }"#;

#[derive(Clone, Copy)]
pub(crate) enum Operation {
    Check,
    SignIn,
    ReadCatalog,
}
pub(crate) enum Event {
    NeedSignIn,
    Authorize(String),
    Connected,
    Catalog(Vec<String>),
    Failed(&'static str),
}

pub(crate) struct Channel {
    send: Sender<Operation>,
    receive: Receiver<Event>,
    stop: Arc<AtomicBool>,
}
impl Channel {
    pub(crate) fn start() -> Self {
        Self::start_with(|| Launch::profile(true))
    }
    fn start_with(launch: impl FnOnce() -> Result<Launch, &'static str> + Send + 'static) -> Self {
        let (send, actions) = mpsc::channel();
        let (out, receive) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let cancel = stop.clone();
        thread::spawn(move || {
            if let Err(message) = launch()
                .and_then(Process::start)
                .and_then(|process| Broker::run(process, &actions, &out, &cancel))
            {
                let _ = out.send(Event::Failed(message));
            }
        });
        Self {
            send,
            receive,
            stop,
        }
    }
    pub(crate) fn send(&self, op: Operation) -> bool {
        self.send.send(op).is_ok()
    }
    pub(crate) fn receive(&self) -> Option<Event> {
        match self.receive.try_recv() {
            Ok(event) => Some(event),
            Err(mpsc::TryRecvError::Disconnected) => {
                Some(Event::Failed("The Studio connection closed."))
            }
            Err(mpsc::TryRecvError::Empty) => None,
        }
    }
}

impl Drop for Channel {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

struct Broker<'a> {
    io: Process,
    stop: &'a AtomicBool,
    updates: &'a Sender<Event>,
    next: u64,
    /// OAuth completion may arrive before its RPC response.
    notifications: std::collections::VecDeque<Value>,
}
impl<'a> Broker<'a> {
    fn run(
        io: Process,
        actions: &'a Receiver<Operation>,
        updates: &'a Sender<Event>,
        stop: &'a AtomicBool,
    ) -> Result<(), &'static str> {
        let mut b = Self {
            io,
            stop,
            updates,
            next: 0,
            notifications: Default::default(),
        };
        let init=b.rpc("initialize",json!({"clientInfo":{"name":"storycraft_bfl_catalog","title":"Storycraft Studio Catalog","version":env!("CARGO_PKG_VERSION")},"capabilities":{"experimentalApi":true}}))?;
        if init["userAgent"].as_str().is_none()
            || !init["codexHome"]
                .as_str()
                .is_some_and(|s| same_cwd(s, &b.io.codex_home))
        {
            return Err("The Studio broker did not verify its separate Codex home.");
        }
        b.io.write(json!({"method":"initialized"}))?;
        while let Ok(op) = actions.recv() {
            let event = match op {
                Operation::Check => {
                    if b.inventory(None)? {
                        Event::Connected
                    } else {
                        Event::NeedSignIn
                    }
                }
                Operation::SignIn => {
                    if !b.inventory(None)? {
                        b.login()?;
                        if !b.inventory(None)? {
                            return Err("Studio login completed but the read-only catalog could not be verified.");
                        }
                    }
                    Event::Connected
                }
                Operation::ReadCatalog => Event::Catalog(b.catalog()?),
            };
            if updates.send(event).is_err() {
                break;
            }
        }
        Ok(())
    }

    fn receive(&mut self, deadline: Instant) -> Result<Value, &'static str> {
        loop {
            // The UI can close this broker during an OAuth wait, dropping the
            // trusted loopback callback together with the process. Never launch
            // a second OAuth attempt behind an already-displayed link.
            if self.stop.load(Ordering::Acquire) {
                return Err("Studio connection closed.");
            }
            if Instant::now() > deadline {
                return Err("Studio did not respond before the connection timed out.");
            }
            match self.io.output.recv_timeout(Duration::from_millis(50)) {
                Ok(Ok(v)) => {
                    if v["method"].is_string() && !v["id"].is_null() {
                        self.io.write(json!({"id":v["id"],"error":{"code":-32601,"message":"The read-only Studio catalog does not support provider requests or tool approvals."}}))?;
                    } else {
                        return Ok(v);
                    }
                }
                Ok(Err(())) => return Err("The Studio broker returned invalid protocol output."),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    return Err("The Studio broker stopped before completing the request.")
                }
            }
        }
    }
    fn rpc(&mut self, method: &str, params: Value) -> Result<Value, &'static str> {
        self.next += 1;
        self.io
            .write(json!({"id":self.next,"method":method,"params":params}))?;
        let deadline = Instant::now() + Duration::from_secs(25);
        loop {
            let v = self.receive(deadline)?;
            if v["id"].as_u64() == Some(self.next) {
                if !v["error"].is_null() {
                    return Err("Studio rejected the read-only operation. Check sign-in or use the existing external-agent setup.");
                }
                return Ok(v["result"].clone());
            }
            if v["method"] == "mcpServer/oauthLogin/completed" && self.notifications.len() < 8 {
                self.notifications.push_back(v);
            }
        }
    }
    fn inventory(&mut self, thread: Option<&str>) -> Result<bool, &'static str> {
        let mut p = json!({"limit":20,"detail":"toolsAndAuthOnly"});
        if let Some(id) = thread {
            p["threadId"] = json!(id);
        }
        // Query all servers rather than hiding an unexpected server with a
        // serverName filter; the profile is valid only with our exact BFL entry.
        let inventory = self.rpc("mcpServerStatus/list", p)?;
        verify_inventory(&inventory)
    }
    fn login(&mut self) -> Result<(), &'static str> {
        let result = self.rpc(
            "mcpServer/oauth/login",
            json!({"name":NAME,"scopes":[SCOPE],"clientRegistration":"dcr","timeoutSecs":150}),
        )?;
        let url=result["authorizationUrl"].as_str().filter(|s|safe_oauth_url(s))
            .ok_or("Studio returned an unexpected sign-in link or requested broader permissions. No link was opened.")?;
        let attempt = result["loginId"]
            .as_str()
            .filter(|s| uuid::Uuid::parse_str(s).is_ok())
            .ok_or("Studio did not return an OAuth attempt ID.")?
            .to_owned();
        self.updates
            .send(Event::Authorize(url.into()))
            .map_err(|_| "Studio connection closed.")?;
        let deadline = Instant::now() + Duration::from_secs(155);
        loop {
            let v = if let Some(early) = self.notifications.pop_front() {
                early
            } else {
                self.receive(deadline)?
            };
            if v["method"] != "mcpServer/oauthLogin/completed" {
                continue;
            }
            let p = &v["params"];
            if p["name"] != NAME || p["loginId"] != attempt || !p["threadId"].is_null() {
                continue;
            }
            return if p["success"] == true {
                Ok(())
            } else {
                Err("Studio sign-in did not complete. You can start again from Agent settings.")
            };
        }
    }
    fn catalog(&mut self) -> Result<Vec<String>, &'static str> {
        if !self.inventory(None)? {
            return Err("Sign in to BFL Studio before reading the catalog.");
        }
        let cwd = self.io.cwd.clone();
        // This thread is only a private container for the configured MCP client;
        // we never send turn/start (or any other request that runs a model).
        let r = self.rpc(
            "thread/start",
            json!({"cwd":cwd,"modelProvider":"openai","approvalPolicy":"on-request",
            "sandbox":"read-only","ephemeral":true,"environments":[],"runtimeWorkspaceRoots":[],
            "dynamicTools":[],"selectedCapabilityRoots":[] }),
        )?;
        if r["approvalPolicy"] != "on-request"
            || r["sandbox"]["type"] != "readOnly"
            || r["sandbox"]["networkAccess"] == true
            || r["thread"]["ephemeral"] != true
            || !r["instructionSources"]
                .as_array()
                .is_some_and(Vec::is_empty)
            || !r["cwd"].as_str().is_some_and(|s| same_cwd(s, &cwd))
        {
            return Err("The Studio broker did not verify a private, read-only client thread.");
        }
        let thread = r["thread"]["id"]
            .as_str()
            .filter(|s| uuid::Uuid::parse_str(s).is_ok())
            .ok_or("Studio did not return a client thread ID.")?
            .to_owned();
        if !self.inventory(Some(&thread))? {
            return Err("The client thread did not verify the one permitted Studio tool.");
        }
        let value = self.rpc(
            "mcpServer/tool/call",
            json!({"threadId":thread,"server":NAME,"tool":TOOL,"arguments":{}}),
        )?;
        self.rpc("thread/unsubscribe", json!({"threadId":thread}))?;
        model_ids(&value)
    }
}

fn safe_oauth_url(s: &str) -> bool {
    if s.len() > 4096 {
        return false;
    }
    let Ok(u) = reqwest::Url::parse(s) else {
        return false;
    };
    if u.origin().ascii_serialization() != ORIGIN
        || u.path() != "/oauth/authorize"
        || !u.username().is_empty()
        || u.password().is_some()
        || u.fragment().is_some()
    {
        return false;
    }
    let mut query = BTreeMap::new();
    for (k, v) in u.query_pairs() {
        if query.insert(k, v).is_some() {
            return false;
        }
    }
    if query.keys().any(|k| {
        !matches!(
            k.as_ref(),
            "scope"
                | "response_type"
                | "client_id"
                | "redirect_uri"
                | "state"
                | "code_challenge"
                | "code_challenge_method"
                | "resource"
        )
    }) {
        return false;
    }
    if query
        .get("resource")
        .is_some_and(|v| v != crate::studio_mcp::ENDPOINT)
    {
        return false;
    }
    let exactly = |name: &str, value: &str| query.get(name).is_some_and(|v| v == value);
    let present = |name: &str| query.get(name).is_some_and(|v| !v.is_empty());
    if !(exactly("scope", SCOPE)
        && exactly("response_type", "code")
        && exactly("code_challenge_method", "S256")
        && present("code_challenge")
        && present("state")
        && present("client_id"))
    {
        return false;
    }
    let callback = query
        .get("redirect_uri")
        .and_then(|s| reqwest::Url::parse(s).ok());
    callback.is_some_and(|c| {
        c.scheme() == "http"
            && matches!(c.host_str(), Some("127.0.0.1" | "localhost"))
            && c.port().is_some()
            && c.username().is_empty()
            && c.password().is_none()
            && c.fragment().is_none()
    })
}

fn verify_inventory(result: &Value) -> Result<bool, &'static str> {
    let e = "The Studio broker has unexpected servers or tools. No tool was called.";
    let entries = result["data"].as_array().ok_or(e)?;
    if entries.len() != 1 || !result["nextCursor"].is_null() {
        return Err(e);
    }
    let v = &entries[0];
    if v["name"] != NAME
        || v["httpOrigin"] != ORIGIN
        || !v["environmentId"].is_null()
        || !v["pluginId"].is_null()
    {
        return Err(e);
    }
    let tools = v["tools"].as_object().ok_or(e)?;
    if tools.keys().any(|name| name != TOOL) {
        return Err(e);
    }
    match v["authStatus"].as_str() {
        Some("oAuth")
            if v["toolsError"].is_null() && tools.len() == 1 && tools[TOOL]["name"] == TOOL =>
        {
            Ok(true)
        }
        Some("notLoggedIn" | "unknown") if tools.is_empty() => Ok(false),
        _ => Err(e),
    }
}

fn model_ids(v: &Value) -> Result<Vec<String>, &'static str> {
    let e = "Studio did not return a readable model catalog. Nothing was added to chat.";
    if v["isError"] == true {
        return Err(e);
    }
    let mut views = vec![v["structuredContent"].clone()];
    if let Some(items) = v["content"].as_array() {
        for item in items.iter().take(4).filter(|v| v["type"] == "text") {
            if let Some(text) = item["text"].as_str() {
                if let Ok(parsed) = serde_json::from_str::<Value>(text) {
                    views.push(parsed);
                }
            }
        }
    }
    let mut ids = BTreeSet::new();
    for candidate in &views {
        let Some(list) = candidate
            .as_array()
            .or_else(|| candidate["models"].as_array())
            .or_else(|| candidate["data"]["models"].as_array())
            .or_else(|| candidate["data"].as_array())
        else {
            continue;
        };
        for row in list.iter().take(80) {
            let key = row
                .as_str()
                .or_else(|| row["id"].as_str())
                .or_else(|| row["modelId"].as_str())
                .or_else(|| row["model_id"].as_str())
                .or_else(|| row["model"].as_str());
            if let Some(key) = key.filter(|s| {
                s.starts_with("flux-")
                    && s.len() <= 72
                    && s.bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            }) {
                ids.insert(key.to_owned());
            }
        }
    }
    if ids.is_empty() {
        return Err(e);
    }
    Ok(ids.into_iter().take(40).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn status(auth: &str, tools: Value) -> Value {
        json!({"data":[{"name":NAME,"httpOrigin":ORIGIN,"authStatus":auth,"tools":tools}],"nextCursor":null})
    }
    #[test]
    fn runtime_inventory_fails_closed_if_scope_or_tools_drift() {
        assert_eq!(
            verify_inventory(&status("notLoggedIn", json!({}))),
            Ok(false)
        );
        assert_eq!(
            verify_inventory(&status(
                "oAuth",
                json!({"list_models":{"name":"list_models"}})
            )),
            Ok(true)
        );
        for toolset in [
            json!({"generate":{"name":"generate"}}),
            json!({"list_models":{"name":"generate"}}),
            json!({}),
        ] {
            assert!(verify_inventory(&status("oAuth", toolset)).is_err());
        }
        let mut redirected = status("oAuth", json!({"list_models":{"name":"list_models"}}));
        redirected["data"][0]["httpOrigin"] = json!("https://other.invalid");
        assert!(verify_inventory(&redirected).is_err());
        let mut extra = status("notLoggedIn", json!({}));
        extra["data"]
            .as_array_mut()
            .unwrap()
            .push(json!({"name":"extra"}));
        assert!(verify_inventory(&extra).is_err());
    }

    #[test]
    fn oauth_link_has_exact_https_origin_scope_and_local_pkce_callback() {
        let base=format!("{ORIGIN}/oauth/authorize?response_type=code&client_id=local&redirect_uri=http%3A%2F%2F127.0.0.1%3A8080%2Fcallback&scope=models%3Aread&state=pkce-state&code_challenge=challenge&code_challenge_method=S256");
        assert!(safe_oauth_url(&base));
        for link in [
            base.replace("https", "http"),
            base.replace("preview.bfl.ai", "preview.bfl.ai.evil.invalid"),
            base.replace("models%3Aread", "models%3Aread%20generations%3Arun"),
            base.replace("models%3Aread", ""),
            base.replace("127.0.0.1", "bad.invalid"),
            base.replace("S256", "plain"),
            format!("{base}&scope=models%3Aread"),
            format!("{base}&next=https://evil.invalid"),
        ] {
            assert!(!safe_oauth_url(&link), "{link}");
        }
    }

    #[test]
    fn only_deduped_model_ids_cross_into_the_agent_context() {
        let answer = json!({"content":[{"type":"text","text":json!({"models":[
            {"id":"flux-3-omni","url":"https://a.invalid/not-model"},
            {"id":"flux-3-omni"}, {"id":"bogus"}, {"id":"flux-\"badurl/"}]}).to_string()}]});
        assert_eq!(model_ids(&answer).unwrap(), vec!["flux-3-omni".to_owned()]);
        assert!(model_ids(&json!({"isError":true,"structuredContent":answer})).is_err());
    }

    #[cfg(unix)]
    fn fake(root: PathBuf, case: &str) -> Channel {
        let case = case.to_owned();
        Channel::start_with(move || {
            let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/bfl-agent.py");
            let mut command = Command::new("python3");
            command.arg(fixture).arg(case).current_dir(&root);
            Ok(Launch {
                command,
                cwd: root.clone(),
                codex_home: root,
            })
        })
    }
    #[cfg(unix)]
    fn from(c: &Channel) -> Event {
        c.receive.recv_timeout(Duration::from_secs(6)).unwrap()
    }
    #[cfg(unix)]
    #[test]
    fn restores_a_saved_studio_session_with_an_inventory_check() {
        let root = tempfile::tempdir().unwrap();
        let channel = fake(root.path().canonicalize().unwrap(), "returning");
        assert!(channel.send(Operation::Check));
        assert!(matches!(from(&channel), Event::Connected));
    }

    #[cfg(unix)]
    #[test]
    fn native_broker_handles_oauth_attempt_then_explicit_catalog_without_a_model_turn() {
        let root = tempfile::tempdir().unwrap();
        let c = fake(root.path().canonicalize().unwrap(), "ok");
        assert!(c.send(Operation::Check));
        assert!(matches!(from(&c), Event::NeedSignIn));
        assert!(c.send(Operation::SignIn));
        assert!(matches!(from(&c),Event::Authorize(url) if safe_oauth_url(&url)));
        assert!(matches!(from(&c), Event::Connected));
        assert!(c.send(Operation::ReadCatalog));
        assert!(
            matches!(from(&c),Event::Catalog(models) if models==vec!["flux-3-max","flux-3-omni"])
        );
    }
    #[cfg(unix)]
    #[test]
    fn native_broker_refuses_attacker_links_broader_scope_and_catalog_drift() {
        for scenario in ["hostile-link", "broader-scope", "catalog-drift"] {
            let root = tempfile::tempdir().unwrap();
            let c = fake(root.path().canonicalize().unwrap(), scenario);
            assert!(c.send(Operation::SignIn));
            if scenario == "catalog-drift" {
                assert!(matches!(from(&c), Event::Authorize(_)));
                assert!(matches!(from(&c), Event::Connected));
                assert!(c.send(Operation::ReadCatalog));
            }
            assert!(
                matches!(from(&c), Event::Failed(_)),
                "expected fail-closed result: {scenario}"
            );
        }
    }
}
