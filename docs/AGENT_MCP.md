# Storycraft Agent and MCP

## Choose the connection

The desktop **Agent** uses the provider configured in **Settings > Agent**. Open a shot to get its discussion and scoped context. The desktop Agent receives the same [production techniques](../.agents/skills/storycraft/references/production.md) as external agents. Its current Codex and Responses modes draft and discuss text. In **External MCP** mode, use the Storycraft MCP connection from your own agent to inspect and edit the live project.

External agents can load the [Storycraft skill](../.agents/skills/storycraft/SKILL.md) or read the same techniques with `storycraft_agent_reference`. Pass `topic: "workflows"` to retrieve this longer guide when needed. The private bridge forwards project commands to the open native document. See [connection and workspace selection](OPERATIONS.md#mcp-and-automation). Read the actual tool schema before a write. Examples below use dotted command names. Typed MCP tool names replace periods with underscores and add `storycraft_`.

## Edit and combine concepts

1. Find the concept with `concepts.list`, using `project_id` and a short search such as `cog`. Read `concepts.graph` when you need its generators and edges. Resolve by exact handle and concept ID where titles overlap.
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

Use focused queries before `projects.get` or `workspace.get`. Share stable IDs, model names, prompt deltas, and status instead of entire projects or transcripts. Reuse a verified input asset or cached status when current. Poll one batch or preparation status and respect its next refresh interval.

## Connect the desktop Agent to MCP

The external bridge and desktop Agent are separate execution paths in this build. The integration target is a shared Agent session reachable from desktop chat and from MCP, with the existing Storycraft and connected Studio tools available to it. Discover tool schemas on demand, keep tool results scoped to the current task, and use the existing preparation, authorization, recovery, and import contracts. A round-trip test should send a message through MCP, create or inspect a concept in the native document, and observe the same result in the desktop transcript.
