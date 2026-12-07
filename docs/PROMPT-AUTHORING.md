# Prompt authoring

Read the [model-specific FLUX 3 guide](https://github.com/venetanji/creative-skills/blob/fc7b55667c74d0844373dd5d08d8b0337e1d97a1/comfyui/references/flux3-prompt-guide.md)
before writing image/video prompts or changing prompt-building code. Check the
connected model's schema for its actual inputs. Legacy Flux2/LTX advice does
not define FLUX 3.1 defaults.

Describe a visible action or exchange, the setting and the sound that matter.
Start concise; add detail after reviewing a specific failure. Keep a short
clip's beats achievable and leave time for complete spoken lines. Put framing
and camera movement in the camera field rather than repeating them in the
action. Instructions to the operator, acceptance criteria and API mechanics
belong in notes, not in the generated scene.

For example:

> At the wet rail, @gese braces against the rolling deck and calls to @klaus.
> Dialogue voices and timing from @dialogue. Wind and snapping rigging surround
> their projected speech; no music.

Camera:

> Chest-up shot/reverse-shot, changing angle between lines.

Attach the actual selected media. Reference aliases and concise role mappings
help identify those inputs; extra prose never substitutes for an image or audio
attachment. Required sheets, hashes, roles, variants and input order survive
prompt cleanup. Image edits can legitimately say "Use image 1 for the layout"
or "Keep the coat from image 2". Do not enforce a word blacklist or a fixed
length limit. Exact dialogue and short sound exclusions remain valid direction.

The input compiler adds brief concept-to-image role mappings. Concept
descriptions stay in the frozen concept snapshot; they are identity/production
metadata and are not automatically appended to a shot. Similarly, a connected
generator/output supplies its selected media, not the prompt that made that
media. Intentional upstream Prompt, Style and References directions still
contribute. Put a detail that must reach the provider in the authored shot or
an explicit direction stage, then inspect the effective prompt before submission.

Camera and typed reference handling remain separate. Compilation never drops
a required reference to satisfy a model limit or a first-frame conflict. An
audio reference must keep its true audio kind. Narration and character speech
need distinct editorial intervals; check generated speech and lip sync by
listening and watching, not just by inspecting request acceptance.

New prose affects new preparations only. Accepted requests, receipts, selected
takes and frozen effective prompts retain their original provenance. Updating
a draft is not authorization to submit, reroll or resume a paused batch.
