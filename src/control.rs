use super::*;
use crate::platform::PrivateOptions;
use serde_json::{json, Value};
#[cfg(unix)]
use std::os::unix::{
    fs::{FileTypeExt, MetadataExt, PermissionsExt},
    net::{UnixListener, UnixStream},
};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc, Arc,
    },
    thread,
};

const MAX_REQUEST: usize = 256 * 1024;
const MAX_RESPONSE: usize = 16 * 1024 * 1024;
const MAX_CLIENTS: usize = 8;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
const GUI_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    id: Value,
    method: String,
    #[serde(default)]
    params: Value,
}

pub struct ControlCall {
    pub id: Value,
    pub method: String,
    pub params: Value,
    pub reply: mpsc::Sender<Value>,
    deadline: Instant,
}

// There is deliberately no unauthenticated fallback listener.
#[cfg(windows)]
pub struct Controller {
    journal: Journal,
}
#[cfg(windows)]
impl Controller {
    pub fn start(_: &Path, _: ui_channel::Sender<Event>) -> Result<Self, String> {
        Err("This Windows preview supports local editing; Studio requires the private Unix MCP bridge.".into())
    }
}
#[cfg(unix)]
pub struct Controller {
    path: PathBuf,
    identity: (u64, u64),
    stop: Arc<AtomicBool>,
    accept: Option<thread::JoinHandle<()>>,
    _owner: File,
    journal: Journal,
}
#[cfg(unix)]
impl Controller {
    pub fn start(root: &Path, tx: ui_channel::Sender<Event>) -> Result<Self, String> {
        fs::create_dir_all(root).map_err(|e| e.to_string())?;
        let root = root.canonicalize().map_err(|e| e.to_string())?;
        let owner_path = root.join("storycraft.sock.lock");
        let owner = match fs::symlink_metadata(&owner_path) {
            Ok(meta) => {
                if !meta.file_type().is_file()
                    || meta.uid() != fs::metadata(&root).map_err(|e| e.to_string())?.uid()
                {
                    return Err("Unsafe control socket owner file".into());
                }
                let file = OpenOptions::new()
                    .read(true)
                    .write(true)
                    .open(&owner_path)
                    .map_err(|e| e.to_string())?;
                let opened = file.metadata().map_err(|e| e.to_string())?;
                if opened.ino() != meta.ino() || opened.dev() != meta.dev() {
                    return Err("Control socket owner changed while opening".into());
                }
                file
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => OpenOptions::new()
                .read(true)
                .write(true)
                .create_new(true)
                .private_file()
                .open(&owner_path)
                .map_err(|e| e.to_string())?,
            Err(e) => return Err(e.to_string()),
        };
        owner.try_lock().map_err(|_| {
            "Another Storycraft instance owns this workspace control socket".to_string()
        })?;
        owner
            .set_permissions(fs::Permissions::from_mode(0o600))
            .map_err(|e| e.to_string())?;
        let path = root.join("storycraft.sock");
        match fs::symlink_metadata(&path) {
            Ok(meta) => {
                if !meta.file_type().is_socket()
                    || meta.uid() != fs::metadata(&root).map_err(|e| e.to_string())?.uid()
                {
                    return Err("Refusing to replace a non-owned control socket path".into());
                }
                // A concurrent fork may retain a CLOEXEC listener briefly after its owner exits.
                // Keep the owner lock and socket inode fixed until that child execs or the probe expires.
                for attempt in 0..8 {
                    if socket_identity(&path) != Some((meta.dev(), meta.ino())) {
                        return Err("Control socket changed while checking its owner".into());
                    }
                    let socket =
                        socket2::Socket::new(socket2::Domain::UNIX, socket2::Type::STREAM, None)
                            .map_err(|e| format!("Cannot probe control socket: {e}"))?;
                    let address = socket2::SockAddr::unix(&path)
                        .map_err(|e| format!("Cannot probe control socket address: {e}"))?;
                    match socket.connect_timeout(&address, Duration::from_millis(10)) {
                        Ok(_) if attempt < 7 => {
                            thread::sleep(Duration::from_millis(10 << attempt.min(3)))
                        }
                        Ok(_) => {
                            return Err("A live Storycraft control socket already exists".into())
                        }
                        Err(e)
                            if matches!(
                                e.kind(),
                                std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                            ) && attempt < 7 =>
                        {
                            thread::sleep(Duration::from_millis(10 << attempt.min(3)))
                        }
                        Err(e)
                            if matches!(
                                e.kind(),
                                std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                            ) =>
                        {
                            return Err("A live Storycraft control socket already exists".into())
                        }
                        Err(e)
                            if matches!(
                                e.kind(),
                                std::io::ErrorKind::ConnectionRefused
                                    | std::io::ErrorKind::NotFound
                            ) =>
                        {
                            break
                        }
                        Err(e) => return Err(format!("Cannot verify stale control socket: {e}")),
                    }
                }
                if socket_identity(&path) != Some((meta.dev(), meta.ino())) {
                    return Err("Control socket changed during stale-owner check".into());
                }
                fs::remove_file(&path).map_err(|e| e.to_string())?;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.to_string()),
        }
        let journal = Journal::open(&root)?;
        let listener = UnixListener::bind(&path).map_err(|e| e.to_string())?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).map_err(|e| e.to_string())?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let identity = socket_identity(&path).ok_or("Control socket disappeared after bind")?;
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        let clients = Arc::new(AtomicUsize::new(0));
        let accept = thread::spawn(move || {
            while !stopping.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        if clients.fetch_add(1, Ordering::AcqRel) >= MAX_CLIENTS {
                            clients.fetch_sub(1, Ordering::AcqRel);
                            let _ = write_frame(
                                &mut stream,
                                &rpc_error(Value::Null, -32002, "Too many control connections"),
                            );
                            continue;
                        }
                        let clients = clients.clone();
                        let tx = tx.clone();
                        let stopping = stopping.clone();
                        thread::spawn(move || {
                            struct Permit(Arc<AtomicUsize>);
                            impl Drop for Permit {
                                fn drop(&mut self) {
                                    self.0.fetch_sub(1, Ordering::AcqRel);
                                }
                            }
                            let _permit = Permit(clients);
                            serve_client(stream, tx, &stopping);
                        });
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(20))
                    }
                    Err(_) => break,
                }
            }
        });
        Ok(Self {
            path,
            identity,
            stop,
            accept: Some(accept),
            _owner: owner,
            journal,
        })
    }
}
#[cfg(unix)]
impl Drop for Controller {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.accept.take() {
            let _ = thread.join();
        }
        if socket_identity(&self.path) == Some(self.identity) {
            let _ = fs::remove_file(&self.path);
        }
    }
}
#[cfg(unix)]
fn socket_identity(path: &Path) -> Option<(u64, u64)> {
    let m = fs::symlink_metadata(path).ok()?;
    m.file_type().is_socket().then_some((m.dev(), m.ino()))
}
fn rpc_error(id: Value, code: i64, message: &str) -> Value {
    json!({"id":id,"error":{"code":code,"message":message}})
}
#[cfg(unix)]
fn write_frame(stream: &mut UnixStream, value: &Value) -> Result<(), String> {
    stream
        .set_write_timeout(Some(REQUEST_TIMEOUT))
        .map_err(|e| e.to_string())?;
    let mut bytes = serde_json::to_vec(value).map_err(|e| e.to_string())?;
    if bytes.len() > MAX_RESPONSE {
        bytes = serde_json::to_vec(&rpc_error(
            value["id"].clone(),
            -32003,
            "Control response exceeds16MiB; request one project instead",
        ))
        .unwrap();
    }
    bytes.push(b'\n');
    stream.write_all(&bytes).map_err(|e| e.to_string())
}
#[cfg(unix)]
fn read_request(stream: &mut UnixStream) -> Result<Request, String> {
    let deadline = Instant::now() + REQUEST_TIMEOUT;
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .ok_or("Control request read timed out")?;
        stream
            .set_read_timeout(Some(remaining))
            .map_err(|e| e.to_string())?;
        let count = stream.read(&mut chunk).map_err(|e| e.to_string())?;
        if count == 0 {
            return Err("Control request must end with a newline".into());
        }
        let end = chunk[..count].iter().position(|b| *b == b'\n');
        let take = end.unwrap_or(count);
        if bytes.len() + take > MAX_REQUEST {
            return Err("Control request exceeds256KiB".into());
        }
        bytes.extend_from_slice(&chunk[..take]);
        if end.is_some() {
            break;
        }
    }
    let mut request: Request =
        serde_json::from_slice(&bytes).map_err(|e| format!("Invalid control JSON: {e}"))?;
    if !(request.id.is_string() || request.id.is_number() || request.id.is_null())
        || request.method.is_empty()
        || request.method.len() > 80
    {
        return Err("Invalid control request id or method".into());
    }
    if request.params.is_null() {
        request.params = json!({});
    }
    if !request.params.is_object() {
        return Err("Control params must be an object".into());
    }
    Ok(request)
}
#[cfg(unix)]
fn serve_client(mut stream: UnixStream, tx: ui_channel::Sender<Event>, stop: &AtomicBool) {
    let request = match read_request(&mut stream) {
        Ok(request) => request,
        Err(error) => {
            let _ = write_frame(&mut stream, &rpc_error(Value::Null, -32600, &error));
            return;
        }
    };
    if stop.load(Ordering::Acquire) {
        return;
    }
    let (reply, rx) = mpsc::channel();
    let id = request.id.clone();
    let deadline = Instant::now() + GUI_TIMEOUT;
    if tx
        .send(Event::Control(ControlCall {
            id: request.id,
            method: request.method,
            params: request.params,
            reply,
            deadline,
        }))
        .is_err()
    {
        let _ = write_frame(
            &mut stream,
            &rpc_error(id, -32001, "Storycraft document owner stopped"),
        );
        return;
    }
    loop {
        if stop.load(Ordering::Acquire) {
            return;
        }
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            let _ = write_frame(
                &mut stream,
                &rpc_error(
                    id,
                    -32001,
                    "GUI response timed out; retry mutations with the same operation_id",
                ),
            );
            return;
        };
        match rx.recv_timeout(remaining.min(Duration::from_millis(100))) {
            Ok(value) => {
                let _ = write_frame(&mut stream, &value);
                return;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(_) => {
                let _ = write_frame(
                    &mut stream,
                    &rpc_error(id, -32001, "Control response channel closed"),
                );
                return;
            }
        }
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Pending {
    before: Workspace,
    after: Workspace,
}
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Record {
    method: String,
    #[serde(default)]
    fingerprint: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    params: Option<Value>,
    result: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pending: Option<Pending>,
}
struct Journal {
    path: PathBuf,
    records: BTreeMap<String, Record>,
}
impl Journal {
    fn open(root: &Path) -> Result<Self, String> {
        let path = root.join("control-operations.json");
        let mut records: BTreeMap<String, Record> = match fs::symlink_metadata(&path) {
            Ok(meta) => {
                if !meta.file_type().is_file() || meta.len() > 64 * 1024 * 1024 {
                    return Err("Unsafe or oversized control operation journal".into());
                }
                let file = File::open(&path).map_err(|e| e.to_string())?;
                serde_json::from_reader(file.take(64 * 1024 * 1024 + 1))
                    .map_err(|e| format!("Cannot read control operation journal: {e}"))?
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
            Err(e) => return Err(e.to_string()),
        };
        let mut migrated = false;
        for record in records.values_mut() {
            if record.fingerprint.is_empty() {
                record.fingerprint = fingerprint(
                    record
                        .params
                        .as_ref()
                        .ok_or("Operation journal entry has no request fingerprint")?,
                )?;
                migrated = true;
            }
            if record.params.take().is_some() {
                migrated = true;
            }
        }
        let journal = Self { path, records };
        if migrated {
            journal.persist()?;
        }
        Ok(journal)
    }
    fn persist(&self) -> Result<(), String> {
        let bytes = serde_json::to_vec(&self.records).map_err(|e| e.to_string())?;
        if bytes.len() > 64 * 1024 * 1024 {
            return Err("Control operation journal exceeds64MiB".into());
        }
        let temp = self
            .path
            .with_file_name(format!(".control-operations-{}.tmp", id()));
        let result = (|| {
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .private_file()
                .open(&temp)
                .map_err(|e| e.to_string())?;
            file.write_all(&bytes).map_err(|e| e.to_string())?;
            file.sync_all().map_err(|e| e.to_string())?;
            fs::rename(&temp, &self.path).map_err(|e| e.to_string())?;
            File::open(self.path.parent().unwrap())
                .and_then(|f| f.sync_all())
                .map_err(|e| e.to_string())
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temp);
        }
        result
    }
    fn complete(&mut self, operation: &str) -> Result<(), String> {
        let prior = self.records[operation].clone();
        self.records.get_mut(operation).unwrap().pending = None;
        if let Err(error) = self.persist() {
            self.records.insert(operation.into(), prior);
            return Err(error);
        }
        Ok(())
    }
    fn execute(
        &mut self,
        workspace: &mut Workspace,
        method: &str,
        params: &Value,
        mutate: impl FnOnce(&mut Workspace) -> Result<Value, String>,
        mut save: impl FnMut(&Workspace) -> Result<(), String>,
    ) -> Result<Value, String> {
        let operation = string(params, "operation_id")?;
        if operation.len() > 256 {
            return Err("operation_id exceeds256 bytes".into());
        }
        if let Some(record) = self.records.get(&operation).cloned() {
            if record.method != method || record.fingerprint != fingerprint(params)? {
                return Err(
                    "operation_id was already used with a different method or payload".into(),
                );
            }
            if let Some(pending) = record.pending {
                let current = serde_json::to_value(&*workspace).map_err(|e| e.to_string())?;
                if current == serde_json::to_value(&pending.after).map_err(|e| e.to_string())? {
                    self.complete(&operation)?;
                    return Ok(record.result);
                }
                if current != serde_json::to_value(&pending.before).map_err(|e| e.to_string())? {
                    return Err("A pending operation conflicts with newer document edits; inspect its operation_id before continuing".into());
                }
                save(&pending.after)?;
                *workspace = pending.after;
                if let Err(error) = self.complete(&operation) {
                    return Err(format!(
                        "Journal completion failed; retry the same operation_id: {error}"
                    ));
                }
            }
            return Ok(record.result);
        }
        if let Some((pending, _)) = self.records.iter().find(|(_, r)| r.pending.is_some()) {
            return Err(format!(
                "Resolve pending operation {pending} before another document mutation"
            ));
        }
        let before = workspace.clone();
        let mut after = before.clone();
        let result = mutate(&mut after)?;
        let mut projects = std::collections::HashSet::new();
        for project in &after.projects {
            if !projects.insert(&project.id) {
                return Err("Duplicate project IDs".into());
            }
            project.validate().map_err(|e| e.to_string())?;
            for shot in &project.shots {
                if let Some(edit) = &shot.edit {
                    if shot.video_asset.as_ref().or(shot.asset.as_ref()) != Some(&edit.asset_id) {
                        return Err(format!(
                            "{} edit must reference its selected video asset",
                            shot.title
                        ));
                    }
                }
                for (asset, kind) in [
                    (shot.asset.as_ref(), None),
                    (shot.anchor_asset.as_ref(), Some(Kind::Image)),
                    (shot.video_asset.as_ref(), Some(Kind::Video)),
                ] {
                    if let Some(id) = asset {
                        if !project
                            .assets
                            .iter()
                            .any(|a| &a.id == id && kind.as_ref().is_none_or(|k| &a.kind == k))
                        {
                            return Err(format!(
                                "{} selects a missing or incompatible output asset",
                                shot.title
                            ));
                        }
                    }
                }
            }
        }
        self.records.insert(
            operation.clone(),
            Record {
                method: method.into(),
                fingerprint: fingerprint(params)?,
                params: None,
                result: result.clone(),
                pending: Some(Pending {
                    before: before.clone(),
                    after: after.clone(),
                }),
            },
        );
        // Keep the pending operation if rename preceded a synchronization error.
        self.persist()?;
        save(&after)?;
        *workspace = after;
        if let Err(error) = self.complete(&operation) {
            return Err(format!(
                "Journal completion failed; retry the same operation_id: {error}"
            ));
        }
        Ok(result)
    }
}

fn clone_project(
    source: &Project,
    name: &str,
    assets: bool,
    references: bool,
) -> Result<(Project, Value), String> {
    let mut copy = source.clone();
    copy.id = id();
    copy.name = name.into();
    copy.jobs.clear();
    let scenes: BTreeMap<_, _> = source.scenes.iter().map(|s| (s.id.clone(), id())).collect();
    let shots: BTreeMap<_, _> = source.shots.iter().map(|s| (s.id.clone(), id())).collect();
    let mut nodes: BTreeMap<_, _> = source.nodes.iter().map(|s| (s.id.clone(), id())).collect();
    for category in &source.design_categories {
        if let Some(workflow) = &category.workflow {
            for n in &workflow.nodes {
                nodes.entry(n.id.clone()).or_insert_with(id);
            }
        }
    }
    let assets_map: BTreeMap<_, _> = if assets {
        source.assets.iter().map(|a| (a.id.clone(), id())).collect()
    } else {
        BTreeMap::new()
    };
    copy.edit_audio.retain_mut(|clip| {
        let Some(asset) = assets_map.get(&clip.asset_id) else { return false; };
        if let crate::sequence::AudioScope::Scene(scene) = &mut clip.scope {
            let Some(key) = scenes.get(scene) else { return false; };
            *scene = key.clone();
        }
        clip.id = id();
        clip.asset_id = asset.clone();
        true
    });
    copy.scene_revisions = source
        .scene_revisions
        .iter()
        .filter_map(|(scene, revisions)| {
            let revision_list = revisions
                .iter()
                .map(|r| {
                    let mut r = r.clone();
                    r.id = id();
                    r.shots = r
                        .shots
                        .into_iter()
                        .filter_map(|(k, v)| Some((shots.get(&k)?.clone(), v)))
                        .collect();
                    r
                })
                .collect();
            Some((scenes.get(scene)?.clone(), revision_list))
        })
        .collect();
    copy.story_canvas.positions = source.story_canvas.positions.iter().filter_map(|(key, xy)| Some((nodes.get(key)?.clone(), *xy))).collect();
    for note in &mut copy.story_canvas.notes {
        note.concept_id = note.concept_id.as_ref().and_then(|key| nodes.get(key).cloned());
    }
    for board in &mut copy.board_library.boards {
        for card in &mut board.cards {
            card.local_asset = card.local_asset.as_ref().and_then(|id| assets_map.get(id).cloned());
            card.local_shot = card.local_shot.as_ref().and_then(|id| shots.get(id).cloned());
            card.local_concept = card.local_concept.as_ref().and_then(|id| nodes.get(id).cloned());
        }
    }
    for e in &mut copy.story_links {
        e.from = nodes.get(&e.from).ok_or("Missing linked concept")?.clone();
        e.to = nodes.get(&e.to).ok_or("Missing linked concept")?.clone();
    }
    for scene in &mut copy.scenes {
        scene.id = scenes[&scene.id].clone();
    }
    for shot in &mut copy.shots {
        shot.id = shots[&shot.id].clone();
        shot.scene = scenes
            .get(&shot.scene)
            .cloned()
            .unwrap_or(shot.scene.clone());
        shot.asset = None;
        shot.anchor_asset = None;
        shot.video_asset = None;
        shot.output_assets.clear();
        shot.take_edits.clear();
        shot.use_anchor = false;
        shot.edit = None;
        shot.continuity = None;
        shot.concept_variants = if references && assets {
            shot.concept_variants
                .iter()
                .filter_map(|(n, a)| Some((nodes.get(n)?.clone(), assets_map.get(a)?.clone())))
                .collect()
        } else {
            BTreeMap::new()
        };
    }
    fn remap_node(
        node: &mut Node,
        nodes: &BTreeMap<String, String>,
        shots: &BTreeMap<String, String>,
        assets: &BTreeMap<String, String>,
        references: bool,
    ) {
        node.id = nodes[&node.id].clone();
        node.graph_scope = node
            .graph_scope
            .as_ref()
            .and_then(|id| nodes.get(id).cloned());
        node.shot_id = node.shot_id.as_ref().and_then(|id| shots.get(id).cloned());
        if references {
            node.asset = node.asset.as_ref().and_then(|id| assets.get(id).cloned());
            node.reference_assets = node
                .reference_assets
                .iter()
                .filter_map(|id| assets.get(id).cloned())
                .collect();
            node.audio_assets.retain_mut(|variant| {
                if let Some(id) = assets.get(&variant.asset_id) {
                    variant.asset_id = id.clone();
                    true
                } else {
                    false
                }
            });
            node.selected_variant = node
                .selected_variant
                .as_ref()
                .and_then(|id| assets.get(id).cloned());
        } else {
            node.asset = None;
            node.reference_assets.clear();
            node.audio_assets.clear();
            node.selected_variant = None;
            node.bfl_library.clear();
            node.reference_consent = false;
        }
    }
    for node in &mut copy.nodes {
        remap_node(node, &nodes, &shots, &assets_map, references && assets);
    }
    for (from, to) in &mut copy.edges {
        *from = nodes
            .get(from)
            .ok_or("Clone has a missing graph source")?
            .clone();
        *to = nodes
            .get(to)
            .ok_or("Clone has a missing graph target")?
            .clone();
    }
    for category in &mut copy.design_categories {
        if let Some(workflow) = &mut category.workflow {
            for node in &mut workflow.nodes {
                remap_node(node, &nodes, &shots, &assets_map, references && assets);
            }
            for (from, to) in &mut workflow.edges {
                *from = nodes
                    .get(from)
                    .ok_or("Clone has a missing workflow source")?
                    .clone();
                if to != "$output" {
                    *to = nodes
                        .get(to)
                        .ok_or("Clone has a missing workflow target")?
                        .clone();
                }
            }
        }
    }
    if assets {
        for asset in &mut copy.assets {
            asset.id = assets_map[&asset.id].clone();
            if let Some(frame) = &mut asset.frame_provenance {
                if let Some(id) = assets_map.get(&frame.source_asset_id) {
                    frame.source_asset_id = id.clone();
                }
                if let Some(id) = shots.get(&frame.source_shot_id) {
                    frame.source_shot_id = id.clone();
                }
            }
        }
    } else {
        copy.assets.clear();
    }
    copy.validate().map_err(|e| e.to_string())?;
    Ok((
        copy,
        json!({"scenes":scenes,"shots":shots,"nodes":nodes,"assets":assets_map}),
    ))
}

impl App {
    pub(super) fn handle_control_call(&mut self, call: ControlCall) {
        let result = if Instant::now() > call.deadline {
            Err("Control request expired before execution".into())
        } else {
            self.control_command(&call.method, call.params)
        };
        let message = match result {
            Ok(result) => json!({"id":call.id,"result":result}),
            Err(message) => {
                json!({"id":call.id,"error":{"code":"command_error","message":message}})
            }
        };
        let _ = call.reply.send(message);
    }
    pub(super) fn control_command(&mut self, method: &str, params: Value) -> Result<Value, String> {
        if matches!(method, "agent.send" | "agent.status") {
            return self.agent_mcp_command(method, params);
        }
        if matches!(method, "audio.connection" | "audio.generate" | "audio.status") {
            return self.audio_mcp_command(method, params);
        }
        if method == "ui.navigate" {
            if params["project_id"].as_str().is_some_and(|id| id != self.p().id) {
                return Err("Open the requested project before navigating its views.".into());
            }
            let concept = params["concept_id"].as_str();
            if let Some(id) = concept {
                if !self.p().nodes.iter().any(|n| n.id == id && n.concept_kind.is_some()) {
                    return Err("Concept not found in active project".into());
                }
            }
            let preview = if params["preview_selected_image"] == true {
                let id = concept.ok_or("Choose a concept to view its selected image.")?;
                let asset = self.p().selected_concept_variant(id, None)?
                    .filter(|asset| std::path::Path::new(&asset.path).is_file())
                    .ok_or("The concept's selected image is unavailable locally.")?;
                Some((asset.id.clone(), asset.path.clone()))
            } else {
                None
            };
            let page = match params["page"].as_str().unwrap_or("storyboard") {
                "storyboard" => {
                    self.ui.storyboard_view = interface::StoryboardView::Board;
                    Page::Storyboard
                }
                "production_canvas" => {
                    self.close_regen();
                    self.ui.story.panel = None;
                    self.ui.storyboard_view = interface::StoryboardView::ProductionCanvas;
                    let project = self.p().id.clone();
                    self.ui.boards.open_episode(&project, params["episode"].as_str());
                    Page::Storyboard
                }
                "canvas" => Page::Canvas,
                "story_canvas" => {
                    self.design.view = design_library::DesignView::Library;
                    self.selected = None;
                    self.selected_edge = None;
                    self.ui.story.graph = true;
                    Page::Canvas
                }
                "sequencer" => Page::Sequencer,
                "settings" => Page::Settings,
                "library" => Page::Library,
                _ => return Err("Unknown Storycraft page".into()),
            };
            self.ui.settings_open = page == Page::Settings;
            if page != Page::Settings {
                self.page = page;
            }
            if params["page"]=="production_canvas" {
                if let Some(id)=params["node_id"].as_str() {
                    self.ui.boards.focus_node=Some(id.into());
                }
            }
            if let Some(concept) = concept {
                self.open_concept_editor(concept);
                self.ui.story.canvas.recenter = true;
            }
            if let Some(shot) = params["shot_id"].as_str() {
                let target = self
                    .p()
                    .shots
                    .iter()
                    .find(|s| s.id == shot)
                    .ok_or("Shot not found in active project")?;
                self.collection = self
                    .p()
                    .scenes
                    .iter()
                    .find(|s| s.id == target.scene)
                    .map(|s| s.collection.clone())
                    .unwrap_or_default();
                self.selected_shot = Some(shot.into());
                self.selected_scene = None;
                if params["page"] == "production_canvas" {
                    self.ui.boards.focus_shot = Some(shot.into());
                }
                if page == Page::Sequencer {
                    self.sequence_select_shot(shot)?;
                }
            }
            let mut result = json!({"project_id":self.p().id,"page":params["page"],"concept_id":concept,"shot_id":self.selected_shot});
            if let Some((asset_id, path)) = preview {
                if !self.open_output(&path) {
                    return Err(self.notice.clone());
                }
                result["preview_asset_id"] = json!(asset_id);
            }
            return Ok(result);
        }
        if method == "shots.capture_boundary" {
            return self.control_capture_boundary(params);
        }
        if method == "shots.boundary_status" {
            return self.control_boundary_status(params);
        }
        if method == "timeline.selection" {
            return self.sequence_selection();
        }
        if method == "timeline.stage_dialogue" {
            return self.sequence_stage_dialogue(&params);
        }
        if matches!(method, "provider.select" | "provider.status") {
            return self.control_mcp(method, params);
        }
        if method.starts_with("generation.")
            || method.starts_with("timeline.")
            || matches!(
                method,
                "concept.render" | "scene.render" | "scene.status" | "scene.resume"
            )
        {
            return self.control_generation(method, params);
        }
        if let Some(result) = query(&self.w, method, &params) {
            return result;
        }
        let root = self.root.clone();
        self.control_apply_mutation(method, &params, |workspace| {
            mutate_document(workspace, method, &params, &root)
        })
    }

    pub(super) fn control_apply_mutation(
        &mut self,
        method: &str,
        params: &Value,
        mutate: impl FnOnce(&mut Workspace) -> Result<Value, String>,
    ) -> Result<Value, String> {
        let active_before = self.w.active;
        let before = self.p().clone();
        let before_id = before.id.clone();
        let old_workspace = serde_json::to_value(&self.w).map_err(|e| e.to_string())?;
        let journal = &mut self
            .controller
            .as_mut()
            .ok_or("Storycraft control socket is unavailable")?
            .journal;
        let store = &self.store;
        let result = journal.execute(&mut self.w, method, params, mutate, |workspace| {
            store.save(workspace).map_err(|e| e.to_string())
        });
        self.last_doc = serde_json::to_string(&self.w).map_err(|e| e.to_string())?;
        if result.is_ok() && self.w.active != active_before {
            self.reset_selection();
        }
        if result.is_ok()
            && !method.starts_with("canvas.batch_")
            && old_workspace != serde_json::to_value(&self.w).map_err(|e| e.to_string())?
            && self.p().id == before.id
            && serde_json::to_value(self.p()).map_err(|e| e.to_string())?
                != serde_json::to_value(&before).map_err(|e| e.to_string())?
        {
            self.undo.push(before);
            if self.undo.len() > 50 {
                self.undo.remove(0);
            }
            self.redo.clear();
        }
        if result.is_ok() && self.p().id != before_id {
            self.reset_selection();
        }
        result
    }
}

fn string(params: &Value, key: &str) -> Result<String, String> {
    let value = params
        .get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| format!("{key} must be a nonempty string"))?;
    if value.len() > 200_000 {
        return Err(format!("{key} is too long"));
    }
    Ok(value.into())
}
pub(super) fn fingerprint(params: &Value) -> Result<String, String> {
    use std::process::{Command, Stdio};
    let bytes = serde_json::to_vec(params).map_err(|e| e.to_string())?;
    let mut child = Command::new("sha256sum")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    child
        .stdin
        .take()
        .ok_or("Cannot open fingerprint input")?
        .write_all(&bytes)
        .map_err(|e| e.to_string())?;
    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    let digest = String::from_utf8(output.stdout)
        .map_err(|e| e.to_string())?
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_string();
    if !output.status.success()
        || digest.len() != 64
        || !digest.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err("Cannot fingerprint control operation".into());
    }
    Ok(digest)
}
fn boolean(params: &Value, key: &str, default: bool) -> Result<bool, String> {
    match params.get(key) {
        None => Ok(default),
        Some(Value::Bool(v)) => Ok(*v),
        _ => Err(format!("{key} must be a boolean")),
    }
}
fn strings(value: &Value) -> Result<Vec<String>, String> {
    value
        .as_array()
        .ok_or("Expected a string array")?
        .iter()
        .map(|v| {
            v.as_str()
                .map(str::to_owned)
                .ok_or_else(|| "Expected a string array".into())
        })
        .collect()
}
fn encode(value: impl serde::Serialize) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|e| e.to_string())
}
fn project<'a>(workspace: &'a Workspace, params: &Value) -> Result<&'a Project, String> {
    let id = string(params, "project_id")?;
    workspace
        .projects
        .iter()
        .find(|p| p.id == id)
        .ok_or_else(|| "Project not found".into())
}
fn project_mut<'a>(
    workspace: &'a mut Workspace,
    params: &Value,
) -> Result<&'a mut Project, String> {
    let id = string(params, "project_id")?;
    workspace
        .projects
        .iter_mut()
        .find(|p| p.id == id)
        .ok_or_else(|| "Project not found".into())
}
fn query(workspace: &Workspace, method: &str, params: &Value) -> Option<Result<Value, String>> {
    Some(match method {
        "ping" => Ok(
            json!({"application":"Storycraft","version":env!("CARGO_PKG_VERSION"),"protocol":1,"document_owner":"live GUI"}),
        ),
        "workspace.get" => encode(json!({"workspace":workspace})),
        "projects.list" => Ok(
            json!({"projects":workspace.projects.iter().map(|p|json!({"project_id":p.id,"name":p.name,"scenes":p.scenes.len(),"shots":p.shots.len(),"concepts":p.nodes.iter().filter(|n|n.concept_kind.is_some()).count(),"assets":p.assets.len(),"jobs":p.jobs.len()})).collect::<Vec<_>>()}),
        ),
        "projects.get" => project(workspace, params).and_then(|p| encode(json!({"project":p}))),
        "canvas.batch_get" => crate::canvas_batch::get(workspace, params),
        "categories.list" => project(workspace, params)
            .and_then(|p| encode(json!({"categories":p.concept_categories()}))),
        "concepts.list" => project(workspace, params).and_then(|p| {
            let search = params["search"].as_str().map(str::to_lowercase);
            let nodes: Vec<_> = p
                .nodes
                .iter()
                .filter(|n| {
                    n.concept_kind.is_some()
                        && params
                            .get("category_id")
                            .and_then(Value::as_str)
                            .is_none_or(|id| p.concept_category_id(n) == id)
                        && search.as_ref().is_none_or(|s| {
                            n.title.to_lowercase().contains(s)
                                || mentions::concept_handle(n).contains(s.trim_start_matches('@'))
                        })
                })
                .collect();
            encode(json!({"concepts":nodes,"categories":p.concept_categories()}))
        }),
        "concepts.graph" => project(workspace, params).and_then(|p| {
            let id = string(params, "concept_id")?;
            let owner = p
                .nodes
                .iter()
                .find(|n| n.id == id && n.concept_kind.is_some())
                .ok_or("Concept not found")?;
            let nodes: Vec<_> = p
                .nodes
                .iter()
                .filter(|n| p.node_in_graph(n, Some(&id)))
                .collect();
            let edges: Vec<_> = p
                .edges
                .iter()
                .filter(|(a, b)| {
                    nodes.iter().any(|n| &n.id == a) && nodes.iter().any(|n| &n.id == b)
                })
                .collect();
            Ok(json!({"concept":owner,"nodes":nodes,"edges":edges}))
        }),
        _ => return None,
    })
}
fn patch_node(project: &mut Project, node_id: &str, params: &Value) -> Result<(), String> {
    let category = if let Some(value) = params.get("category_id") {
        let id = value.as_str().ok_or("category_id must be a string")?;
        Some(
            project
                .concept_categories()
                .into_iter()
                .find(|c| c.id == id)
                .ok_or("Category not found")?,
        )
    } else {
        None
    };
    let node = project
        .nodes
        .iter_mut()
        .find(|n| n.id == node_id)
        .ok_or("Node not found")?;
    if let Some(category) = category {
        if node.concept_kind.is_none() {
            return Err("Only concept outputs have categories".into());
        }
        node.concept_kind = Some(category.kind);
        node.concept_category = category.id;
    }
    for (key, value) in params.as_object().ok_or("Params must be an object")? {
        match key.as_str() {
            "operation_id" | "project_id" | "node_id" | "concept_id" | "category_id" => {}
            "title" | "name" => node.title = value.as_str().ok_or("title must be a string")?.into(),
            "prompt" | "description" => {
                node.prompt = value.as_str().ok_or("prompt must be a string")?.into()
            }
            "reference_name" => {
                node.reference_name = value
                    .as_str()
                    .ok_or("reference_name must be a string")?
                    .into()
            }
            "asset_id" | "selected_variant" => {
                let id = if value.is_null() {
                    None
                } else {
                    Some(
                        value
                            .as_str()
                            .ok_or("Image ID must be a string or null")?
                            .to_string(),
                    )
                };
                if key == "asset_id" {
                    node.asset = id;
                } else {
                    node.selected_variant = id;
                }
            }
            "reference_assets" => node.reference_assets = strings(value)?,
            "generator_task" => {
                if node.design_role != Some(DesignRole::Generator) {
                    return Err("Only generator stages have a generator_task".into());
                }
                node.generator_task =
                    serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
            }
            "character_sheet_options" => {
                if node.design_role != Some(DesignRole::Generator) {
                    return Err("Only generator stages have Character Sheet options".into());
                }
                node.character_sheet_options = if value.is_null() {
                    None
                } else {
                    let mut options: crate::character_sheet::Options =
                        serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
                    options.validate()?;
                    Some(options)
                };
            }
            "asset_ids" => {
                let ids = strings(value)?;
                node.asset = ids.first().cloned();
                node.reference_assets = ids.into_iter().skip(1).collect();
            }
            "source_prompt_ids" => node.source_prompt_ids = strings(value)?,
            "reference_consent" => {
                node.reference_consent = value
                    .as_bool()
                    .ok_or("reference_consent must be a boolean")?
            }
            "x" | "y" => {
                let number = value
                    .as_f64()
                    .filter(|v| v.is_finite() && v.abs() < 1e7)
                    .ok_or("Invalid node position")? as f32;
                if key == "x" {
                    node.x = number;
                } else {
                    node.y = number;
                }
            }
            "graph_position" => {
                node.graph_position =
                    Some(serde_json::from_value(value.clone()).map_err(|e| e.to_string())?)
            }
            _ => return Err(format!("Unsupported node field {key}")),
        }
    }
    if node.concept_kind.is_some() {
        let handle = crate::mentions::concept_handle(node);
        if !crate::mentions::valid_handle(&handle) {
            return Err("Choose a valid lowercase reference handle".into());
        }
        if project
            .nodes
            .iter()
            .filter(|n| n.concept_kind.is_some() && crate::mentions::concept_handle(n) == handle)
            .count()
            > 1
        {
            return Err("Reference handle is already used by another concept".into());
        }
    }
    Ok(())
}
fn mutate_document(
    workspace: &mut Workspace,
    method: &str,
    params: &Value,
    root: &Path,
) -> Result<Value, String> {
    if method == "projects.create" {
        let mut p = Project::new(&string(params, "name")?);
        p.notes = params
            .get("notes")
            .and_then(Value::as_str)
            .unwrap_or("")
            .into();
        let result = json!({"project_id":p.id,"name":p.name});
        workspace.projects.push(p);
        if boolean(params, "activate", false)? {
            workspace.active = workspace.projects.len() - 1;
        }
        return Ok(result);
    }
    if method == "projects.activate" {
        let id = string(params, "project_id")?;
        workspace.active = workspace
            .projects
            .iter()
            .position(|p| p.id == id)
            .ok_or("Project not found")?;
        return Ok(json!({"project_id":id,"active":true}));
    }
    if method == "projects.clone" {
        let mut source = project(workspace, params)?.clone();
        if let Some(collection) = params.get("collection").and_then(Value::as_str) {
            source.scenes.retain(|s| s.collection == collection);
            if source.scenes.is_empty() {
                return Err("No scenes match this collection".into());
            }
            source
                .shots
                .retain(|s| source.scenes.iter().any(|scene| scene.id == s.scene));
            source.edit_audio.retain(|clip| match &clip.scope {
                crate::sequence::AudioScope::Scene(id) => source.scenes.iter().any(|scene| &scene.id == id),
                crate::sequence::AudioScope::Collection(name) => name == collection,
            });
            source.nodes.retain(|n| {
                n.shot_id
                    .as_ref()
                    .is_none_or(|id| source.shots.iter().any(|s| &s.id == id))
            });
            source.edges.retain(|(a, b)| {
                source.nodes.iter().any(|n| &n.id == a) && source.nodes.iter().any(|n| &n.id == b)
            });
        }
        let name = string(params, "name")?;
        let (copy, maps) = clone_project(
            &source,
            &name,
            boolean(params, "preserve_assets", true)?,
            boolean(params, "preserve_reference_images", false)?,
        )?;
        let result = json!({"project_id":copy.id,"name":copy.name,"id_map":maps});
        workspace.projects.push(copy);
        if boolean(params, "activate", false)? {
            workspace.active = workspace.projects.len() - 1;
        }
        return Ok(result);
    }
    if method.starts_with("canvas.batch_") {
        return crate::canvas_batch::mutate(workspace, method, params);
    }
    let p = project_mut(workspace, params)?;
    match method {
        "canvas.record_run" => {
            let canvas = string(params,"canvas_id")?;
            let node = string(params,"node_id")?;
            let run = string(params,"run_id")?;
            let status = string(params,"status")?;
            let outputs = params["outputs"].as_array().ok_or("Expected Studio outputs")?;
            let card=p.board_library.boards.iter_mut().find(|b|b.id==canvas)
                .and_then(|b|b.cards.iter_mut().find(|c|c.id==node)).ok_or("No such canvas node")?;
            if let Some(record)=card.runs.iter_mut().find(|r|r.run_id==run) {
                record.status=status;
                if !outputs.is_empty(){record.outputs.clone_from(outputs);}
            } else {
                card.runs.push(crate::studio_node::NodeRun {operation:string(params,"operation_id")?,run_id:run.clone(),status,outputs:outputs.clone(),..Default::default()});
            }
            Ok(json!({"run_id":run,"node_id":node}))
        }
        "canvas.import_board" => {
            let board: crate::board_library::Board = serde_json::from_value(params["board"].clone())
                .map_err(|e| format!("Invalid canvas: {e}"))?;
            let id = board.id.clone();
            let count = board.cards.len();
            let episode = params.get("episode").map(|v| v.as_str().ok_or("Episode must be a string")).transpose()?;
            if episode.is_some_and(|e| e.trim().is_empty()) {
                return Err("Enter an episode name.".into());
            }
            let concept = boolean(params, "concept", false)?;
            p.board_library.install(board)?;
            if episode.is_some() {p.board_library.select(episode, Some(id.clone()));}
            if concept {p.board_library.select(None, Some(id.clone()));}
            Ok(json!({"canvas_id":id,"cards":count,"episode":episode}))
        }
        "canvas.add_note" => {
            let note: crate::story_canvas::CanvasNote =
                serde_json::from_value(params["note"].clone()).map_err(|e| e.to_string())?;
            let key = note.id.clone();
            p.story_canvas.notes.push(note);
            p.story_canvas.validate(p)?;
            Ok(json!({"note_id":key}))
        }
        "projects.update" => {
            for (key, value) in params.as_object().ok_or("Params must be an object")? {
                match key.as_str() {
                    "operation_id" | "project_id" => {}
                    "name" => p.name = value.as_str().ok_or("name must be a string")?.into(),
                    "notes" => p.notes = value.as_str().ok_or("notes must be a string")?.into(),
                    _ => return Err(format!("Unsupported project field {key}")),
                }
            }
            Ok(json!({"project_id":p.id,"name":p.name,"notes":p.notes}))
        }
        "categories.create" => {
            let kind: ConceptKind =
                serde_json::from_value(params.get("kind").cloned().unwrap_or(json!("Prop")))
                    .map_err(|e| e.to_string())?;
            let category = DesignCategory {
                id: id(),
                name: string(params, "name")?,
                kind,
                workflow: None,
            };
            p.upsert_design_category(category.clone())?;
            Ok(json!({"category_id":category.id,"category":category}))
        }
        "concepts.create" => {
            let category = params
                .get("category_id")
                .and_then(Value::as_str)
                .unwrap_or("characters");
            let key = p.add_concept_in_category(category)?;
            let title = string(params, "title")?;
            let mut patch = json!({"title":title});
            if let Some(value) = params.get("description") {
                patch["description"] = value.clone();
            }
            if let Some(value) = params.get("reference_name") {
                patch["reference_name"] = value.clone();
            }
            patch_node(p, &key, &patch)?;
            let workflow = match params
                .get("workflow")
                .and_then(Value::as_str)
                .unwrap_or("Simple")
            {
                "Blank" => ConceptWorkflow::Blank,
                "Simple" => ConceptWorkflow::Simple,
                "CharacterSheet" => ConceptWorkflow::CharacterSheet,
                "CategoryDefault" => ConceptWorkflow::CategoryDefault,
                _ => return Err("Unknown concept workflow".into()),
            };
            p.create_concept_graph(&key, workflow)?;
            if let Some(prompt) = params.get("generator_prompt") {
                let prompt = prompt.as_str().ok_or("generator_prompt must be a string")?;
                let generator = p
                    .nodes
                    .iter_mut()
                    .find(|n| {
                        n.graph_scope.as_deref() == Some(key.as_str())
                            && n.design_role == Some(DesignRole::Generator)
                    })
                    .ok_or("The chosen workflow has no generator")?;
                generator.prompt = prompt.into();
            }
            Ok(
                json!({"concept_id":key,"concept":p.nodes.iter().find(|n|n.id==key),"generator_ids":p.nodes.iter().filter(|n|n.graph_scope.as_deref()==Some(key.as_str())&&n.design_role==Some(DesignRole::Generator)).map(|n|&n.id).collect::<Vec<_>>()}),
            )
        }
        "concepts.update" | "nodes.update" => {
            let key = string(
                params,
                if method == "concepts.update" {
                    "concept_id"
                } else {
                    "node_id"
                },
            )?;
            if method == "concepts.update"
                && !p
                    .nodes
                    .iter()
                    .any(|n| n.id == key && n.concept_kind.is_some())
            {
                return Err("Concept not found".into());
            }
            patch_node(p, &key, params)?;
            Ok(json!({"node_id":key,"node":p.nodes.iter().find(|n|n.id==key)}))
        }
        "nodes.create" => {
            let owner = params
                .get("concept_id")
                .or_else(|| params.get("graph_scope"))
                .and_then(Value::as_str)
                .ok_or("concept_id or graph_scope is required")?
                .to_string();
            let role: DesignRole = serde_json::from_value(
                params
                    .get("role")
                    .or_else(|| params.get("design_role"))
                    .cloned()
                    .ok_or("role or design_role is required")?,
            )
            .map_err(|e| e.to_string())?;
            let key = p.add_design_node(&owner, role, &string(params, "title")?)?;
            if let Some(prompt) = params.get("prompt") {
                p.nodes.iter_mut().find(|n| n.id == key).unwrap().prompt =
                    prompt.as_str().ok_or("prompt must be a string")?.into();
            }
            let node = p.nodes.iter_mut().find(|n| n.id == key).unwrap();
            if let Some(ids) = params.get("asset_ids") {
                let ids = strings(ids)?;
                node.asset = ids.first().cloned();
                node.reference_assets = ids.into_iter().skip(1).collect();
            }
            node.reference_consent = boolean(params, "reference_consent", false)?;
            if let Some(task) = params.get("generator_task") {
                if role != DesignRole::Generator {
                    return Err("Only generator stages have a generator_task".into());
                }
                node.generator_task =
                    serde_json::from_value(task.clone()).map_err(|e| e.to_string())?;
            }
            if let Some(value) = params.get("character_sheet_options") {
                if role != DesignRole::Generator {
                    return Err("Only generator stages have Character Sheet options".into());
                }
                node.character_sheet_options = if value.is_null() {
                    None
                } else {
                    let mut options: crate::character_sheet::Options =
                        serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
                    options.validate()?;
                    Some(options)
                };
            }
            Ok(json!({"node_id":key,"node":p.nodes.iter().find(|n|n.id==key)}))
        }
        "nodes.connect" => {
            let from = string(params, "from_id")?;
            let to = string(params, "to_id")?;
            let target = p
                .nodes
                .iter()
                .find(|n| n.id == to)
                .ok_or("Target node not found")?;
            let shot = target.shot_id.clone();
            let is_concept = p
                .nodes
                .iter()
                .any(|n| n.id == from && n.concept_kind.is_some());
            if let (true, Some(shot)) = (is_concept, shot) {
                p.bind_concept_variant(&from, &shot, &string(params, "asset_id")?)?;
            } else if !p.edges.iter().any(|e| e == &(from.clone(), to.clone()))
                && !p.connect(&from, &to)
            {
                return Err(
                    "Connection has invalid endpoints, incompatible scopes or a cycle".into(),
                );
            }
            Ok(json!({"from_id":from,"to_id":to,"connected":true}))
        }
        "concepts.bind" => {
            let concept = string(params, "concept_id")?;
            let shot = string(params, "shot_id")?;
            let asset = string(params, "asset_id")?;
            p.bind_concept_variant(&concept, &shot, &asset)?;
            Ok(json!({"concept_id":concept,"shot_id":shot,"asset_id":asset}))
        }
        "nodes.disconnect" => {
            let from = string(params, "from_id")?;
            let to = string(params, "to_id")?;
            if !p.nodes.iter().any(|n| n.id == from) || !p.nodes.iter().any(|n| n.id == to) {
                return Err("Connection endpoint not found".into());
            }
            let removed = p.disconnect(&from, &to);
            Ok(json!({"from_id":from,"to_id":to,"removed":removed}))
        }
        "concepts.unbind" => {
            let concept = string(params, "concept_id")?;
            let shot = string(params, "shot_id")?;
            if !p
                .nodes
                .iter()
                .any(|n| n.id == concept && n.concept_kind.is_some())
                || !p.shots.iter().any(|s| s.id == shot)
            {
                return Err("Concept or shot not found".into());
            }
            let targets: Vec<_> = p
                .nodes
                .iter()
                .filter(|n| n.shot_id.as_deref() == Some(&shot))
                .map(|n| n.id.clone())
                .collect();
            let mut removed = false;
            for target in targets {
                removed |= p.disconnect(&concept, &target);
            }
            Ok(json!({"concept_id":concept,"shot_id":shot,"removed":removed}))
        }
        "variants.select" => {
            let key = params
                .get("node_id")
                .or_else(|| params.get("concept_id"))
                .and_then(Value::as_str)
                .ok_or("node_id or concept_id is required")?
                .to_string();
            let asset = string(params, "asset_id")?;
            if let Some(shot) = params.get("shot_id").and_then(Value::as_str) {
                p.bind_concept_variant(&key, shot, &asset)?;
            } else {
                let node = p
                    .nodes
                    .iter()
                    .find(|n| n.id == key)
                    .ok_or("Node not found")?;
                if !node.reference_asset_ids().contains(&asset.as_str())
                    || !p
                        .assets
                        .iter()
                        .any(|a| a.id == asset && a.kind == Kind::Image)
                {
                    return Err("Choose an existing image variant belonging to this node".into());
                }
                if node.design_role == Some(DesignRole::Generator) {
                    p.register_generator_output(&key, &asset)?;
                } else {
                    p.nodes
                        .iter_mut()
                        .find(|n| n.id == key)
                        .unwrap()
                        .selected_variant = Some(asset.clone());
                }
            }
            Ok(json!({"node_id":key,"selected_asset_id":asset}))
        }
        "scenes.create" => {
            let scene = Scene {
                id: id(),
                title: string(params, "title")?,
                description: params
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .into(),
                collection: params
                    .get("collection")
                    .and_then(Value::as_str)
                    .unwrap_or("Storyboard")
                    .into(),
                location_ids: params
                    .get("location_ids")
                    .map(strings)
                    .transpose()?
                    .unwrap_or_default(),
                locator: None,
                reference_assets: Vec::new(),
            };
            let result = json!({"scene_id":scene.id,"scene":scene});
            p.scenes.push(scene);
            Ok(result)
        }
        "scenes.update" => {
            let key = string(params, "scene_id")?;
            let scene = p
                .scenes
                .iter_mut()
                .find(|s| s.id == key)
                .ok_or("Scene not found")?;
            for (field, value) in params.as_object().ok_or("Params must be an object")? {
                match field.as_str() {
                    "operation_id" | "project_id" | "scene_id" => {}
                    "title" => scene.title = value.as_str().ok_or("title must be a string")?.into(),
                    "description" => {
                        scene.description =
                            value.as_str().ok_or("description must be a string")?.into()
                    }
                    "collection" => {
                        scene.collection =
                            value.as_str().ok_or("collection must be a string")?.into()
                    }
                    "location_ids" => scene.location_ids = strings(value)?,
                    _ => return Err(format!("Unsupported scene field {field}")),
                }
            }
            Ok(json!({"scene_id":key,"scene":scene}))
        }
        "shots.create" => {
            let scene = string(params, "scene_id")?;
            if !p.scenes.iter().any(|s| s.id == scene) {
                return Err("Scene not found".into());
            }
            let key = id();
            let mut shot = Shot {
                id: key.clone(),
                scene,
                title: string(params, "title")?,
                duration: 5.,
                ..Default::default()
            };
            patch_shot(&mut shot, params)?;
            p.shots.push(shot.clone());
            Ok(json!({"shot_id":key,"shot":shot}))
        }
        "shots.update" => {
            let key = string(params, "shot_id")?;
            if ["asset_id", "anchor_asset_id", "video_asset_id"]
                .iter()
                .any(|field| params.get(field).is_some())
            {
                p.remember_shot_outputs(&key);
            }
            let shot = p
                .shots
                .iter_mut()
                .find(|s| s.id == key)
                .ok_or("Shot not found")?;
            patch_shot(shot, params)?;
            Ok(json!({"shot_id":key,"shot":shot}))
        }
        "assets.import" => import_asset(p, params, root),
        _ => Err(format!("Unknown control method {method}")),
    }
}
fn patch_shot(shot: &mut Shot, params: &Value) -> Result<(), String> {
    for (key, value) in params.as_object().ok_or("Params must be an object")? {
        match key.as_str() {
            "operation_id" | "project_id" | "shot_id" => {}
            "title" => shot.title = value.as_str().ok_or("title must be a string")?.into(),
            "scene_id" => shot.scene = value.as_str().ok_or("scene_id must be a string")?.into(),
            "description" | "prompt" => {
                shot.description = value.as_str().ok_or("description must be a string")?.into()
            }
            "anchor_prompt" => {
                shot.anchor_prompt = value
                    .as_str()
                    .ok_or("anchor_prompt must be a string")?
                    .into()
            }
            "camera" => {
                let camera = value.as_str().ok_or("camera must be a string")?;
                if camera.chars().count() > 500 {
                    return Err("Camera direction exceeds 500 characters".into());
                }
                shot.camera = camera.into();
            }
            "duration" => {
                shot.duration = value
                    .as_f64()
                    .filter(|n| n.is_finite() && *n > 0. && *n <= 3600.)
                    .ok_or("duration must be positive and at most3600 seconds")?
                    as f32
            }
            "generation" => {
                shot.generation =
                    serde_json::from_value(value.clone()).map_err(|e| e.to_string())?
            }
            "edit" => {
                shot.edit = if value.is_null() {
                    None
                } else {
                    Some(serde_json::from_value(value.clone()).map_err(|e| e.to_string())?)
                }
            }
            "use_anchor" => {
                shot.use_anchor = value.as_bool().ok_or("use_anchor must be a boolean")?
            }
            "prompt_ids" => shot.prompt_ids = strings(value)?,
            "asset_id" | "anchor_asset_id" | "video_asset_id" => {
                let asset = if value.is_null() {
                    None
                } else {
                    Some(
                        value
                            .as_str()
                            .ok_or("Asset ID must be a string or null")?
                            .to_string(),
                    )
                };
                match key.as_str() {
                    "asset_id" => shot.asset = asset,
                    "anchor_asset_id" => shot.anchor_asset = asset,
                    _ => shot.video_asset = asset,
                }
            }
            _ => return Err(format!("Unsupported shot field {key}")),
        }
    }
    Ok(())
}
fn import_asset(project: &mut Project, params: &Value, root: &Path) -> Result<Value, String> {
    let source = PathBuf::from(string(params, "path")?)
        .canonicalize()
        .map_err(|e| e.to_string())?;
    let assets = root.join("assets");
    fs::create_dir_all(&assets).map_err(|e| e.to_string())?;
    let assets = assets.canonicalize().map_err(|e| e.to_string())?;
    let media = std::env::var_os("STORYCRAFT_PROJECT_MEDIA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.to_path_buf())
        .canonicalize()
        .ok();
    if !source.starts_with(&assets)
        && !media
            .as_ref()
            .is_some_and(|media| source.starts_with(media))
    {
        return Err("Only canonical project media files can be imported".into());
    }
    let metadata = fs::metadata(&source).map_err(|e| e.to_string())?;
    if !metadata.is_file() || metadata.len() > 32 * 1024 * 1024 {
        return Err("Asset must be a regular file at most32MiB".into());
    }
    let extension = source
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let kind = match extension.as_str() {
        "png" | "jpg" | "jpeg" | "webp" => Kind::Image,
        "mp4" | "mov" => Kind::Video,
        "wav" | "mp3" | "flac" => Kind::Audio,
        _ => return Err("Unsupported media extension".into()),
    };
    let key = id();
    let destination = assets.join(format!("{key}.{extension}"));
    let temp = destination.with_extension("part");
    let result = (|| {
        let mut from = File::open(&source)
            .map_err(|e| e.to_string())?
            .take(32 * 1024 * 1024 + 1);
        let mut to = OpenOptions::new()
            .write(true)
            .create_new(true)
            .private_file()
            .open(&temp)
            .map_err(|e| e.to_string())?;
        let copied = std::io::copy(&mut from, &mut to).map_err(|e| e.to_string())?;
        if copied > 32 * 1024 * 1024 {
            return Err("Asset grew beyond32MiB while importing".into());
        }
        to.sync_all().map_err(|e| e.to_string())?;
        fs::rename(&temp, &destination).map_err(|e| e.to_string())?;
        File::open(&assets)
            .and_then(|directory| directory.sync_all())
            .map_err(|e| e.to_string())?;
        Ok(())
    })();
    if let Err(error) = result {
        let _ = fs::remove_file(&temp);
        return Err(error);
    }
    let asset = Asset {
        id: key.clone(),
        name: params
            .get("name")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .unwrap_or_else(|| {
                source
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into()
            }),
        path: destination.to_string_lossy().into(),
        kind,
        session: params
            .get("session")
            .and_then(Value::as_str)
            .unwrap_or("MCP imports")
            .into(),
        ..Default::default()
    };
    let result = json!({"asset_id":key,"asset":asset});
    project.assets.push(asset);
    Ok(result)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn navigate_focuses_the_exact_concept_without_editing_the_project() {
        let dir = tempfile::tempdir().unwrap();
        let store = store::Store::open(&dir.path().join("workspace.sqlite")).unwrap();
        let mut workspace = Workspace::default();
        let project = &mut workspace.projects[0];
        let project_id = project.id.clone();
        let concept = project.add_concept(ConceptKind::Prop);
        let node = project.nodes.iter_mut().find(|n| n.id == concept).unwrap();
        node.title = "Merchant cog with full crew".into();
        node.reference_name = "cog_full_crew".into();
        let mut app = App::with_context(&egui::Context::default(), dir.path().into(), store, workspace);
        let original = json!(app.p());
        let lookup = app.control_command("concepts.list", json!({"project_id":project_id,"search":"@cog_full_crew"})).unwrap();
        assert_eq!(lookup["concepts"].as_array().unwrap().len(), 1);
        assert_eq!(lookup["concepts"][0]["id"], concept);
        assert!(app.control_command("ui.navigate", json!({"project_id":"other-project","page":"story_canvas","concept_id":concept})).is_err());
        assert!(app.control_command("ui.navigate", json!({"project_id":project_id,"page":"story_canvas","concept_id":concept,"preview_selected_image":true})).is_err());
        assert!(app.selected.is_none());
        let result = app.control_command("ui.navigate", json!({"project_id":project_id,"page":"story_canvas","concept_id":concept})).unwrap();
        assert_eq!(result["concept_id"], concept);
        assert_eq!(app.selected.as_deref(), Some(concept.as_str()));
        assert!(app.page == Page::Canvas && app.ui.story.graph && app.show_inspector == Some(true));
        assert_eq!(json!(app.p()), original);
    }

    #[test]
    fn camera_patch_preserves_shot_media_and_rejects_invalid_values() {
        let mut shot = Shot {
            camera: "Wide.".into(),
            video_asset: Some("take".into()),
            use_anchor: true,
            ..Default::default()
        };
        patch_shot(&mut shot, &json!({"camera":"Push in."})).unwrap();
        assert_eq!(shot.camera, "Push in.");
        assert_eq!(shot.video_asset.as_deref(), Some("take"));
        assert!(shot.use_anchor);
        for camera in [json!(null), json!(5), json!("x".repeat(501))] {
            assert!(patch_shot(&mut shot, &json!({"camera":camera})).is_err());
            assert_eq!(shot.camera, "Push in.");
        }
        patch_shot(&mut shot, &json!({"camera":""})).unwrap();
        assert!(shot.camera.is_empty());
    }

    #[test]
    fn mcp_slot_changes_retain_imported_outputs_and_template_clones_clear_them() {
        let dir = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::default();
        let project = &mut workspace.projects[0];
        project.scenes.push(Scene {
            id: "scene".into(),
            ..Default::default()
        });
        for id in ["old", "new"] {
            project.assets.push(Asset {
                id: id.into(),
                kind: Kind::Image,
                ..Default::default()
            });
        }
        project.shots.push(Shot {
            id: "shot".into(),
            scene: "scene".into(),
            duration: 5.,
            asset: Some("old".into()),
            anchor_asset: Some("old".into()),
            ..Default::default()
        });
        let project_id = project.id.clone();
        mutate_document(
            &mut workspace,
            "shots.update",
            &json!({
                "project_id":project_id, "shot_id":"shot", "anchor_asset_id":"new", "asset_id":"new"
            }),
            dir.path(),
        )
        .unwrap();
        let project = &workspace.projects[0];
        assert!(project.shots[0].output_assets.contains(&"old".to_owned()));
        assert_eq!(project.shots[0].anchor_asset.as_deref(), Some("new"));
        assert!(project
            .shot_outputs("shot")
            .iter()
            .any(|asset| asset.id == "old"));
        let (clone, _) = clone_project(project, "Prompt template", false, false).unwrap();
        assert!(clone.assets.is_empty());
        assert!(clone.shots[0].output_assets.is_empty());
        assert!(clone.validate().is_ok());
    }

    #[test]
    fn portable_import_accepts_workspace_sources_and_refuses_outside_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("workspace");
        fs::create_dir_all(root.join("assets")).unwrap();
        fs::create_dir_all(root.join("incoming")).unwrap();
        let source = root.join("incoming/source.png");
        fs::write(&source, b"synthetic import fixture").unwrap();
        let outside = dir.path().join("outside.png");
        fs::write(&outside, b"synthetic outside fixture").unwrap();
        let mut project = Project::new("Portable imports");
        let result = import_asset(&mut project, &json!({"path":source}), &root).unwrap();
        assert!(result["asset_id"].is_string());
        assert_eq!(project.assets.len(), 1);
        assert!(import_asset(&mut project, &json!({"path":outside}), &root).is_err());
        assert_eq!(project.assets.len(), 1);
    }

    #[test]
    fn unbinding_one_shot_preserves_the_concept_other_bindings_and_assets() {
        let dir = tempfile::tempdir().unwrap();
        let mut w = Workspace::default();
        let p = &mut w.projects[0];
        p.assets.push(Asset {
            id: "image".into(),
            kind: Kind::Image,
            path: dir.path().join("image.png").to_string_lossy().into(),
            ..Default::default()
        });
        for key in ["first", "second"] {
            p.shots.push(Shot {
                id: key.into(),
                ..Default::default()
            });
        }
        let concept = p.add_concept(ConceptKind::Prop);
        p.nodes.iter_mut().find(|n| n.id == concept).unwrap().asset = Some("image".into());
        p.bind_concept_variant(&concept, "first", "image").unwrap();
        p.bind_concept_variant(&concept, "second", "image").unwrap();
        let params = json!({"project_id":p.id,"operation_id":"unbind","concept_id":concept,"shot_id":"first"});
        mutate_document(&mut w, "concepts.unbind", &params, dir.path()).unwrap();
        let p = &w.projects[0];
        assert!(p.concepts_for_shot("first").is_empty());
        assert_eq!(p.concepts_for_shot("second").len(), 1);
        assert!(!p
            .shots
            .iter()
            .find(|s| s.id == "first")
            .unwrap()
            .concept_variants
            .contains_key(&concept));
        assert!(p.nodes.iter().any(|n| n.id == concept));
        assert_eq!(p.assets.len(), 1);
    }
    fn socket_call(path: &Path, bytes: &[u8]) -> Value {
        let mut stream = UnixStream::connect(path).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let _ = stream.write_all(bytes);
        let mut text = String::new();
        stream.read_to_string(&mut text).unwrap();
        serde_json::from_str(&text).unwrap()
    }
    #[test]
    fn socket_rejects_bad_and_oversized_frames_without_queuing_document_work() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, rx) = ui_channel::channel(&egui::Context::default());
        let controller = Controller::start(dir.path(), tx).unwrap();
        assert!(socket_call(&controller.path, b"{broken\n")["error"].is_object());
        let mut oversized = vec![b'x'; MAX_REQUEST + 1];
        oversized.push(b'\n');
        assert!(
            socket_call(&controller.path, &oversized)["error"]["message"]
                .as_str()
                .unwrap()
                .contains("256KiB")
        );
        assert!(rx.try_recv().is_err());
        assert_eq!(
            fs::metadata(&controller.path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    #[test]
    fn socket_dispatches_only_through_gui_channel_and_refuses_another_owner() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let (tx, rx) = ui_channel::channel(&ctx);
        let controller = Controller::start(dir.path(), tx.clone()).unwrap();
        assert!(Controller::start(dir.path(), tx).is_err());
        let path = controller.path.clone();
        let client = thread::spawn(move || {
            socket_call(&path, b"{\"id\":7,\"method\":\"ping\",\"params\":{}}\n")
        });
        let Event::Control(call) = rx.recv_timeout(Duration::from_secs(2)).unwrap() else {
            panic!("wrong event")
        };
        assert_eq!(call.method, "ping");
        call.reply
            .send(json!({"id":call.id,"result":{"gui":true}}))
            .unwrap();
        assert_eq!(client.join().unwrap()["result"]["gui"], true);
    }
    #[test]
    fn stale_socket_waits_for_a_child_to_exec_and_close_its_inherited_listener() {
        use std::os::unix::process::CommandExt;
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("storycraft.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let (mut parent, mut child) = UnixStream::pair().unwrap();
        let process = thread::spawn(move || {
            let mut command = std::process::Command::new("/usr/bin/true");
            // Only socket read/write run after fork; exec then closes the inherited listener.
            unsafe {
                command.pre_exec(move || {
                    child.write_all(b"r")?;
                    let mut release = [0];
                    child.read_exact(&mut release)?;
                    Ok(())
                });
            }
            command.spawn().unwrap().wait().unwrap()
        });
        let mut ready = [0];
        parent.read_exact(&mut ready).unwrap();
        drop(listener);
        assert!(
            UnixStream::connect(&path).is_ok(),
            "The forked child still holds the otherwise stale listener"
        );
        let release = thread::spawn(move || {
            thread::sleep(Duration::from_millis(30));
            parent.write_all(b"x").unwrap();
        });
        let (tx, _) = ui_channel::channel(&egui::Context::default());
        let started = Controller::start(directory.path(), tx);
        release.join().unwrap();
        assert!(process.join().unwrap().success());
        assert!(started.is_ok(),"A child exec closes CLOEXEC listeners; this must not be mistaken for a live owner: {:?}",started.err());
    }
    #[test]
    fn stale_socket_is_recovered_but_drop_never_unlinks_a_replacement() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("storycraft.sock");
        drop(UnixListener::bind(&path).unwrap());
        let (tx, _) = ui_channel::channel(&egui::Context::default());
        let controller = Controller::start(dir.path(), tx).unwrap();
        fs::remove_file(&path).unwrap();
        let replacement = UnixListener::bind(&path).unwrap();
        drop(controller);
        assert!(path.exists());
        drop(replacement);
    }
    #[test]
    fn a_live_unmanaged_socket_is_not_removed_after_bounded_rechecks() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("storycraft.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let identity = socket_identity(&path);
        let (tx, _) = ui_channel::channel(&egui::Context::default());
        assert!(Controller::start(directory.path(), tx).is_err());
        assert_eq!(socket_identity(&path), identity);
        assert!(UnixStream::connect(&path).is_ok());
        drop(listener);
    }
    #[test]
    fn a_full_small_backlog_cannot_block_control_socket_startup() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("storycraft.sock");
        let socket =
            socket2::Socket::new(socket2::Domain::UNIX, socket2::Type::STREAM, None).unwrap();
        socket
            .bind(&socket2::SockAddr::unix(&path).unwrap())
            .unwrap();
        socket.listen(0).unwrap();
        let listener: UnixListener = socket.into();
        listener.set_nonblocking(true).unwrap();
        let identity = socket_identity(&path);
        let done = Arc::new(AtomicBool::new(false));
        let complete = done.clone();
        // Release an old blocking implementation after the deadline so the regression cannot hang.
        let watchdog = thread::spawn(move || {
            thread::sleep(Duration::from_millis(800));
            while !complete.load(Ordering::Acquire) {
                if let Ok((stream, _)) = listener.accept() {
                    drop(stream);
                }
                thread::sleep(Duration::from_millis(1));
            }
        });
        let (tx, _) = ui_channel::channel(&egui::Context::default());
        let started = Instant::now();
        let result = Controller::start(directory.path(), tx);
        let elapsed = started.elapsed();
        done.store(true, Ordering::Release);
        watchdog.join().unwrap();
        assert!(result.is_err());
        assert_eq!(socket_identity(&path), identity);
        assert!(
            elapsed < Duration::from_millis(600),
            "A full listen backlog blocked for {elapsed:?}"
        );
    }
    #[test]
    fn journal_survives_reload_and_completed_records_do_not_retain_workspace_snapshots() {
        let dir = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::default();
        workspace.projects[0].notes = "x".repeat(1024 * 1024);
        let params = json!({"operation_id":"durable"});
        let mut journal = Journal::open(dir.path()).unwrap();
        let result = journal
            .execute(
                &mut workspace,
                "projects.create",
                &params,
                |w| {
                    w.projects.push(Project::new("Fresh"));
                    Ok(json!({"project_id":w.projects[1].id}))
                },
                |_| Ok(()),
            )
            .unwrap();
        drop(journal);
        assert!(
            fs::metadata(dir.path().join("control-operations.json"))
                .unwrap()
                .len()
                < 4096
        );
        let mut loaded = Journal::open(dir.path()).unwrap();
        assert_eq!(
            loaded
                .execute(
                    &mut workspace,
                    "projects.create",
                    &params,
                    |_| panic!("must not replay mutation"),
                    |_| panic!("must not save again")
                )
                .unwrap(),
            result
        );
    }
    #[test]
    fn failed_save_keeps_document_unchanged_and_recovery_reuses_prepared_ids() {
        let dir = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::default();
        let before = serde_json::to_string(&workspace).unwrap();
        let params = json!({"operation_id":"retry"});
        let mut journal = Journal::open(dir.path()).unwrap();
        assert!(journal
            .execute(
                &mut workspace,
                "projects.create",
                &params,
                |w| {
                    let p = Project::new("Fresh");
                    let result = json!({"project_id":p.id});
                    w.projects.push(p);
                    Ok(result)
                },
                |_| Err("test disk failure".into())
            )
            .is_err());
        assert_eq!(serde_json::to_string(&workspace).unwrap(), before);
        let prepared = journal.records["retry"].result.clone();
        drop(journal);
        let mut loaded = Journal::open(dir.path()).unwrap();
        let recovered = loaded
            .execute(
                &mut workspace,
                "projects.create",
                &params,
                |_| panic!("must reuse prepared document"),
                |_| Ok(()),
            )
            .unwrap();
        assert_eq!(recovered, prepared);
        assert_eq!(workspace.projects.len(), 2);
    }
    #[test]
    fn command_validation_rolls_back_invalid_image_references() {
        let dir = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::default();
        let project = workspace.projects[0].id.clone();
        let concept = workspace.projects[0].add_concept(ConceptKind::Character);
        let before = serde_json::to_string(&workspace).unwrap();
        let params = json!({"operation_id":"invalid-image","project_id":project,"concept_id":concept,"asset_id":"missing"});
        let mut journal = Journal::open(dir.path()).unwrap();
        assert!(journal
            .execute(
                &mut workspace,
                "concepts.update",
                &params,
                |w| mutate_document(w, "concepts.update", &params, dir.path()),
                |_| panic!("invalid document must not save")
            )
            .is_err());
        assert_eq!(serde_json::to_string(&workspace).unwrap(), before);
    }
    #[test]
    fn legacy_journal_requests_migrate_to_private_fingerprints_and_replay_without_writes() {
        let dir = tempfile::tempdir().unwrap();
        let params = json!({"operation_id":"legacy"});
        fs::write(dir.path().join("control-operations.json"),serde_json::to_vec(&json!({"legacy":{"method":"projects.create","params":params,"result":{"project_id":"original"}}})).unwrap()).unwrap();
        let mut journal = Journal::open(dir.path()).unwrap();
        let mut workspace = Workspace::default();
        assert_eq!(
            journal
                .execute(
                    &mut workspace,
                    "projects.create",
                    &params,
                    |_| panic!("must not create again"),
                    |_| panic!("must not save again")
                )
                .unwrap()["project_id"],
            "original"
        );
        let stored: Value =
            serde_json::from_slice(&fs::read(dir.path().join("control-operations.json")).unwrap())
                .unwrap();
        assert!(stored["legacy"].get("params").is_none());
        assert_eq!(stored["legacy"]["fingerprint"].as_str().unwrap().len(), 64);
        assert_eq!(
            fs::metadata(dir.path().join("control-operations.json"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
    }
    #[test]
    fn shot_edit_requires_its_selected_video_and_a_valid_retained_range() {
        let dir = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::default();
        let p = &mut workspace.projects[0];
        p.scenes.push(Scene {
            id: "scene".into(),
            ..Default::default()
        });
        p.assets.push(Asset {
            id: "video".into(),
            kind: Kind::Video,
            ..Default::default()
        });
        p.assets.push(Asset {
            id: "other".into(),
            kind: Kind::Video,
            ..Default::default()
        });
        p.shots.push(Shot {
            id: "shot".into(),
            scene: "scene".into(),
            duration: 5.,
            video_asset: Some("video".into()),
            ..Default::default()
        });
        let project = p.id.clone();
        let mut journal = Journal::open(dir.path()).unwrap();
        for (operation, asset, start, end, valid) in [
            ("trim", "video", 24, 120, true),
            ("wrong-video", "other", 24, 120, false),
            ("backwards", "video", 120, 24, false),
        ] {
            let params = json!({"operation_id":operation,"project_id":project,"shot_id":"shot","edit":{"asset_id":asset,"in_frame":start,"out_frame":end,"fps_num":24,"fps_den":1}});
            let before = serde_json::to_string(&workspace).unwrap();
            let result = journal.execute(
                &mut workspace,
                "shots.update",
                &params,
                |w| mutate_document(w, "shots.update", &params, dir.path()),
                |_| Ok(()),
            );
            assert_eq!(result.is_ok(), valid);
            if !valid {
                assert_eq!(serde_json::to_string(&workspace).unwrap(), before);
            }
        }
    }
    #[test]
    fn operation_replay_does_not_duplicate_creation_and_rejects_changed_payload() {
        let dir = tempfile::tempdir().unwrap();
        let mut journal = Journal::open(dir.path()).unwrap();
        let mut workspace = Workspace::default();
        let params = json!({"operation_id":"create-one","title":"One"});
        let mut saves = 0;
        let result = journal
            .execute(
                &mut workspace,
                "projects.clone",
                &params,
                |w| {
                    let p = Project::new("One");
                    let result = json!({"project_id":p.id});
                    w.projects.push(p);
                    Ok(result)
                },
                |_| {
                    saves += 1;
                    Ok(())
                },
            )
            .unwrap();
        let replay = journal
            .execute(
                &mut workspace,
                "projects.clone",
                &params,
                |_| panic!("replay must not run mutation"),
                |_| panic!("replay must not save"),
            )
            .unwrap();
        assert_eq!(result, replay);
        assert_eq!(workspace.projects.len(), 2);
        assert_eq!(saves, 1);
        let changed = json!({"operation_id":"create-one","title":"Other"});
        assert!(journal
            .execute(
                &mut workspace,
                "projects.clone",
                &changed,
                |_| panic!(),
                |_| Ok(())
            )
            .is_err());
    }
    #[test]
    fn clone_remaps_graph_and_scene_ids_without_touching_source_or_prompt_history() {
        let mut source = Project::new("Original");
        source.scenes.push(Scene {
            id: "scene".into(),
            title: "Scene".into(),
            ..Default::default()
        });
        source.shots.push(Shot {
            id: "shot".into(),
            scene: "scene".into(),
            title: "Opening".into(),
            duration: 5.,
            ..Default::default()
        });
        source.assets.push(Asset {
            id: "image".into(),
            path: "/project/media/image.png".into(),
            ..Default::default()
        });
        let concept = source.add_concept(ConceptKind::Character);
        source.ensure_concept_graph(&concept).unwrap();
        source
            .nodes
            .iter_mut()
            .find(|n| n.id == concept)
            .unwrap()
            .asset = Some("image".into());
        source
            .bind_concept_variant(&concept, "shot", "image")
            .unwrap();
        source.jobs.push(Job {
            id: "job".into(),
            ..Default::default()
        });
        source.board_library.install(serde_json::from_value(json!({
            "id":"f6d092a5-dc05-48fb-997d-7ee48852f342","title":"Opening","groups":[],
            "cards":[{"id":"remote-card","name":"Opening","kind":"image","xy":[12,55],
                "local_asset":"image","local_shot":"shot","local_concept":concept}]
        })).unwrap()).unwrap();
        let original = serde_json::to_string(&source).unwrap();
        let (copy, maps) = clone_project(&source, "Trailer", true, false).unwrap();
        assert_ne!(source.id, copy.id);
        assert_eq!(copy.name, "Trailer");
        assert!(copy.jobs.is_empty());
        assert_eq!(copy.scenes[0].id, maps["scenes"]["scene"]);
        assert_eq!(copy.shots[0].scene, copy.scenes[0].id);
        let card = &copy.board_library.boards[0].cards[0];
        assert_eq!(card.id, "remote-card");
        assert_eq!(card.local_asset.as_ref(), Some(&copy.assets[0].id));
        assert_eq!(card.local_shot.as_ref(), Some(&copy.shots[0].id));
        assert_eq!(card.local_concept.as_deref(), maps["nodes"][&concept].as_str());
        assert!(copy
            .nodes
            .iter()
            .all(|n| source.nodes.iter().all(|old| old.id != n.id)));
        assert!(copy
            .nodes
            .iter()
            .all(|n| n.asset.is_none() && n.reference_assets.is_empty()));
        assert!(copy.shots[0].concept_variants.is_empty());
        assert_eq!(serde_json::to_string(&source).unwrap(), original);
        copy.validate().unwrap();
    }
}
