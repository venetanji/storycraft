# Working in Storycraft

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

Edit the picture cut, review imported dialogue alternatives, and export and play MP4s locally. See the [Sequencer guide](SEQUENCER.md) for native controls and the agent placement contract.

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

The service can run under a local process supervisor. The relay is `agent-mcp.sock` under that root.
SDK pin: `@modelcontextprotocol/sdk` 1.32.2. This relay connects to Storycraft's local
document owner; it does not connect or authenticate the external agent to Studio.

Typed MCP names replace method dots with underscores. `storycraft_command` accepts
`{method,params}`. The current complete schemas are exported by
`scripts/storycraft-mcp.mjs` and MCP tools/list. Main methods:

- `canvas.inspect/sync`, `canvas.preview_edits/apply_edits` and
  `canvas.select_outputs`: [bulk authoring and reference review](MCP-WORKFLOW.md).
- `canvas.quote_batch/run_batch/batch_status`: bounded generation and backoff.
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
