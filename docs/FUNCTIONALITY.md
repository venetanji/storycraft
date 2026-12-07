# Storycraft functionality map

Updated 6 December 2026. Status distinguishes local behavior, the current Studio
MCP handoff and remaining production integration. Earlier trailer-v2 concept,
anchor and video generation, the three-minute export and the separate live
FilmCraft handoff completed through the native MCP owner and its former provider
transport. Those preserved receipts do not qualify new paid MCP generation.

## Working locally

Saved video shots also carry a separate optional Camera direction (500
characters). Storyboard details, Video settings, the request-only Regenerate
drawer and typed MCP expose it. Native generation freezes it into the effective
prompt; Studio Canvas export preserves its separate camera field. See
[camera direction](STUDIO-MCP.md#camera-direction) for reference and mode rules.

| Area | Available behavior | Remaining limit |
| --- | --- | --- |
| Desktop | Storycraft name, native application ID and Omarchy launcher. The launcher builds the latest local source, refuses stale fallback and prevents a second workspace owner. | Existing instances need a normal restart to load changes. |
| Workspace | SQLite projects, scenes, shots, prompts, assets, jobs, graph structure and JSON import/export. Process-wide owner lock protects direct launches and CLI imports. | One live document owner; no network collaboration service. |
| Agent control | Official SDK MCP tools connect through a private socket to the running GUI owner. Project cloning, concepts/categories/graphs, reference import, variants, scenes/shots, prepare/review/submit/status/discard, serial scene sequencing, source trims and native-audio timeline export are available. Stable operation IDs reconcile document commands and generation receipts. A persistent relay can keep the local owner connection available. | Generate queues `awaiting_agent` work for a connected external MCP agent. The local relay/SDK does not install an unattended provider worker. Broader collaborative undo and remote deployment remain pending. |
| Design library | Editable Characters, Props, Locations, Styles and Moods defaults; custom categories, rename, search and concept thumbnails. | Categories are local; BFL exposes its own character/product/style roles. |
| Concept production | List and Graph open the same concept editor on the right. Its Generation workflow section edits stages, inputs and output generators. Blank, simple generator, character-sheet and saved category workflows; references/style/text inputs, generators and concept output. Character Sheet composition and its layout, Fast/Quality, optional instructions and headless body views persist per stage and remain editable through MCP. | The observed Studio MCP tools do not advertise Character Sheet generation; it reports unsupported while preserving existing workflows/options. Complete keyboard port navigation remains pending. |
| Graph | Ordered image/text inputs, visible wires/ports, semantic concept-to-shot bindings, disconnect, fit/pan/zoom and structural Undo/Redo. Global graph and scoped concept positions remain separate. | No full command transaction history for all text/storyboard edits. |
| Variants | Ordered concept images, selected output, per-shot variant overrides, one concept bound to multiple shots, generated stage takes retained, direct final-stage publication to concept output. | No side-by-side comparison editor or automatic character identity assessment. |
| Saved concept prompts | Review source-category mappings and import image prompts into grouped production graphs, retaining every source ID and version. Repeat import is idempotent and preserves edited generators. Independent source versions are preferred when available; dependent prompts require an actual image. | Historical positional and named references may need an explicit image selection. They are never invented or silently attached by name. |
| Klaus | Original project contains 51 scenes, 93 shots and 334 prompts. Its 136 reusable image prompts group into 96 concepts: 56 characters, 14 props and 26 locations. Existing generation outputs remain separate from this prompt import. | Source ages and costumes remain distinct. No historical image batch is automatically imported. |
| Storyboard | Scenes with multiple shots; collection/scene filters, Image/Video inspector tabs, inline anchor and shot generation, compact video controls, output filters, take thumbnails with separate preview/selection, persistent imported/retimed take history, readiness details, concept chips and exact-variant selection. Settings is a dismissible drawer that blocks background edits. | Shot editing is not a complete film-editing timeline; side-by-side take comparison remains pending. |
| Tags | Highlighted known handles, error styling for unresolved handles, thumbnail autocomplete and explicit image-variant binding. Authored prompt stays intact; the effective image prompt uses actual positional image syntax. | A textual name alone never counts as attached reference media. |
| Generation review | Background media preparation, canonical path containment, local SHA-256 checks, frozen prompts/settings/selected variants and first-frame thumbnail. The external agent supplies exact verified Library mappings; native guards bind them to frozen hashes. Jobs retain the reviewed snapshot and new MCP provenance. | The app cannot establish remote content identity from an arbitrary Library UUID. Agent upload/asset evidence is required; local tests do not prove paid acceptance or generated visual quality. |
| Shot/scene playback | In-app libmpv video/audio with play/pause, restart, seeking, elapsed/total time and mute overlaid inside the image. Controls reveal on hover/focus and stay visible while paused or unavailable. Continuous scene playback uses the whole-cut clock, including still and empty shots; MCP timeline export retains exact source trims and native audio. | Loading gaps remain between files; standalone audio preview is pending. |
| Sequencer | Picture timeline with independent clip selection, reordering, source-frame trims, graph-preserving Split, guarded cut Undo/Redo, exact output-frame agent context, local audio auditions, explicit take acceptance and in-app export preview. | One picture track; structural edits invalidate incompatible Canvas history. Non-24-fps splits can change the total by one frame through per-clip rounding. No independent multitrack audio mixer. |
| FilmCraft delivery | The actual Klaus v2 handoff imports 17 selected sources into a separate live bin and assembles 4,320 frames at 24 fps, preserving source trims, linked native audio, silent title and the original edit. Asset/hash and placement ledgers reconcile ambiguous replies. | The verified handoff driver is project-specific; a general in-app FilmCraft round trip and alternate-take browser remain pending. |
| Continuity | UI and durable asynchronous MCP capture of the previous same-scene shot's last retained frame, source frame/hash provenance, FLUX keyframe video mode, and stale prior take/cut checks. MCP preparation accepts additional timed image keyframes, frozen separately from appearance references and explicitly mapped to Library assets by the agent. | Pinned frames do not establish motion or acting quality. Omni has a separate start-frame field and no advertised end-frame field. Video-to-video continuation and timed-frame authoring inside the graphical inspector remain pending. |
| Responsiveness | Hidden Wayland EGL vsync stall fixed; decoding, frame extraction, probing and hashing run off the GUI thread. Native pickers, file copying and text import/export run in background tasks with captured destinations, atomic file publication, cancellation and supervised failure handling. Studio image/video output import also validates/copies/probes in the background. Shutdown has a bounded wait for blocking workers. Dot-grid spacing is bounded at extreme fit zoom. | All possible alert triggers have not been reproduced. Owner-side document serialization, large image loading and inter-file preview gaps remain separate profiling targets. This does not qualify FilmCraft's reported freeze. |
| Audio default | Suno is selected visibly; unconnected audio generation is disabled. | Suno's real attempt/track lifecycle is not connected. |

## BFL Studio provider

The current route uses the external agent's authenticated MCP connection at
`https://bfl-studio.preview.bfl.ai/mcp`. The client owns OAuth and provider calls;
Storycraft owns the local durable queue and native document. No browser profile,
cookie import, API Anything catalog or shared OAuth token is required. The old
Node HTTP transport and dependency are retired. See [Studio MCP](STUDIO-MCP.md)
for the complete handoff and recovery contract.

**Generate waits for the MCP agent.** Confirmed native work becomes
`awaiting_agent`; an agent must actively bind inputs, generate, record receipts,
download outputs and request local import. Connecting an MCP client or running
the Storycraft relay does not create an unattended worker. Qualification does
not authorize generation or resuming another host's production.

| Stage | Implemented contract | Verification boundary |
| --- | --- | --- |
| Connection | External MCP client owns OAuth and Studio tools. The native app accepts local control operations and sanitized provenance. | Authenticated `list_models` snapshot observed 6 December 2026; no token transfer or browser automation. |
| Reference binding | Local preparation freezes exact asset IDs, SHA-256 values and selected variants. Agent upload/Library verification supplies `{asset_id, sha256, remote_asset_id}` mappings; the native owner checks every required input. | A textual handle or similar Library title cannot establish an image binding. Agent-supplied remote content assertions require authenticated asset/upload evidence. |
| Request inputs | FLUX 3.1 Image uses explicit `images: ["asset:<uuid>"]`. Omni uses named `references` with `asset:<uuid>` sources or a separate `start_frame`. Full/Max retain keyframe-specific omission guards. | Current Studio runtime evidence rejects combining Omni named references with a start frame; preparation/binding block that input plan without dropping required media. Appearance conditioning does not pin a first frame, and no end-frame field is advertised. |
| Direct cast in video | Required concept/graph images remain explicit in Omni, including selected per-shot variants. Keyframe-only Full/Max requests cannot silently drop them. | Local request guards do not prove rendered identity or motion quality. Existing accepted/rejected production takes remain intact. |
| Models and limits | Observed models include `flux-3-1-image`, `flux-3-omni`, `flux-3-video` and `flux-3-max`. Provider maxima are ten image references and eight Omni references; Storycraft conservatively counts Omni's separate start frame within eight attached media. | Local graph validation can impose a smaller bound. Use the current connected schema and bound arguments for model-specific modes/resolutions. |
| Character Sheet | Existing graph/options are preserved and editable. | Not advertised by the observed Studio MCP contract; generation reports unsupported. Historical HTTP capability is not an available MCP tool. |
| Submission and recovery | Confirmed work queues `awaiting_agent`. Native bind returns exact `generate` arguments with stable `operationId` equal to the preparation UUID. Agent records accepted/recovered request and output IDs. | After ambiguity use `recover_generation` with the same provider operation identity, or `get_generation` with a known request ID. Never create a new paid operation to recover an old one. |
| Output import | Agent downloads authorized outputs locally; native `generation.mcp_import` verifies image/video type, expected hash and bytes up to 512 MiB, copies and probes in a background task, then attaches through the owner. | Local permitted media roots only; no arbitrary URLs, signed credentials or raw tool responses. Ordinary MCP `assets.import` retains its separate 32 MiB limit. |
| Provenance and late output | New jobs retain frozen model/input bindings, stable provider operation/request/output IDs and local imported hashes. Native reservations, mutation replay and late-output behavior remain authoritative. | Historical jobs/receipts/media are preserved; a detached target retains late media without changing its selected take. |

The current sanitized capability snapshot is under
`media/storycraft/bfl-studio-mcp-20261206/capabilities.json` in the production
workspace. Historical source/request evidence remains under
`media/storycraft/bfl-concepts-20261204/`,
`media/storycraft/trailer-v2-20261205/`,
`media/storycraft/bfl-auth-20261205/` and
`media/storycraft/bfl-readback-20261205/`. Those earlier uploads, generation
acceptances and authentication checks belong to the retired transport. They
preserve provenance; they do not qualify the new MCP paid generation route.

## Remaining production work

| Priority | Gap | Completion condition |
| --- | --- | --- |
| P0 | Suno connection | Real attempt and track IDs, generation, polling, downloads and per-shot ownership; no shared latest-attempt mix-up. |
| P1 | Studio MCP production qualification | With separate user authorization, process a reviewed image/video through the connected agent, verify exact Library inputs and provider receipts, import its local output and review the actual media. Migration checks do not authorize this generation. |
| P1 | Thor/Easel deployment | Qualify the remote native/MCP or separate Easel model/reference and job-ID contracts without restarting services, migrating workspaces or resuming frozen generation. Metered media transfers still require approval. |
| P1 | Continuation and editing | Full video-to-video motion continuation, explicit final frames and graphical timed-frame authoring. |
| P1 | General FilmCraft exchange | Reusable in-app handoff and alternate-take management beyond the verified Klaus v2 driver. |
| P1 | BFL library import | Browse existing remote Library assets inside Storycraft and explicitly adopt their selected variants into a local concept. |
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
prove their listed implementation boundaries. Historical production receipts
establish acceptance through their recorded transport. New Studio MCP acceptance
requires its own authorized receipts; actual rendered-media review establishes
visual quality separately.
