# Efficient Studio batches

For grouped reference inspection, inline previews, authoring and take selection,
use the [Storycraft MCP workflow](MCP-WORKFLOW.md). Keep those phases inside
Storycraft too; they do not require a direct per-node Studio tool loop.

Use the batch MCP tools for independent, already-wired Canvas shots. One quote
call covers up to eight explicit targets; one confirmed run call submits them
with bounded concurrency. One status call returns the entire batch. Each phase
reuses a single authenticated Studio client, rather than spawning a client for
every node. The existing client owns OAuth; no credentials are copied.

```js
const approved = await storycraft_canvas_quote_batch({
  project_id: projectId,
  targets: [
    {canvas_id: openingCanvas, node_id: wideOpening},
    {canvas_id: openingCanvas, node_id: crewCloseup},
    {canvas_id: voiceCanvas, node_id: stormDialogue}
  ],
  concurrency: 4
});
// After approval of this exact scope and ceiling:
const batch = await storycraft_canvas_run_batch({
  project_id: projectId,
  operation_id: savedBatchOperationId,
  approved_batch: approved,
  confirm: true
});
const status = await storycraft_canvas_batch_status({
  project_id: projectId,
  batch_id: batch.batch_id
});
```

Keep the complete quote and stable batch operation ID. Concurrency defaults to
four, with a range of one to eight. This caps requests in flight, not the number
of videos the provider is currently rendering. Total submitted work is bounded
by the eight approved targets; completion does not create more jobs. Unknown
acceptance holds its dispatch slot until reconciled. The native owner enforces
the dispatch cap even when two clients try to resume the same batch.

Within one adapter process, the batch adapter dispatches one paid request at
a time per Canvas, in the approved node order for that Canvas. Free slots go
to other ready canvases.
The next submission can start after the previous call returns, so several
accepted jobs on the same Canvas can render concurrently. This is conservative
Canvas write ordering based on uncertain submission replies observed during
production. The cause of those replies remains unverified.

## References and dependencies

Choose exact nodes from boards loaded into this native project. Each quote must
cover exactly one fresh image, character-sheet or video node, with all upstream
selections resolved. Model, prompt, camera, reference roles/order and settings
come from the saved Studio node and its approved quote. Batch execution does
not reconstruct a prompt or remove character sheets to fit a first frame.
Studio revalidates the quote against the current node revision before spending.
A video node's saved prompt and camera are checked for exact `@alias` matches
on its direct image, sheet, video, audio or media tool inputs. Connected text
can still contribute directions. Storycraft checks the entire batch before
requesting any quotes and validates each pending node again before its paid
claim. Each operation shares a fresh outline per canvas for these checks and
verifies its revision against the full node read.

A failed read or stale quote before the paid boundary fails only that unclaimed
entry and releases its local reservation. It cannot be mistaken for ambiguous
provider acceptance. Review a fresh quote for another attempt.

Dependent anchors, unresolved take choices and downstream/all scopes stay with
the existing scene/Canvas workflows. Studio plans downstream and whole-canvas
scopes, while the local alias check applies to explicit video-node quotes and
runs. Connected supplied-empty and generated references retain their selection
checkpoints in Studio. The batch path requires a ready quote with one step.
Tool nodes continue using the existing single-node controls.

## Durable submission and recovery

The GUI owner saves the approved quotes and provider operation UUIDs in the
existing card run history before any provider call. It atomically marks each
claimed entry `submission_unknown` before dispatch. Accepted run IDs, progress
and outputs are then saved on that same record. A crash or lost reply preserves
uncertainty and the exact operation identity. Neither replay nor status recovery
buys another take. Selected takes and original references remain unchanged.

Post-claim diagnostics distinguish the MCP tool error result, RPC errors,
transport loss, incomplete replies and local receipt failures. The native
journal stores fixed descriptions, bounded numeric codes/status and an optional
reported run UUID from a failed receipt write. Provider messages and metadata
stay out of the journal. A protocol rejection is diagnostic evidence, and
the entry stays held until its acceptance is reconciled.

Replaying `canvas.run_batch` with the same operation and approved payload reads
the current journal after its idempotent prepare. It can dispatch remaining
unclaimed entries; it never resubmits known or unknown provider work. A provider
`pending` state with a saved run ID also stays outside the submission pool.

If Studio accepted a call but its reply was lost, reconcile the exact saved
provider operation externally. Once its run ID is verified, supply it explicitly:

```js
await storycraft_canvas_batch_status({
  project_id: projectId,
  batch_id: savedBatchOperationId,
  recoveries: [{provider_operation_id: savedProviderOperationId, run_id: verifiedRunId}]
});
```

This reads the supplied run, verifies its canvas and matching node step, and
records its receipt. It never substitutes a new operation or guesses that the
latest run belongs to this batch. Existing run IDs and terminal output identities
cannot be replaced. Cloning a project keeps source history as provenance; a
clone cannot dispatch its parent's batch journal.

## Status without busy polling

The summary contains total/counts, per-node states and output IDs, unknown
acceptance flags and `next_check_after_ms`. Early status calls use the native
cache without starting a Studio client. Due checks use one shared connection,
deduplicate identical run IDs, and run concurrently. Native check leases prevent
two callers from fetching the same run simultaneously. Unchanged progress backs
off from 30 to 60 to 120 seconds; progress resets the delay. Finished runs stop
polling. The existing desktop node inspector uses that same backoff cadence
instead of its former four-second interval.

The provider has no qualified completion push hook here. Honor the returned
delay and ask for one batch summary; do not loop model turns over individual
jobs. The batch command submits and returns. It is not an unattended worker:
status refreshes need an active app/client call, and recovery can leave uncertain
entries held for review. Output media stays in Studio until explicitly imported;
there is no automatic download of every take.

## Verification

Offline tests exercise parallel calls and their cap, one client per phase,
pre-submission persistence, lost replies, unchanged reference/selection state,
cache deadlines, duplicate status coalescing, approved scope, run identity and
instant-completion receipts. Rust tests reopen the real workspace store and
retain the same uncertainty/quote record. Tests use synthetic receipts and no
provider calls. Deployment requires both the native binary and its matching
MCP adapter/resources; fetching source does not upgrade a running owner.
