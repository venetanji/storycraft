# Studio MCP

Studio helpers reuse the selected Codex MCP registration's existing HTTP or
stdio transport and OAuth owner. They restrict enabled tools without replacing
the connection URL/command. Set `STORYCRAFT_STUDIO_CWD` to the trusted project
directory when its Studio registration is project-local; both client startup
and the ephemeral read-only thread resolve that same project configuration.

At startup, an incomplete tool catalog permits up to six scoped metadata reads
with backoff in the same client. Each read keeps the existing RPC timeout.
Tool calls keep their existing operation identities. Authentication, discovery
and transport failures stop further metadata reads.

For independent shots already wired on loaded Studio boards, use the
[batch generation tools](BATCH-GENERATION.md): `canvas.quote_batch`,
`canvas.run_batch` and `canvas.batch_status`. They share a client per operation,
save before dispatch and refresh only due status, without per-job model loops.

Storycraft uses an external agent's authenticated BFL Studio MCP connection at
`https://bfl-studio.preview.bfl.ai/mcp`. The agent's MCP client owns OAuth and
provider tools. Storycraft's native document owner owns frozen local inputs,
target reservations, scene sequencing, durable receipts, local media import and
selected takes. No OAuth token or browser session is shared between them.

**Desktop generation** uses the connected Studio MCP after the user confirms a reviewed take. Storycraft verifies exact Library reference bindings, saves the operation ID before submission, polls the receipt and imports the original when the Studio connection permits downloads. Use **Recover / import** to check an interrupted operation or a completed take. Recovery uses its existing operation or request ID. A completed receipt releases the target for a new take even when the original is still in Studio.

**External generation.submit** queues work for the connected agent. Its pending list contains external-agent requests, including completed receipts awaiting local import. The desktop executor starts new provider requests only for confirmed desktop jobs.

## Reviewed Provider Contract

The authenticated `list_models` snapshot was observed on 6 December 2026 at the
endpoint above. The production workspace records the sanitized catalog at
`media/storycraft/bfl-studio-mcp-20261206/capabilities.json`. That is observed
capability evidence, not proof of paid generation or rendered output. Check the
connected server's current tools and model schemas before later generation;
retain the last tested implementation when provider behavior changes.

| Model | Reviewed reference semantics |
| --- | --- |
| `flux-3-1-image` | Image inputs use `images: ["asset:<uuid>"]`, maximum ten. Every selected local reference needs an explicit verified Library mapping. |
| `flux-3-omni` | `references` entries carry a `type` of `image`, `audio` or `video`, a `source` of `asset:<uuid>`, and an optional `name`; maximum eight. A separate `start_frame` is supported, but current runtime evidence rejects combining it with named references. Storycraft preserves each frozen input's media kind. |
| `flux-3-video`, `flux-3-max` | Keyframe video uses the model's advertised `mode`/`keyframes` contract, including timed tuples where supported. It cannot silently omit required concept/graph appearance references. |

Omni's `start_frame: "asset:<uuid>"` is separate from `references`. Fresh schema
readback advertises both fields, but Thor's independently authorized live sample
run reported that Studio rejects combining them. Storycraft conservatively
blocks that combination during preparation and binding, retaining all required
inputs instead of silently dropping one. Named appearance references do not
guarantee a first frame. The
observed Omni schema has no `end_frame`; an intended end pose in prose does not
create an exact end-frame constraint. Preserve the authored graph and surface an
unsupported request rather than silently dropping a required input. Local graph
validation can impose a smaller bound than the provider maximum.

In the shot’s **Inspector → Video**, select **Concept references** or
**Start frame**. Concept references turns off the exact start frame and removes
the boundary pin, without deleting either source image or changing concept
bindings. Start frame uses the selected anchor or pinned boundary.
First-frame-only generation requires a shot without required direct
concept/graph references. Existing concept-conditioned anchors retain their
generation provenance, but their input images are not direct video references.
A serial batch that creates anchors can therefore block at the video task;
choose the valid input plan explicitly and resume the batch. This migration does
not invent an automatic replacement for incompatible conditioning requirements.

The observed Studio tools include `generate`, `create_upload`, `complete_upload`,
`search_library`, `get_asset`, `recover_generation` and `get_generation`.
Character Sheet's former HTTP tool is not advertised by this MCP contract.
Existing Character Sheet graphs/options remain saved and editable, but that
generation reports unsupported until a separately reviewed capability exists.

## Agent Handoff

1. Prepare and review the frozen generation through `generation.prepare` and
   `generation.status`, or the native UI. `generation.submit` requires
   `confirm:true`. UI Generate and confirmed scene rendering use the same queue.
   Preparation and migration checks do not authorize paid generation.
   Select Studio MCP in Settings or call `provider.select` with
   `backend: "BflStudio"` and a stable mutation `operation_id` first.
2. Read `generation.mcp_pending` for queued work. Keep the preparation UUID,
   target, model, prompt, selected variants and hashes together. Do not substitute
   a similarly named concept, another image variant or a new local file.
3. Through the authenticated Studio tools, find and verify a matching Library
   asset, or upload the exact frozen bytes using the advertised upload flow.
   `get_asset`/upload completion supplies the verified Library identity; text in
   the prompt or a search result name alone is not an image binding.
4. Call `generation.mcp_bind` with every required local asset ID, its frozen
   SHA-256 and its verified remote Library UUID. The native owner validates the
   set and returns the exact Studio `generate` arguments. Use those arguments
   without changing the model, prompt or references. They include
   `operationId` equal to the preparation UUID and `waitSeconds: 0`.
5. With the user's generation authorization, send that exact Studio call once.
   Record accepted or recovered request state through `generation.mcp_receipt`.
   Preserve its stable operation identity and returned request/output IDs even
   if the provider result is ambiguous or the target is later detached.
6. Obtain the output through the authenticated agent's authorized download
   route and record its completed receipt with the actual output IDs. Download
   to the production repository's `media/` directory, calculate its SHA-256 and
   byte count, and pass the canonical local file and matching output ID to
   `generation.mcp_import`. Never send a signed URL, token or raw tool response
   into the native project.
7. Poll `generation.mcp_import_status`. Import validates/copies the file and
   probes video metadata in a background task, then the native owner attaches
   the output through its existing lifecycle. Preserve original and rejected
   takes. A detached target retains late media without changing its selection.

The agent must retain accurate Library mappings and receipts. The native app can
verify their shape and consistency with its frozen hashes; it cannot infer from
an arbitrary Library UUID that the remote asset contains the intended bytes.
Use the provider's authenticated upload/asset evidence for that assertion.

### Typed Scene Guides And Saved Controls

Standalone canvas input nodes can carry image, audio or video assets into an
Omni shot. An explicit `reference_name` binds exactly one selected asset under
that alias, scoped to the connected shot. The authored prompt is preserved;
unknown or duplicate aliases fail instead of becoming text-only references.
Concept appearance references use images. Image
generation and keyframe-only video models reject attached audio/video guides.

Preparation fingerprints files inside the active workspace's `assets/`, with
the existing 32 MiB per-reference bound. Audio accepts MP3/WAV/FLAC, video MP4;
FFprobe verifies the declared media kind and container. Video references must
be no longer than 20 seconds. Audio is not subjected to that video-only bound.
MP4 remains a video reference even when it carries dialogue; it cannot be
relabeled audio. Actual MP3 Library bindings use `type:"audio"`. The external
Studio connection's upload capabilities determine whether a new file can be
uploaded; a verified existing Library audio asset can be bound directly.

Saved shot/prompt `generation.studio_options` can preserve Omni
`generation_mode` and `prompt_upsampling`, or keyframe-model `generate_audio`.
These controls travel into the frozen native request and bound provider call.
Unsupported values or controls for another model fail at binding. Older
projects retain Fast/Argon and generated-audio defaults, and older image input
snapshots retain their serialized shape. A pinned first frame still cannot be
combined with Omni named references.

Generation recreation produces new takes. It does not reproduce stochastic
acting, timing or lip sync exactly, and it does not reconstruct FilmCraft's
multitrack edit or mix inside Storycraft.

## Native Methods

MCP tool names replace dots with underscores, for example
`generation_mcp_pending`. `storycraft_command` also accepts
`{"method":"generation.mcp_pending","params":{}}`. The running adapter's
tools/list is authoritative for complete schemas.

| Native method | Inputs and result |
| --- | --- |
| `provider.status` | Read selected routing. It does not inspect or establish the external client's OAuth connection. |
| `provider.select` | Select `BflStudio` or `Easel` for new requests using `backend` and stable `operation_id`. Saved jobs keep their original routing and receipts. |
| `generation.mcp_pending` | Read queued work; optional `project_id`. |
| `generation.mcp_cancel` | Cancel local, unclaimed work with `project_id`, `preparation_id`, mutation `operation_id`, `confirm:true`. It cannot cancel a provider call once reference binding freezes that call. |
| `generation.mcp_adopt` | Import-only adoption of a completed historical Studio job using its saved `project_id`, `preparation_id`, `request_id`, verified `output_ids`, stable `operation_id` and `confirm:true`. The stored request and any stored output IDs must match. It never constructs a new paid call. |
| `generation.mcp_bind` | `project_id`, `preparation_id`, mutation `operation_id`, and `bindings: [{asset_id, sha256, remote_asset_id}]`; returns the exact provider arguments after validating all frozen references. |
| `generation.mcp_receipt` | `project_id`, `preparation_id`, mutation `operation_id`, `provider_operation_id`, `state`, `output_ids`, and a known `request_id`; the provider operation ID must equal the preparation UUID. Missing/null request ID is permitted only for unknown acceptance. |
| `generation.mcp_import` | `project_id`, `preparation_id`, mutation `operation_id`, `remote_asset_id`, local `path`, `sha256`, `bytes`; requires a completed receipt containing that output ID and returns durable asynchronous import status. |
| `generation.mcp_import_status` | Read the import by its mutation `operation_id`; reuse that identity to reconcile a disconnected client. |

Native document mutations use stable `operation_id` values to reconcile replay.
Those IDs identify local mutations. Studio's camel-case `operationId` identifies
the provider generation and always equals the preparation UUID. Do not allocate
a new provider operation ID to recover an ambiguous request.

If `generate` times out or disconnects, use Studio `recover_generation` with the
same provider operation identity. Once a provider request ID is known, inspect
it with `get_generation`. Record the recovered receipt in Storycraft. Repeating
a paid generation with a new identity can create duplicate work. A receipt must
match the prepared job; changed local inputs require a new reviewed preparation.

## Import And Provenance

Studio output import accepts local images/videos up to 512 MiB
(`536870912` bytes). It verifies expected SHA-256, byte count and supported media
type, and performs video metadata probing away from the GUI thread. It accepts
local files under the native owner's permitted media roots, not arbitrary remote
URLs. The ordinary `assets.import` MCP operation retains its separate 32 MiB
limit; it is not the Studio output handoff.

New job provenance retains the model and frozen input bindings alongside
provider operation, request and output IDs and imported local media hashes.
Store no signed URLs or raw tool responses. Target reservations, restart/replay
and late output handling remain native-owner responsibilities. A failed import
does not justify another paid generation; recover the receipt or retry the
verified local file handoff with the appropriate existing operation identity.

After a definite local import failure, corrected path/hash/byte metadata uses a
new local import operation. The failed attempt is retained; the provider request
and generation operation stay unchanged. A successful or active import cannot
be replaced this way, and superseded failed attempts cannot run over a later
success. Exact-parameter retries still use their original local operation ID.

Completed legacy jobs awaiting download can be explicitly adopted for import
only. Their original receipt remains unchanged, `legacy_import_only` is recorded,
and binding a new provider call is forbidden. Obtain the existing owned output
through Studio MCP, then use the same verified local import flow. If recovering
that output must be deferred, `generation.detach` can release its local target
with an explicit reason and confirmation while preserving the receipt. A late
import then stays in the library without changing the selected take.

## Reuse And Migration Limits

This migration reuses post-RC1 `be4cbb6`, `src/inputs.rs` freezing/graph compilation,
the native generation/scene journal, mutation replay and output attachment. The
old Node transport could not be adapted directly: it sent cookie-authenticated
HTTP through API Anything, whereas Studio MCP authentication and provider tools
belong to the connected external client. Its transport, browser bootstrap,
catalog installer, transport tests and npm dependency are removed from active
source. The local MCP SDK remains pinned to `1.32.2`.

Saved projects, graph options, legacy jobs/receipts and existing media are
preserved. Historical release/source-freeze/catalog records describe their old
implementation and do not restore it. Existing private browser profiles, sealed
sessions and service definitions are outside this migration; no profile, token
or key is copied or altered. Existing third-party notices/licenses remain intact.

On the first load of an old generation journal, saved running batches are paused
and Studio preparations lose automatic submission. Their requests and receipts
remain available for inspection; resuming requires an explicit action. New MCP
batches retain their normal restart/replay behavior. A local queued request can
be cancelled before an agent binds its provider call; after binding, recover its
stable operation identity instead of assuming no provider work occurred.

Qualification covers request/reference guards, durable native state and local
import behavior. It does not authorize provider generation, prove paid model
acceptance or rendered quality, or resume Thor's frozen production. Any later
generation requires the user's authorization and a connected agent handling the
visible pending queue.

### Concept audio takes

From a Concept record or its canvas inspector, open **Concept audio → Generate
audio**. Enter an ElevenLabs key for this app session. Voice uses Eleven v4.
Enter a narration voice ID, or leave it blank and start each dialogue line
with its voice ID followed by a colon. Sound effects use Eleven SFX v3 and
can take a 0.5–30 second duration. Each **Generate one take** sends one
request and adds a saved alternate. Open **Audition** to play the saved file.
A dialogue take is a single mix with optional timestamp annotations.

In a shot prompt type **@** and search by Concept or take name. Pick the
specific take. The inserted alias stays with that take even when another is
generated from the same Concept. The review displays the take, media type
and frozen SHA-256. FLUX 3.1 Omni video accepts these explicit audio
references in reference mode. A missing file, wrong type, changed bytes,
incompatible model or missing verified Studio binding blocks the request.

The ElevenLabs key stays in app memory for the session. The external Studio
agent uses its existing upload and binding route for the reviewed file. For
`canvas-plan.mjs`, supply the verified remote mapping as
`bindings.assets[assetId] = { assetId: studioId, sha256 }`. Studio Canvas
planning accepts the binding only when the supplied hash matches the saved
take. An ElevenLabs take stays local until explicitly attached and uploaded.

### Native character sheets on a Studio canvas

Call `storycraft_canvas_plan` with the native project ID, the destination canvas ID
and verified Library bindings. Set `bindings.characterSheets[conceptId]` to the
desired preset, such as `video-pack` or `expressions`. The approved portrait
feeds a native sheet card. A new reference-mode video using that character
variant receives the sheet's mention. Previously selected takes retain their
recorded inputs. Scene cut notes identify local-only title graphics and gaps.

Preview the returned edits with Studio MCP at the current canvas revision, then
save that preview. Quote the sheet and the intended video before running either.
Select a sheet output before generating the dependent video. A downstream quote
also includes connected finishing tools such as upscale.

### Story canvas and notes

In **Concepts → Graph**, drag a concept to arrange it or click to edit it in the
right panel. The List view opens the same editor. Expand **Generation workflow**
to edit inputs and generators, including character-sheet stages. **Add note** creates a text card you can move, edit and link to a
concept. The portable project saves notes, positions and links. Pan by dragging
the background and zoom with a pinch or the wheel. Open **Writing** to locate text cards, including project notes and sourced relationships. Image cards fill their preview edge to edge. Open the right panel to inspect the full reference.

**Studio → Sync to BFL Studio** sends a snapshot of this project's story canvas through
the external Codex MCP client. Sign in to Studio with canvas read and write
access first. Select the board settings JSON on first use, or point
`STORYCRAFT_CANVAS_SETTINGS` to that file. The default connection name is
`bfl-studio`; set `STORYCRAFT_CANVAS_SERVER` to use another Studio connection.
The file contains the Storycraft project ID, Studio image bindings, and a list
of named boards with their canvas IDs and partition options. Sync writes its
per-board manifests beside this file, so keep them together. Each Studio canvas
holds up to 100 cards. The linked story board, concept library and index can use
separate canvases. Sync reports conflicting edits for review. Generation remains
a separate Studio action.

### Camera direction

Shots have an optional `camera` string, up to 500 characters, separate from the
action/dialogue in `description`. Edit it in the Storyboard details, Video
settings or request-only Regenerate drawer. Discarding the drawer preserves the
saved shot. `shots.create` and `shots.update` save the field; `generation.prepare`
can override it for one video request. Omit the override to inherit the shot,
or pass `"camera":""` to clear it for that request. Image requests ignore the
saved video camera and reject explicit camera overrides.

The native compiler freezes camera text separately and appends one `Camera:`
paragraph to the effective video prompt. Any `@concept` in camera text must
resolve to the same exact selected media as a prompt mention. There is no new
provider `camera` argument: the connected Omni model schema exposes none.
`canvas.plan` instead exports the text as the Studio card's separate `camera`
field and resolves its aliases against the attached inputs. Existing projects
without the field load with an empty direction; saved takes remain selected.

Keep camera direction short: framing, angle and movement. For example,
`Eye-level medium three-shot. Slow lateral drift; keep the passing bread visible.`
Character sheets remain direct inputs; camera prose cannot replace them.
Camera obedience and continuity require visual review of a rendered take.

For new FLUX 3.1 Video nodes use `flux-3-omni` with either named references or
one explicit start image. Do not silently discard required sheets to switch
modes. Legacy Full/Max end frames, timed keyframes or continuation need explicit
review before migration; Omni does not expose equivalent controls. A model
change applies to future generation and never changes an old take's provenance.

Source evidence: authenticated Studio MCP `list_models`, Canvas node reads and
validated/saved camera edits on 7 December 2026. Context7 was unavailable in the
session's tool catalog; the connected provider schemas were used directly.

### Choose canvases in Storycraft

Open **Concepts → Graph** and choose the canvas for the project's concepts. The
native story graph remains available in the same picker. Under **Production → Graph**, choose an episode, then link one or more saved canvases.
Each episode remembers its active canvas. Select a card to edit its Studio node settings in the right panel. **Regenerate** quotes that node. For supplied footage, choose **Enable regeneration on this node** first. The scope picker also supports downstream nodes and the entire canvas. Confirm the displayed credits to run it, then choose **Use on node** beside the desired output. **Open storyboard shot** opens local shot details. The left drawer holds episode, canvas and scene navigation.

**Load canvas** accepts a Studio canvas URL or ID through the configured Studio
MCP connection. It also opens an exported canvas plan, story graph manifest or
normalized board JSON. **Refresh from Studio** updates a saved snapshot on
demand. When Studio omits scene bounds, the viewer identifies cached or estimated
group geometry. Storycraft stores the board and its assignments with the project.
The MCP method `canvas.import_board` accepts the same normalized board, with an
optional `episode` or `concept` assignment.

The download arrow on a media node saves its selected Studio output for local
playback. A cached or linked original plays directly. Desktop-confirmed shot
generations attempt to import their result automatically when Studio completes
it. The node download arrow and **Import from Studio** on a finished shot try
the saved Studio session first. If Studio requires a sign-in or reports missing
scope, the same action opens consent once and retries the original download
afterwards. It requests `media:download` together with the app's other Studio
scopes. Studio verifies access when the app requests the original.

For automation, call `canvas.quote_node` with the native project, canvas and node IDs. Pass its result as `approved_quote` to `canvas.run_node` with an explicit confirmation and stable operation UUID. `canvas.recover_run` checks the durable run ID through Studio and records its outputs on the matching native canvas card. Use a new recovery operation ID for each new status observation. Set `STORYCRAFT_CANVAS_SERVER` to the external MCP connection name used by the desktop app.
