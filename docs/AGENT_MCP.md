# Storycraft Agent and MCP

## Choose the connection

The desktop **Agent** uses the provider configured in **Settings > Agent**. Open a shot to get its discussion and scoped context. The desktop Agent receives the same [production techniques](https://github.com/venetanji/storycraft/blob/main/.agents/skills/storycraft/references/production.md) as external agents. With the private bridge open, Responses API mode can discover and execute Storycraft tools. In **External MCP** mode, your other agent calls the live project tools directly.

External agents can load the [Storycraft skill](https://github.com/venetanji/storycraft/blob/main/.agents/skills/storycraft/SKILL.md) or read the same techniques with `storycraft_agent_reference`. Pass `topic: "workflows"` to retrieve this longer guide when needed. The private bridge forwards project commands to the open native document. See [connection and workspace selection](OPERATIONS.md#mcp-and-automation). Read the actual tool schema before a write. Examples below use dotted command names. Typed MCP tool names replace periods with underscores and add `storycraft_`.

## Edit and combine concepts

1. Find the concept with `concepts.list`, using `project_id` and a title or handle such as `@cog_full_crew`. To show it in Storycraft, use `ui.navigate` with `page: "story_canvas"` and the exact `concept_id`. Set `preview_selected_image: true` to open the selected original in the media viewer. Read `concepts.graph` when you need its generators and edges.
2. To attach an existing image, use `concepts.update` with the complete intended list of variants, preserving the primary and existing selected variant. Use `variants.select` to change the default or choose a per-shot override. In the desktop UI, select the concept and use **Add variant**.
3. To combine concepts, create a new concept with a **Simple** workflow and an authored generator prompt. Link the original concept outputs to its generator with `nodes.connect`; each input contributes its selected image. In the desktop UI, **Combine concepts** opens the new generator with the selected sources connected.
4. A concept without an image is a draft. Generate or attach its image, verify the selected variant, then bind the exact asset to a shot with `concepts.bind`. A mention such as `@cog_full_crew` does not attach media on its own.

For a crewed cog, preserve hull and rigging, put crew at the bow, amidships, and stern, and give them readable jobs or poses. Review the whole-ship image before using it in a wide action shot. Use a shot-specific override if you want to keep the empty or lightly crewed vessel as a default reference elsewhere.

## Prepare, submit, and review

- `generation.prepare` freezes one prompt and its exact inputs. Inspect `generation.status` for the effective prompt, model, mode, references, and selection. `generation.submit` confirms the preparation and queues Studio work for the connected MCP worker. Follow [the Studio bridge](STUDIO-MCP.md) when binding Library assets, polling, or importing the result.
- For independent nodes already on a Studio canvas, use `canvas.quote_batch`, `canvas.run_batch`, and `canvas.batch_status`. Batch compatible targets under the existing quote and concurrency contract. For sequential shot dependencies, use the scene render flow or wait for each required reference before preparing its dependent shot.
- Reuse the exact operation ID after a timeout or ambiguous result. Recover status or receipts before considering a new run. A prepared, accepted, completed, imported, and selected take are different outcomes.
- Run provider-facing tools with the authorization required by the request and current tool contract. A request to draft a prompt or create a concept does not submit generation.

## Keep tool traffic small

For explicitly requested ElevenLabs audio, use `audio.connection` to check the
key held by the open Storycraft app. Submit one `audio.generate` with the target
concept and a stable operation ID. Check that ID with `audio.status`. Completed
takes include the local asset ID and `@` alias. Use a verified Studio Library
asset before attaching the take on a Studio canvas.

Use `canvas.inspect` for up to eight nodes and their deduplicated references, with exact inline previews when needed. Review up to 30 full edits with `canvas.preview_edits`, then apply that exact proposal with `canvas.apply_edits`; the native cache updates without a full board read. Use `canvas.select_outputs` to verify and select up to eight completed takes together. See [the bulk workflow](MCP-WORKFLOW.md) for revision, selection and recovery contracts. Keep these operations inside Storycraft MCP.

Use focused queries before `projects.get` or `workspace.get`. Share stable IDs, model names, prompt deltas, and status instead of entire projects or transcripts. Reuse a verified input asset or cached status when current. Poll one batch or preparation status and respect its next refresh interval.

## Connect the desktop Agent to MCP

With Responses API selected, ask the desktop Agent to perform work on the pinned shot or concept. The Agent discovers relevant schemas as it needs them, and calls the same private MCP tools available to external clients. A confirmed generation submitted from the desktop Agent uses the native Studio worker and its existing recovery and import flow. If `generation.status` reports `studio_sign_in_required`, click **Sign in to Studio** in the Agent and approve access in the browser. Storycraft continues the same saved request and imports its output.

External MCP clients can talk to the same Agent with `storycraft_agent_send`. Supply the project ID, shot ID, message, and a stable operation ID. Poll `storycraft_agent_status` with that operation ID for the reply and state. The reply is saved in the shot's discussion. Reusing the operation ID for the same message returns its current status. It does not send the message twice. If the app stopped mid-turn, inspect any tool receipts before starting a new turn.
