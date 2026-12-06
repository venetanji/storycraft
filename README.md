# Storycraft

Native Linux workspace for concept production, scenes/shots, explicit image references,
video generation and in-app preview. Release candidate `0.0.1-rc1` includes the Production
workspace, timeline sequencer, Character Sheet/MCP integration and persistent Studio
authentication recovery. See the [RC1 review guide](docs/RC1-REVIEW.md) for checks and limits.

## Install and start

Requirements: Rust with Cargo, Node >=22.13, Python >=3.11, FFmpeg/ffprobe with libx264,
`libmpv.so.2` plus its development linker/pkg-config metadata, and a working X11 or
Wayland desktop. Browser cookie import on Linux may additionally need `secret-tool`
and the existing user's keyring. No models, browser, media or credentials are bundled.

```sh
git clone https://github.com/venetanji/storycraft.git
cd storycraft
npm ci --ignore-scripts
cargo build --locked
export PATH="$PWD/target/debug:$PATH"
npm run studio:catalog
export STORYCRAFT_DATA_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/storycraft"
export STORYCRAFT_PROJECT_MEDIA_DIR="/absolute/path/to/klaus-storycraft/media"
mkdir -p "$STORYCRAFT_PROJECT_MEDIA_DIR"
cargo run --locked
```

The catalog installer adds four credential-free request templates; it does not log in,
call a provider or overwrite existing operations. Existing definitions still need local
qualification against the adapter's strict envelope checks. Runtime package discovery
uses the locked local npm dependencies first and retains explicit environment overrides.

Import the prompt-only Klaus project using Settings > Import project JSON, or with the
app closed:

```sh
cargo run --locked -- --check-project /path/to/klaus-storycraft/Klaus-Trailer-v2-prompts.storycraft.json
cargo run --locked -- --import-project /path/to/klaus-storycraft/Klaus-Trailer-v2-prompts.storycraft.json
```

The PATH entry exposes the built native `storycraft` binary for the project repo's
commands. Rebuild after source updates. Keep Unix socket paths short (Linux permits
about 107 bytes including the filename); the default XDG data directory avoids deep
checkout-path failures. Import preserves
existing projects and refuses duplicate IDs. Start the app after a CLI import. Keep one
native owner per workspace. A default fresh workspace is local to the current host;
no Prometheus SQLite file is required or copied.

On Omarchy, opening the installed desktop launcher again focuses the existing
Storycraft window, including its workspace, without starting another owner or
showing an already-running alert. A fresh launch builds the latest local source.
If you pass document-command arguments while an owner is running, the launcher
returns an error directing you to MCP instead of pretending the command ran.

## Provider and login

Settings selects BFL Studio or Easel. Current replication uses **BFL Studio** with the
existing API Anything method. Official BFL is the intended future adapter and is not
implemented in this snapshot. Easel's qualified contracts differ and are not an
interchangeable multi-reference FLUX video provider.

Thor owns its dedicated VNC Chrome session and profile. Gio completes Discord login
there before any replica generation. Keep that profile and its sealed API Anything
session local to Thor. Do not copy Prometheus cookies, profiles, private session files,
account bindings or workspaces. Do not reconnect everyday Chrome.

The current auth helper's approved-profile contract is explicit: private record
`~/.local/state/storycraft/bfl-browser.json`, `profile_root` equal to
`$HOME/.api-anything/profile`, profile `Default`, `authorized_site` equal to
`bfl-studio.preview.bfl.ai`. Its sealed session approval uses source
`storycraft:dedicated-chrome` for that host. Thor must qualify its existing VNC profile
and local cookie/session import against this contract; a different existing profile
needs an explicit scoped adaptation on Thor's branch, rather than silently changing
or recreating the browser. Browser import alone must not be treated as admitted access:
verify Studio's account identity, role/mode and model configuration after login.
The installable [dedicated login bootstrap](docs/STUDIO-BOOTSTRAP.md) reuses that
record and requires encrypted API Anything storage. It checks the dedicated
browser's process, profile and loopback socket ownership before reading Studio
auth cookies; it does not require connecting everyday Chrome.

After that local authentication qualification, `cargo run --locked -- --check-bfl`
performs read-only model discovery. It may refresh the existing authenticated session;
it does not submit a generation. Read the project repository's reference dependencies
before generating. A textual @handle is not an attached image. Missing references must
be regenerated or selectively obtained, hashed, imported and explicitly bound first.

The current compiler preserves direct concept/graph image inputs in FLUX 3.1 Omni and
blocks Full/Max requests that would silently omit them. Eight appearance references
include an optional shot anchor. Appearance conditioning does not pin a first frame;
Studio's current start-frame workflow excludes other appearance references.

## Shot workspace

Generations lists the shot's images and video takes, including previous downloaded
outputs. Click a thumbnail to preview it without changing the selected anchor, video
or source trim. **Use as anchor** or **Use as shot video** explicitly selects that take;
choosing a different video clears the old take's trim. Imported and retimed takes
remain associated with their shot across saving and JSON export through the optional
`output_assets` ID list. Older project files need no migration.

Project settings opens a right drawer over the current workspace. Close it with its
close button, Escape or the backdrop. The drawer blocks background editing and leaves
the current shot in place. Ctrl+I toggles the inspector. Long generation validation
messages open under **Review required inputs**, keeping Generate visible on short
screens. Image and Video tabs retain their separate prompts.

Native file pickers and import/export I/O run in background tasks, so the workspace
and MCP owner keep responding while a picker is open. Media and script imports retain
their original project, scene and session even if you navigate elsewhere. Exports use
the snapshot captured when you start the action. Cancel leaves the document unchanged;
the status bar reports completion or failure and prevents overlapping file actions.
Project JSON imports accept up to 16 MiB; script imports accept up to 4 MiB and 1,000
paragraphs per action. Media imports retain full video files without the MCP control
API's separate 32 MiB limit.

## Sequencer

Edit the picture cut, review imported dialogue alternatives, and export and play MP4s locally. See the [Sequencer guide](docs/SEQUENCER.md) for native controls and the agent placement contract.

## MCP and automation

The app owns `$STORYCRAFT_DATA_DIR/storycraft.sock`. The MCP adapter uses the same
workspace selection as the launcher. An explicit socket always wins:

```sh
node scripts/storycraft-mcp.mjs --socket "$STORYCRAFT_DATA_DIR/storycraft.sock"
node scripts/storycraft-mcp.mjs --socket "$STORYCRAFT_DATA_DIR/storycraft.sock" --call projects.list '{}'
```

The first command serves MCP on stdio. For a persistent initialized local client:

```sh
node scripts/storycraft-agent-service.mjs --root "$STORYCRAFT_DATA_DIR"
node scripts/storycraft-agent-service.mjs --root "$STORYCRAFT_DATA_DIR" --call storycraft_command --args '{"method":"projects.list","params":{}}'
```

Run the service under Thor's existing supervisor if persistence is needed; this repo
installs or changes no systemd service. The relay is `agent-mcp.sock` under that root.
SDK pin: `@modelcontextprotocol/sdk` 1.32.2. API Anything pin: 0.6.1.

Typed MCP names replace method dots with underscores. `storycraft_command` accepts
`{method,params}`. The current complete schemas are exported by
`scripts/storycraft-mcp.mjs` and MCP tools/list. Main methods:

- `projects.list/get/create/clone/activate`; scenes and shots `create/update`.
- `concepts.create/graph/update/bind`; `nodes.create/update/connect`; custom categories.
- `assets.import`: canonical local media under workspace assets or
  `STORYCRAFT_PROJECT_MEDIA_DIR`, at most 32 MiB per file.
- `generation.prepare`, `generation.status`, `generation.submit`, `generation.recover`.
- `scene.render/status/resume`; `timeline.export/status`; `ui.navigate`.

Document mutations require a stable `operation_id`. Preparation freezes actual local
bytes, hashes, selected variants and verified provider bindings; it can synchronize
images. Inspect its frozen review before paid submission. Submission requires
`confirm:true`, sends one POST, and persists its ID/attempt before sending. Reuse the
same IDs after an ambiguous response; recover by GET, never repeat a POST blindly.
A prepared Character Sheet similarly freezes exactly one composed source, current
account, pricing revision and tool envelope. Its actual paid provider acceptance was
not tested in the source snapshot.

Suno is the audio default, but its real generation lifecycle is not integrated. FLUX
native audio remains attached to video. FilmCraft delivery currently uses a separately
qualified project-specific handoff; the app does not implement a general round trip.

## Validation and reuse

```sh
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
cargo fmt --check
npm test
```

Use `STORYCRAFT_OFFLINE_QA=1` with a separate workspace for native QA; remote sync and
submission are refused. It is not a provider simulator or proof of rendered quality.
The retained shared assembly helper is vendored unmodified from creative-skills at
`df60d48892dff22e98efb8ab6d757cb5c1515d57`, with MIT license and file hash in its PIN.
No media fixtures or production assets are tracked. Tests create tiny synthetic data
only at runtime.

See `docs/PORTABILITY.md`, `docs/FUNCTIONALITY.md`, `docs/THIRD_PARTY_NOTICES.md` and
`LICENSE.md`. This private snapshot grants no new license for application code and
preserves the existing dependency notices.
