# Storycraft

Native Linux workspace for concept production, scenes/shots, explicit image references,
video generation and in-app preview. Release candidate `0.0.1-rc1` includes the Production
workspace, timeline sequencer and concept graph authoring. Studio generation uses
an external agent's authenticated MCP connection; the native app queues and imports
work. See [Studio MCP](docs/STUDIO-MCP.md) for that contract and the
[RC1 review guide](docs/RC1-REVIEW.md) for the historical release checks and limits.

## Install and start

Requirements: Rust with Cargo, Node >=22.13, Python >=3.11, FFmpeg/ffprobe with libx264,
`libmpv.so.2` plus its development linker/pkg-config metadata, and a working X11 or
Wayland desktop. No models, browser, media or credentials are bundled.

```sh
git clone https://github.com/venetanji/storycraft.git
cd storycraft
npm ci --ignore-scripts
cargo build --locked
export PATH="$PWD/target/debug:$PATH"
export STORYCRAFT_DATA_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/storycraft"
export STORYCRAFT_PROJECT_MEDIA_DIR="/absolute/path/to/klaus-storycraft/media"
mkdir -p "$STORYCRAFT_PROJECT_MEDIA_DIR"
cargo run --locked
```

The locked Node dependency is the MCP SDK used by the local document-owner adapter.
Runtime package discovery uses that local dependency first and retains the explicit
`STORYCRAFT_MCP_SDK` override. Studio's authenticated connection belongs to the
external agent's MCP client.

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

## Studio generation

BFL Studio's MCP endpoint is `https://bfl-studio.preview.bfl.ai/mcp`. Connect it in the
external agent's MCP client and authenticate there. Storycraft receives neither the
client's OAuth tokens nor browser cookies. The old API Anything/browser transport and
login bootstrap are retired from active source and dependencies.

**Generate waits for an MCP agent.** Confirmed generation queues a durable
`awaiting_agent` request. A connected agent must read that queue, verify/upload the
frozen reference bytes, bind Library IDs, call Studio's `generate`, record receipts,
download the result and pass its local file to the native document owner. Installing
the SDK or connecting MCP alone does not create an unattended agent worker. Easel
settings are retained; its separate provider contract is not the Studio MCP route.

Read the frozen request before authorizing paid work. A textual @handle is not an
attached image. FLUX 3.1 Image uses explicit Library `images` (provider maximum ten).
FLUX 3.1 Video (`flux-3-omni`) uses up to eight named references or a separate
`start_frame`. Current Studio runtime evidence rejects combining them, so
Storycraft blocks that input plan without dropping required images. Turn off the
shot anchor and clear any pinned boundary for direct concept references.
Appearance references do not pin the first frame. Omni has no advertised end-frame
field. Full/Max keyframe requests retain guards against silently dropping required
concept/graph references. Character Sheet graphs/options remain editable, but the
observed MCP tools do not advertise that operation; it must report unsupported.

[Studio MCP](docs/STUDIO-MCP.md) describes exact input bindings, stable provider
operation IDs, recovery and local image/video import. Migration qualification does
not authorize generation or restarting another host's app, browser or services.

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
paragraphs per action. Ordinary MCP `assets.import` accepts up to 32 MiB. The separate
Studio output import validates image/video files up to 512 MiB in a background task.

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
node scripts/storycraft-agent-service.mjs --serve --root "$STORYCRAFT_DATA_DIR"
node scripts/storycraft-agent-service.mjs --root "$STORYCRAFT_DATA_DIR" --call storycraft_command --args '{"method":"projects.list","params":{}}'
```

Run the service under Thor's existing supervisor if persistence is needed; this repo
installs or changes no systemd service. The relay is `agent-mcp.sock` under that root.
SDK pin: `@modelcontextprotocol/sdk` 1.32.2. This relay connects to Storycraft's local
document owner; it does not connect or authenticate the external agent to Studio.

Typed MCP names replace method dots with underscores. `storycraft_command` accepts
`{method,params}`. The current complete schemas are exported by
`scripts/storycraft-mcp.mjs` and MCP tools/list. Main methods:

- `projects.list/get/create/clone/activate`; scenes and shots `create/update`.
- `concepts.create/graph/update/bind`; `nodes.create/update/connect`; custom categories.
- `assets.import`: canonical local media under workspace assets or
  `STORYCRAFT_PROJECT_MEDIA_DIR`, at most 32 MiB per file.
- `generation.prepare`, `generation.status`, `generation.submit`, `generation.recover`.
- `generation.mcp_pending/bind/receipt/import/import_status` for the external agent.
- `scene.render/status/resume`; `timeline.export/status`; `ui.navigate`.

Document mutations require a stable `operation_id`. Preparation freezes actual local
bytes, hashes and selected variants. Inspect its frozen review before paid submission.
Submission requires `confirm:true` and queues work for the MCP agent. The native bind
method returns the exact Studio arguments after every required input has a verified
Library mapping. The provider `operationId` equals the preparation UUID and stays
stable across retries/restarts. An ambiguous result requires Studio
`recover_generation` with that identity or `get_generation` with a known request ID;
never repeat generation blindly. Saved jobs, historical receipts, rejected takes and
existing media remain intact. New jobs retain their MCP provenance separately.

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
