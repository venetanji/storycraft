# Storycraft functionality map

Updated 6 December 2026. Status distinguishes working local behavior, qualified
provider code, and remaining production integration. Trailer-v2 concept,
anchor and video generation, the three-minute export and the separate live
FilmCraft handoff have completed through the native MCP owner.

## Working locally

| Area | Available behavior | Remaining limit |
| --- | --- | --- |
| Desktop | Storycraft name, native application ID and Omarchy launcher. The launcher builds the latest local source, refuses stale fallback and prevents a second workspace owner. | Existing instances need a normal restart to load changes. |
| Workspace | SQLite projects, scenes, shots, prompts, assets, jobs, graph structure and JSON import/export. Process-wide owner lock protects direct launches and CLI imports. | One live document owner; no network collaboration service. |
| Agent control | Official SDK MCP tools connect through a private socket to the running GUI owner. Project cloning, concepts/categories/graphs, reference import, variants, scenes/shots, prepare/review/submit/status/discard, serial scene rendering, source trims and native-audio timeline export are available. Stable operation IDs reconcile document commands and generation receipts. The persistent client service is enabled for login and independent of Codex. | Local same-user control; broader collaborative undo and remote deployment remain pending. |
| Design library | Editable Characters, Props, Locations, Styles and Moods defaults; custom categories, rename, search and concept thumbnails. | Categories are local; BFL exposes its own character/product/style roles. |
| Concept production | Clicking a concept opens its own editable graph. Blank, simple generator, character-sheet and saved category workflows; references/style/text inputs, generators and concept output. The Character Sheet workflow composes Character, Clothes and Accessories into one selected image before its real BFL sheet-tool stage. Layout, Fast/Quality, optional instructions and headless body views persist per stage and are editable through MCP. | Actual paid BFL sheet acceptance/download remains untested; existing workflows are retained and their tool can be changed explicitly. Complete keyboard port navigation remains pending. |
| Graph | Ordered image/text inputs, visible wires/ports, semantic concept-to-shot bindings, disconnect, fit/pan/zoom and structural Undo/Redo. Global graph and scoped concept positions remain separate. | No full command transaction history for all text/storyboard edits. |
| Variants | Ordered concept images, selected output, per-shot variant overrides, one concept bound to multiple shots, generated stage takes retained, direct final-stage publication to concept output. | No side-by-side comparison editor or automatic character identity assessment. |
| Saved concept prompts | Review source-category mappings and import image prompts into grouped production graphs, retaining every source ID and version. Repeat import is idempotent and preserves edited generators. Independent source versions are preferred when available; dependent prompts require an actual image. | Historical positional and named references may need an explicit image selection. They are never invented or silently attached by name. |
| Klaus | Original project contains 51 scenes, 93 shots and 334 prompts. Its 136 reusable image prompts group into 96 concepts: 56 characters, 14 props and 26 locations. Existing generation outputs remain separate from this prompt import. | Source ages and costumes remain distinct. No historical image batch is automatically imported. |
| Storyboard | Scenes with multiple shots; collection/scene filters, Image/Video inspector tabs, inline anchor and shot generation, compact video controls, output filters, take thumbnails with separate preview/selection, persistent imported/retimed take history, readiness details, concept chips and exact-variant selection. Settings is a dismissible drawer that blocks background edits. | Shot editing is not a complete film-editing timeline; side-by-side take comparison remains pending. |
| Tags | Highlighted known handles, error styling for unresolved handles, thumbnail autocomplete and explicit image-variant binding. Authored prompt stays intact; the effective image prompt uses actual positional image syntax. | A textual name alone never counts as attached reference media. |
| Generation review | Background media preparation, canonical path containment, local SHA-256 checks, frozen prompts/settings/reference IDs, first-frame thumbnail and confirmed BFL Element revision. Jobs retain the reviewed snapshot. | New provider write acceptance needs actual readback; local tests do not prove generated visual quality. |
| Shot/scene playback | In-app libmpv video/audio with play/pause, restart, seeking, elapsed/total time and mute overlaid inside the image. Controls reveal on hover/focus and stay visible while paused or unavailable. Continuous scene playback uses the whole-cut clock, including still and empty shots; MCP timeline export retains exact source trims and native audio. | Loading gaps remain between files; standalone audio preview is pending. |
| Sequencer | Picture timeline with independent clip selection, reordering, source-frame trims, graph-preserving Split, guarded cut Undo/Redo, exact output-frame agent context, local audio auditions, explicit take acceptance and in-app export preview. | One picture track; structural edits invalidate incompatible Canvas history. Non-24-fps splits can change the total by one frame through per-clip rounding. No independent multitrack audio mixer. |
| FilmCraft delivery | The actual Klaus v2 handoff imports 17 selected sources into a separate live bin and assembles 4,320 frames at 24 fps, preserving source trims, linked native audio, silent title and the original edit. Asset/hash and placement ledgers reconcile ambiguous replies. | The verified handoff driver is project-specific; a general in-app FilmCraft round trip and alternate-take browser remain pending. |
| Continuity | UI and durable asynchronous MCP capture of the previous same-scene shot's last retained frame, source frame/hash provenance, FLUX keyframe video mode, and stale prior take/cut checks. MCP preparation accepts additional timed image keyframes, frozen and synchronized separately from appearance references. | Pinned frames do not establish motion or acting quality. Video-to-video continuation and timed-frame authoring inside the graphical inspector remain pending. |
| Responsiveness | Hidden Wayland EGL vsync stall fixed; decoding, frame extraction, probing, hashing and library requests run off the GUI thread. Native pickers, file copying and text import/export run in background tasks with captured destinations, atomic file publication, cancellation and supervised failure handling. Shutdown has a bounded wait for blocking workers. Dot-grid spacing is bounded at extreme fit zoom. | All possible alert triggers have not been reproduced. Owner-side document serialization, large image loading and inter-file preview gaps remain separate profiling targets. This does not qualify FilmCraft's reported freeze. |
| Audio default | Suno is selected visibly; unconnected audio generation is disabled. | Suno's real attempt/track lifecycle is not connected. |

## BFL Studio provider

The local driver reuses the sealed API Anything 0.6.1 session from the dedicated
Chrome profile the user authenticated through Discord on 5 December. It is
`~/.api-anything/profile`, Default, with loopback CDP 9226. The approved profile
record lives outside this repo; refresh imports only that profile.
Current
read-only discovery confirms FLUX 3.1 Image, FLUX 3.1/Omni video, FLUX 3 Max and
full FLUX 3 keyframe video. The image model is already FLUX 3.1 Image; 2k is a
valid current resolution alias. Older image models are not exposed through an
unqualified hard-coded operation.

| Stage | Implemented contract | Verification boundary |
| --- | --- | --- |
| Media sync | Hash-deduplicated upload authorization, missing-byte PUT, finalization, exact remote-image readback, safe unset-title naming and account-scoped journal. | Real approved production images uploaded and read back; an ambiguous finalization recovered by content hash without repeating its POST. |
| Concept sync | One selected-image Element revision per concept, actual remote handle and exact revision retained, existing remote edits detected, character consent required for imported likenesses. Newly generated concept outputs schedule sync. | Real opening cast/location/prop Elements and revisions confirmed in the current account; every new binding still requires readback. |
| Request inputs | References, first frames and timed keyframes are checked locally, synchronized, rechecked remotely and attached as actual asset IDs. Image Elements retain exact revision lineage; Omni uses explicit media aliases. | Actual FLUX 3.1 Image and FLUX 3 video requests accepted, downloaded and visually sampled. The AU01/AU02 opening uses verified timed assets; sampled output confirms the pinned boundary and intended hard cuts. Each new result still needs actual review. |
| Direct cast in video | Required concept/graph images cannot be silently dropped by Full/Max. FLUX 3.1 Omni preserves them directly, including the selected per-shot variants. | All fourteen selected V2 videos have anchor/keyframe conditioning but zero direct cast images; those outputs remain intact. The new QHD storm pilot's server-stored request contains both original cast images, deck and scene image, matching review exactly. |
| FLUX 3.1 resolution | Current capability-gated Omni requests support HD, FHD, QHD and UHD, including appearance refs. The current account resolves to Fast. | One 10-second QHD pilot delivered 2560 x 1440, 241 frames at 24 fps with native 44.1 kHz mono audio; full decode passes. Video motion/identity/listening QA is still pending. Requested size does not prove internal synthesis resolution. |
| Character Sheet | One reviewed local image and exact current-account library binding, strict options, current pricing/capability, frozen task/tool envelope without model, shared one-POST/recovery and image publication paths. | Current page emitter/schema, offline lifecycle and actual native-owner MCP checks pass. A real live front/back/Fast preflight is ready with verified Klaus source bytes; no paid sheet has been submitted. |
| Account guard | Actual generation authentication matches the account whose references passed preflight; sealed-session refresh uses the qualified middleware GET and SDK lock. | Real expired-access recovery succeeded without a browser launch or debugging approval. No credentials logged. |
| Limits | Eight concept Elements, ten total image references, eight Omni references, provider image/request size limits, model-specific modes and resolutions. | Checked before sync/review and again in transport. |
| Submission | Durable request/attempt before the single POST, read-only unknown-submission recovery and automatic output download. | Existing user generation history is preserved; ambiguous writes are never blindly repeated. |
| Provider failures | Moderated requests remain terminal failed and retain the provider state/status with an explicit moderation message, including the original generic error. | Both AU12 Full/Max failures were read back as `Request Moderated`; running-app MCP recovery displays that diagnosis. A quote is not evidence of account debit. |

Study evidence and exact request/source receipts are under
`media/storycraft/bfl-concepts-20261204/`.
Actual Images autocomplete capture shows the media-thumbnail grid and Upload /
Browse assets. Versioned Element behavior is source-qualified; the live Element
library was empty at study time. Current production receipts are under
`media/storycraft/trailer-v2-20261205/`, with authentication/readback evidence under
`media/storycraft/bfl-auth-20261205/` and `media/storycraft/bfl-readback-20261205/`.
Production uses the authenticated sealed API session; everyday Chrome debugging
is not a prerequisite.

## Remaining production work

| Priority | Gap | Completion condition |
| --- | --- | --- |
| P0 | Suno connection | Real attempt and track IDs, generation, polling, downloads and per-shot ownership; no shared latest-attempt mix-up. |
| P1 | Thor/Easel deployment | Qualify the current remote service's model/reference and job-ID contracts; preserve its existing authenticated browser/daemon setup. Metered media transfers still require approval. |
| P1 | Continuation and editing | Full video-to-video motion continuation, explicit final frames and graphical timed-frame authoring. |
| P1 | General FilmCraft exchange | Reusable in-app handoff and alternate-take management beyond the verified Klaus v2 driver. |
| P1 | BFL library import | Browse existing remote Elements/media inside Storycraft and explicitly adopt their selected variants into a local concept. |
| P1 | Broader UI fidelity | Finish production settings/hover/switch details, richer graph node bodies and accessible keyboard equivalents against current screenshots. |
| P1 | Media/take review | Compare alternatives, preview standalone audio, cache bounded thumbnails and expose scene exports in the GUI. |
| P2 | Export compression | Avoid the current per-clip and final assembly double encode while retaining exact trims, still inserts and native audio. |
| P1 | Shared command transactions | Undo text/storyboard/reference changes without reverting accepted jobs or concurrent background results. |

## Constraints

Keep one owner for the live SQLite document. Preserve authored prompts, completed
jobs, downloaded assets and exact generation provenance. A named appearance
reference is different from a pinned first frame. Keep media in the project
repository. Do not copy credentials or signed URLs into artifacts. Current
FilmCraft integration must inspect its live active project before editing.

Native QA uses a separate workspace and display with remote writes disabled.
Tests, screenshots, exact frame extraction and read-only provider discovery
prove their listed implementation boundaries. Real production receipts establish
upload/request acceptance; actual rendered-media review establishes visual
quality separately.
