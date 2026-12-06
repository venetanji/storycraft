# BFL Studio MCP Migration

Goal: replace Storycraft's API Anything/browser generation route with the
agent's connected Studio MCP, and attach returned media through the native
document owner with reviewed references and complete generation provenance.

User-selected architecture: the agent owns the authenticated Studio MCP
connection. Storycraft owns local preparation, target reservations, durable
operation identities, scene sequencing, asset import and selected takes.
Storycraft does not borrow OAuth tokens, launch Chrome or read cookies.

Generate queues a durable request for the MCP agent. The agent reads pending
requests, uploads/reuses the exact selected image variants, binds their hashes
to Library IDs, obtains the exact generate call, and records accepted/recovered
receipts. A returned file is imported and attached by the native owner in the
background. Queued work must visibly say that it is waiting for the MCP agent;
an MCP connection alone does not run an unattended agent worker.

Reuse RC1 be4cbb6 (parent 6c8df0f), src/inputs.rs file freezing and graph
compiler, control_generation's durable preparation/scene journal, main's
submit/download/output attachment lifecycle, control mutation replay and
continuity video probing. Old cookie HTTP transport is incompatible with the
client-owned OAuth MCP contract; remove it from production and dependencies.
Preserve all saved projects, jobs, variants, legacy receipts and outputs.

## Work

- [x] Implement the pure Studio MCP request/reference/receipt contract using
  the authenticated list_models snapshot. Direct references remain explicit;
  no required reference is silently omitted. Omni supports separate start_frame.
- [x] Implement bounded, verified media import for image/video output up to
  512 MiB, with SHA/size/type validation and video metadata off the GUI thread.
- [x] Wire native pending/bind/receipt/import methods and typed MCP tools into
  the existing generation/scene lifecycle. Reserve targets and retain late
  output behavior; use stable provider operation IDs and reject stale inputs.
- [x] Remove API Anything/browser runtime code/dependency and update the
  provider copy/docs. No cookie fallback, private token transfer, OAuth browser
  automation, or generation during migration qualification.
- [x] Run targeted regressions, Node/Rust checks and native isolated-owner
  image/video import plus restart/replay proof. Independently review changes.
- [x] Publish reviewed source and prepare Thor isolated qualification handoff.
  Do not restart Thor, migrate its workspace or resume its paid generation.

## Ownership

Root owns shared integration, lifecycle/UI wiring, source publication and native
QA. Independent workers own a pure request module, a pure media-import module,
and removal of obsolete Node runtime/dependency/docs. They do not own shared
control_generation/main/model files or live workspaces.

## Contract

- Studio endpoint is https://bfl-studio.preview.bfl.ai/mcp.
- Advanced image model flux-3-1-image uses images:[asset:<uuid>] (max10).
- Advanced video model flux-3-omni uses named references (max8) or a separate
  start_frame. Current Thor live samples reject combining them despite the
  permissive schema; fail closed at preparation/bind without dropping inputs.
- Keyframe-only FLUX 3/Max models retain existing omission guards.
- Do not represent Character Sheet's unadvertised tool as an available MCP
  operation. Preserve graph/options and report unsupported capability clearly.
- Downloads occur through the authorized agent; Storycraft ingests local
  files, never arbitrary remote URLs or signed credentials.
- Record provider request/operation/output IDs, model and frozen input bindings
  alongside local media hashes. Never store signed URLs or raw tool responses.
- UI goal remains paused; this work is the separately requested MCP migration.

## Verification

Reviewed code candidate: `81341373983fe5b60644316aff50115dca09cf0f`.
261 Rust tests and 14 Node/SDK tests pass, along with formatting, all-target
Clippy with warnings denied and a native build. Both recovery findings are
resolved and independently reviewed. The final Omni compatibility delta also
has an independent review with no actionable findings.

Compiled native app plus official SDK qualification uses a fresh isolated
workspace, simulated receipts and tiny synthetic files. It verifies 52 typed
tools, concept/anchor images, direct-reference video, separate first-frame-only
video, verified background attachment and real owner restart/import replay:
four jobs/four assets, canonical Klaus nine scenes/17 shots/334 prompts unchanged.
All owned QA processes exit. No paid provider call or production-data mutation
is part of that qualification. Installed/frozen runtimes do not update implicitly.

Published code/verification pin: `8b8cac15b1196bd75399f16a29d337c909855178` on
private `venetanji/storycraft` main. Remote readback verifies the pin and unchanged
RC1 tag. The final task receipt records delivery of the source-only Thor handoff;
delivery is distinct from its acknowledgement or isolated adoption result.
