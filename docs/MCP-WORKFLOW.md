# Production through Storycraft MCP

The agent works through Storycraft MCP. Storycraft owns the document, exact
reference choices, provider requests and saved receipts. Its adapter uses the
existing authenticated Studio connection internally; the operator does not need
to alternate between a Storycraft tool and many direct Studio calls per shot.
OAuth stays with that connection. No browser session or credential copy is used.

Use `studio.inspect` with `kind:"canvases"` to discover existing boards (up to
25 per page; `cursor` maps to Studio's `before`). Then `canvas.load` reads an
exact Canvas UUID through the maintained reader and caches it in this project.
Set `concept:true` only when linking the intended knowledge-base board to the
project's Concepts view; `episode` can instead link an episode board. Loading
does not edit Studio or generate, and preserves existing native links/history.

Use `canvas.create` with a stable UUID and title for another experiment board.
It creates and caches that exact Studio canvas without generation. Preserve the
creation receipt if caching fails; recover the existing canvas ID instead of
creating a replacement. The original project and canvases remain intact.

## Upload reviewed reference media

Use `library.upload` (`storycraft_library_upload`) with the existing
`project_id`, a stable UUID `operation_id`, and the reviewed absolute `path`,
`mime`, `bytes` and lowercase `sha256`. Set `STORYCRAFT_DATA_DIR` to the data
root of the connected native document owner. The file must resolve inside that
workspace's `assets/` or the configured `STORYCRAFT_PROJECT_MEDIA_DIR`.
The adapter validates the complete local payload and its media signature.
It accepts MP3, WAV, PNG, JPEG, WebP, GIF and MP4 through the lower of the
512 MiB local cap and Studio's media-type limit.

On completion the receipt identifies the ready Library asset, its verified
media kind and the reviewed local hash and byte count. Save that exact
`asset_id` with the source reference and use its verified kind in the frozen
provider call. Use `assets.import` to manage the local project asset.

After a lost reply, use the same operation ID and exact arguments. The adapter
returns a saved completion or resumes the same Studio intent when successful
byte transfer was recorded. `creation_unknown`, `upload_held` and
`upload_unknown` require inspection of the original attempt. A new operation
ID could create a duplicate. `completion_pending` can safely reconcile the
same intent. Private receipts live under `studio-library-uploads/` in the data
root and store only operation state, reviewed inputs and opaque IDs. The signed
storage instruction stays in memory during the single PUT.

Use `library.upload_batch` (`storycraft_library_upload_batch`) for up to eight
reviewed files in one project. Provide `project_id` and an `items` array with each
file's distinct `operation_id`, `path`, `mime`, `bytes` and `sha256`. The
default permits two active uploads and `concurrency` may be set from one to four.
The batch verifies local inputs and original operation ownership before opening
one Studio connection. Each new upload validates and freezes its own bytes
again at dispatch.

Results stay in input order and report `completed`, `held`, `error` or
`not_started` independently. Held entries include their exact upload stage.
After a transport failure the batch stops starting pending items and retains
receipts for calls already in flight. Resume with the same item UUIDs and
exact inputs. Earlier completed uploads are already committed in Studio.

Use `library.inspect` (`storycraft_library_inspect`) to review 1-8 exact
project-relevant Studio assets as unbound Library candidates. Pass the
existing `project_id` and `items: [{asset_id, request_id?}]`. When supplied, the
request ID must list that asset among its outputs before its preview is read.
The response includes inline images or video posters where Studio supplies
them, and available size, format, dimensions and duration metadata. Video
results indicate when a poster is unavailable. Canvas selections, generation
receipts and links stay untouched.

Use `library.download` (`storycraft_library_download`) with `project_id`, an
exact `asset_id`, and an explicit positive `max_bytes` through 512 MiB. It
downloads that selected original to the standard workspace cache and returns
its canonical path, media kind, byte count and SHA-256. An oversized or
mismatched Studio response fails before transfer. A completed replay verifies
the cached bytes against the saved hash. Older cache records gain a hash from
the bytes already stored. An interrupted download confirmation resumes from
its existing receipt after cache verification.

Use `library.download_batch` (`storycraft_library_download_batch`) for up to
eight reviewed originals in one project. Pass `project_id` and
`items: [{asset_id, max_bytes}]` with distinct exact IDs and an explicit byte
limit per asset, through 512 MiB each. The default concurrency is two and can
be set from one to four. The batch shares a Studio connection restricted to
`get_asset` and `confirm_download`. The connected account must already have
`media:download` for transfers. Storycraft uses the transferable original
supplied by Studio and its existing workspace cache.

Results are ordered by input and report `completed`, `error` or `not_started`.
Completed results include the canonical path, kind, bytes and SHA-256. After
a permission or transport failure, the batch reports `dispatch_stopped` and
lets active attempts finish. Replay the same exact asset IDs and byte limits
once the connection is ready. Cache hits verify their saved hashes locally
and pending confirmations reuse their recorded download IDs and receipts.

## Inspect a group once

`canvas.inspect_batch` accepts up to eight `{canvas_id,node_id}` targets across
loaded boards. It reuses one Studio client and native project snapshot for
the entire group, avoiding a separate transport startup per canvas. Returned
snapshots retain their own revisions and exact references. Optional latest runs
remain unbound recovery evidence. Its node reads retain the four-request bound.
Independent Canvas groups overlap within that same shared four-request bound,
including outline, node, reference and latest-run reads. Results keep the first
requested Canvas order. A transport failure or inconsistent snapshot stops
queued reads while already-started reads finish; no document or provider write
occurs during inspection.

For a whole-canvas run, keep the exact approval and its verified Studio run
ID. Pass them with the native project and canvas IDs to
`canvas.reconcile_run`. One Studio read checks the original step keys and
credit ceiling, returns every step, and records changed node receipts in
Storycraft. Unchanged and unsubmitted steps need no native write. Use the
returned run for progress reporting and keep to the batch's check interval.
With `continue_pending:true` and `confirm:true`, Storycraft can continue
pending steps of that same approved run and return the verified reply in
the same call. It never creates a new run. A lost reply leaves a durable
intent and triggers one read of the same run so partial acceptance is visible.
Subsequent checks wait for evidence of progress before attempting another
continuation. For completion-driven queues, an exact generation metadata
request to `studio.inspect` accepts `wait_seconds` from 0 through 25.

An approved run can have a durable shell whose single step is still pending
without a provider request. After exact read-only recovery has bound that run
to its native batch operation, `canvas.resume_batch` can continue 1-8 explicitly
selected operations with `confirm: true`. It uses Studio's
`resume_canvas_submissions`, retaining the original immutable scope, budget,
run ID and submission IDs. It neither quotes nor starts another run.
Unbound latest-run candidates, larger budgets and different/multiple step
scopes fail before any continuation. Already submitted or finished steps are
read and recorded without a continuation call. A lost continuation reply keeps
the bound run and requires read-only reconciliation; do not create a new run.
Before continuing, Storycraft exclusively creates and fsyncs an intent under
the workspace's `studio-canvas-continuations` directory. It never clears that
intent automatically. Even if later reads still show a pending step, another
continuation is held rather than replayed after ambiguous acceptance. Preserve
these intents together with the native run journal when retaining a workspace.
The sole production queue owner must reserve capacity for these pending steps
within its existing eight-job limit. Continuation uses the same bounded receipt
deadline as `run_canvas`; clients should allow enough time for the batch.

`canvas.inspect` accepts one loaded `canvas_id` and 1-8 explicit `node_ids`.
It returns full authored prompts, camera, settings, selected media and the
deduplicated direct/scene inputs with one authenticated client. Reads run with
bounded concurrency; the revision must remain consistent through the snapshot.
Image and audio roles stay distinct, and no required sheet is inferred or dropped.

```js
await storycraft_canvas_inspect({
  project_id: project,
  canvas_id: canvas,
  node_ids: [opening, storm],
  previews: [{node_id: klausSheetNode, asset_id: selectedKlausSheet}]
});
```

Up to eight exact previews can be included. An asset must be selected on an
inspected node/reference or recorded in that node's native run history. The MCP
reply includes inline image/poster content and separate metadata, so visual
reference review also stays within Storycraft. This does not download full media.

An explicit `latest_run:true` includes the current Canvas run as an **unbound
candidate**. Its presence does not establish which batch operation created it.
It never rebinds an uncertain receipt, selects a take or retries generation.

## Edit a group together

Use `canvas.preview_edits`, then `canvas.apply_edits` with the exact same
`operation_id`, `base_revision`, edits and returned `proposal_hash`. Each accepts
up to 30 full `put_card`/`put_scene` records or `select` edits. Use full records
from inspection when editing an existing node, preserving its settings,
reference order and selection. Node/scene deletion is outside this bulk path.
Clearing an existing selection requires explicit `confirm_removal:true`.

Studio currently limits an edit proposal to 30 records and a canvas to 100
cards. Split larger authoring packs into reviewed chunks, using each applied
revision for the next preview. Use another loaded canvas when the board is
full; never discard existing nodes to fit a batch.

The preview is free and does not save. Applying the reviewed proposal never
generates. Once Studio acknowledges the edit, Storycraft updates its native
cache from the accepted records without re-reading every card. Native links
and run history survive. Optional `links:[{node_id,shot_id}]` or
`links:[{node_id,concept_id}]` must identify real objects in this project.

If Studio's edit reply is lost, inspect before recovery using the original
operation identity. The adapter does not replay the write. If the provider
acknowledges an edit but native caching fails, the result reports `cached:false`
and the applied revision. Use `canvas.sync`; do not apply the edit again.

`canvas.sync` is the explicit full refresh for an already-loaded board. It uses
four concurrent node reads with revision checks, paginates long text and stops
starting new reads after a failure. If the outline confirms the cached revision,
it returns after one read. The normal edit/selection path does not need a full
refresh after each operation.

To use a newly made concept in a canvas prompt, pick its **Add to canvas**
suggestion after the concept has a selected, Studio-bound image. Agents can use
`canvas.add_concept_reference` for the same operation. It verifies the selected
image, reuses a matching card, and returns the exact card ID and alias.

## Choose outputs together

`canvas.select_outputs` accepts 1-8 exact `{node_id,run_id,asset_id}` selections.
It verifies completion and output ownership, deduplicates shared run reads,
and applies one selection edit followed by one native cache update. Previous
run records and reference wiring remain available. This chooses Canvas outputs;
it does not fabricate native assets, change a local edit or download every take.

## Submit and follow one batch

Use `canvas.quote_batch` and one confirmed `canvas.run_batch` for independent,
already-wired nodes. Keep the complete quote and stable operation ID. Then use
`canvas.batch_status` for the whole batch and honor `next_check_after_ms`.
Early checks use the cache; due checks share a connection and back off to
30/60/120 seconds. Do not spin through one model turn for each job.

For an explicit video node, each `@alias` in the saved prompt or camera needs
a direct connection to the matching media card. Open the reported video node,
wire the intended card and quote the updated revision. A connected card with a
missing selection can still reach Studio's selection checkpoints. Batch quotes
require all selections to be ready.

An uncertain paid submission stays held. Inspect existing evidence and use only
verified run identities for recovery; a timeout or empty operation lookup is
not proof that no job was accepted. None of the bulk inspect/edit/selection
methods can call `generate` or `run_canvas`.

The Studio adapter waits up to 330 seconds for each `run_canvas` receipt.
Set `STORYCRAFT_STUDIO_RUN_CANVAS_TIMEOUT_MS` on the adapter process to adjust
that wait. Other adapter RPCs have a 90-second deadline. The configured Codex
MCP tool timeout and the caller's overall batch timeout also apply. A single
canvas dispatches its nodes in sequence, so allow time for each receipt.

Dependent work still has review boundaries: inspect/select a completed new
reference, then quote its downstream video. Independent video jobs can run
while another reference is being made. There is no unattended paid worker or
automatic reroll. See [the generation contract](BATCH-GENERATION.md).

## Qualification and installation

Offline tests cover bounded parallel reads, shared-reference/run deduplication,
exact typed media, revision drift, one edit/cache update, lost replies and
cache-only recovery. A packaged adapter is exercised through official SDK
1.32.2 using a synthetic provider and a native-control fixture; it performs no
real provider generation. The native binary/control methods are unchanged.

Install the matching adapter resources, including `studio-workflow.mjs` and
`studio-library.mjs`.
Point the Storycraft connector at the intended document owner's socket and
set `STORYCRAFT_CANVAS_SERVER` plus `STORYCRAFT_STUDIO_CWD` to the existing
approved Studio registration/project. A source fetch does not upgrade an old
MCP process or its cached tool catalog. Preserve other running owners and their
workspaces; qualify changes before using them for production.
