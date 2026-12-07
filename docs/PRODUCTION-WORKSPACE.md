# Production workspace review

This pass borrows the reference's hierarchy, not its branding or feature list.
Production keeps a shot list, content area and inspector; the separate
session-based Generator is unchanged.

- **Generate**: scene-grouped shot list with name search, the existing central output
  gallery and Image/Video filters, and the generation inspector. Only the settings
  scroll; the generation action and short readiness message stay below the form.
- **Storyboard** opens with the outline closed. The inspector keeps the editable
  shot name, duration and linked concepts together. Expand **Video prompt** to
  edit the prompt or **Media details** to inspect takes and anchors.
  **Open generations** opens the same shot. Use **Browse shots** or the adjacent
  arrows to navigate, and **Open sequencer** to preview the scene.
- Collapse or reopen the shot or canvas list from the left rail. The right rail’s
  **Agent** and **Inspector** icons switch the same panel; selecting the active
  icon closes it. At smaller widths the right panel overlays the workspace. Breadcrumbs lose detail as width
  shrinks rather than pushing the controls out of view.

## Review in the native app

In an offline QA workspace, open the Klaus project without attaching or generating
anything. Check a wide window, a short desktop window, and a compact window:

1. Move from Storyboard to Generate with a selected shot. Verify title, scene and
   duration agree and the correct Image/Video prompts appear. Scan a long shot
   title; the toolbar should still fit.
2. Open the outline, find a shot by name and then clear the search. Confirm merely
   searching does not alter the timeline, matching empty scenes remain visible,
   and switching projects through the header, import or MCP clears the query.
3. In Generate, switch filters with an empty shot and with existing takes. Preview
   a take without changing the shot selection or trims. Scroll the right form and
   confirm the Generate button and review gating remain visible.
4. Toggle the compact inspector, return to the workspace, and preview a scene in
   Sequencer. Check keyboard focus and the Back button. No provider call is needed.

## Follow-ups, not controls in this pass

Live UI parity still needs a native visual review. The reference's timeline tools,
its standalone audio generation, and full script-ingestion workflow are not
implemented by these layout changes. Continue using the existing Sequencer and
provider setup rather than exposing placeholders. Large retimed takes can exceed
the MCP import cap: reuse the asynchronous native media-import path in future work,
with explicit file limits and replay behavior, instead of only raising that cap.

## Navigation and settings

The same icon rail leads to Production, Sequencer, Concepts and Library.
On narrow windows, the icons retain their tooltips and keyboard focus.
Settings keeps the current workspace open behind it. **General** holds project,
generation, and local preferences; **Agent** holds the chat controller and
connections. A chat setup shortcut opens the Agent tab. Close Settings or press
**Escape** to return to the workspace. Forms follow
the FigCraft layout: aligned labels and fields, a 12-point text inset, and
42-point single-line controls. At narrow widths, the columns stack.
**Settings → Local data → Reduce motion** disables the drawer reveal and uses a
static indicator for pending takes. The preference stays local to this workspace.

Sequencer preloads up to two upcoming video takes at their trim-in while the
current cut plays. A missing take does not stop the transport. The first clip
after a cold open or jump can still wait for the decoder; no source media is
rewritten.

The shot workspace shows the viewer before the take strip and reserves room
for the take controls below it. Selecting a thumbnail only previews the take;
**Use in cut** remains the separate editing action. With no media, the empty
message sits next to the Generate action. Pending requests have their own tiles.
A Studio request waits for its agent until a receipt reports a queue or generation
state. Imported candidates are available to preview, and failed or cancelled
requests show their outcome in the strip.

## Asset Library preview

**Generation activity** shows separate counts for pending work and items that
need attention. Expand it to see running or queued jobs, including active
ElevenLabs audio takes, and **Details** for the existing recovery actions.
Only work in progress animates, and Reduce motion keeps its indicator static.
An unavailable connection or failed download does not count as pending.
Completed and cancelled requests are kept in **Completed history**; finished
media is still in the Library grid.


Storycraft uses existing video posters when available. Otherwise FFmpeg extracts
and caches a frame in the background when a video card or preview first comes into
view, including for older imports. The cache is local and never changes the source.
Click a video's poster to play it inside the card. The viewer has play/pause,
scrub and mute controls; only one Library video plays at a time. Scrolling the
viewer away pauses it. The **Asset actions** menu holds **Add to storyboard**,
**Export original**, and **Open original** without crowding the card.

Storyboard cards put the selected video take first, using the anchor as a poster
if no video thumbnail exists. Click the frame to preview the take in its card
and open Inspector without entering Generations or changing the cut. Click the shot title to open
the shot. Shots without a selected video show the anchor or an empty frame.
Scenes are numbered within their collection; shots are lettered within each
scene, excluding intentional black gaps. Searching only hides rows, so the
visible letters do not change. Names in the outline and shot cards align left.


## Scene picture, audio, and references

Use **Add to scene** to add a numbered scene’s lettered picture shot, place or
generate an audio cue, or attach an untimed reference. **Generate audio** opens
**Audio** alongside **Image** and **Video** in the shot/scene Inspector. Set
the session-only ElevenLabs key in **Settings → General → Generation**.
Type a title or `@handle` to tag a concept (or create a scene audio concept),
then generate and audition a take. **Place cue** explicitly adds it as Voice or
SFX at scene start. Takes remain in the Concept/Library for reuse, including
as typed audio references. Move, trim or overlap cues in Sequencer. Attaching a scene
reference never changes the cut or automatically sends the asset to a provider.

The left shot list’s **Shot actions** menu removes a named shot from its scene.
The selected image take’s **Image actions** menu detaches it from that shot;
**Cue actions** removes the selected timeline placement, even when a cue spans
two shots. None of these actions delete a Library asset or a generation receipt.
