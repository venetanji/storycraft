# Editing in Sequencer

Open **Sequencer** from the rail or from a scene. **V1 Picture**, **Voice** and
**SFX** share a 24 fps ruler. Click or drag the ruler to seek. Selecting a clip
opens its controls and leaves the playhead where it is. Scroll horizontally to
reach later clips.

- Drag a picture clip to an insertion line, or use **Move earlier / Move later**.
  Picture ripples within the visible cut and audio stays at its saved frame.
- **Add black gap** inserts one second at the picture boundary nearest the
  playhead. If two boundaries are equally close, the earlier one wins. Drag
  the gap to move it, drag its right handle to resize it, or enter its exact
  frame count. A gap has no source file and appears only in the Sequencer.
- For video, set source-frame In and exclusive Out, then **Apply trim**.
  **Split at playhead** creates two retained ranges on the original video.
  Without source probe metadata, trim controls use the known source range.
- **Add Voice** and **Add SFX** pick a managed WAV, MP3 or FLAC take and place it
  at the playhead, or drag a take from either menu onto a lane. Drag a placed
  clip horizontally to a frame or nearby picture cut.
  For precise edits, enter its start frame and length in the clip controls.
  Overlapping clips get separate rows within their lane. If picture is shortened,
  placements keep their positions and playback stops at picture end.
- **Cut history** undoes and redoes picture, gap, trim and audio edits. Structural
  cut changes clear older Canvas undo snapshots. Undo also checks for later
  edits and generation receipts before removing a split tail.

Voice and SFX placements save with the project. A scene and the **All scenes**
view of a collection have separate audio edits, each counted from frame zero.
Use **All scenes** to place audio for the full collection edit. Creating a take in
Concepts or referencing it for generation leaves the timeline unchanged.

Playback uses the saved Voice and SFX clips, including across black gaps.
Paused scrubbing is silent. The preview plays up to eight overlapping
placements at a time. A Voice placement suppresses the embedded source sound on
each overlapping picture clip, following the FilmCraft export convention. An
SFX placement leaves source sound active. The viewer mute applies to the full
preview.

**Export MP4** uses the local assembler and the audio embedded in the selected
picture takes. Use FilmCraft export for the Voice and SFX lane placements.
**Export edit list (JSON)** remains available for the picture edit. A shot
without either a selected video or a still blocks movie export.

## Imported picture gaps

Conform tools can emit an ordered timeline row with `"black_gap": true`, a
positive duration (at least one output frame), and no source references or
generation inputs. Storycraft recognizes the old assetless null-source spans
in the known Klaus FilmCraft conform on open/import. It does not reinterpret
attached black media, dark footage, or generic unrendered shots as gaps. FilmCraft
remains the master for the original compositing and layered audio mix.

An MP4 cut with a gap uses H.264 picture and lossless ALAC audio so that no AAC
packet padding changes the verified audio length at arbitrary frame boundaries.
The desktop viewer plays that format; browser compatibility can vary. Existing
exports without gaps keep their AAC audio.

## Editable FilmCraft export

In **Sequencer → FilmCraft export**, choose **Export to FilmCraft…** and select
a parent folder. Open the new `Storycraft.otio` in FilmCraft and keep its
`media/` folder beside it. The package includes the visible picture edit,
source trims, black gaps and saved Voice and SFX placements for the current
scope. Audio can span cuts. The handoff trims it at picture end and uses
separate editable tracks for overlaps. It checks the revision of each
managed take it copies.

For shots overlapped by an explicitly placed Voice clip, the export copies the
first embedded soundtrack to a muted, editable track. Elsewhere that soundtrack
plays on the ordinary source audio track.

The export uses a 24 fps cut and requires FFmpeg and ffprobe. A short picture
source is followed by black for the remainder of its slot. The original video
is bundled alongside any extracted soundtrack. OTIO carries the picture and
audio edit. Scene locator graphics, grading, compositing and mixer automation
stay with their original projects.

The synthetic fixture exercises the importer at
[FilmCraft commit 121dac2](https://github.com/storytold/filmcraft/commit/121dac26d0e09b823260fea4cfd5136353d53688).
To reproduce the import, copy `tests/fixtures/filmcraft_otio_check.rs` into
`crates/interchange/examples/` of that FilmCraft checkout. Build it with
`cargo build --locked -p filmcraft-interchange --example storycraft_otio_check`.
In Storycraft, set `STORYCRAFT_OTIO_FIXTURE_CHECKER` to that executable's
absolute path and run `cargo test --locked file_task_exports_portable_edit`.

## Dialogue replacement

Import a local audio file or have an agent import an audio result via the existing
media API. Select a picture clip and pick the alternate. **Render dialogue audition**
renders just that clip, starting the replacement at the retained picture's first
frame and trimming or padding it to the picture. Review it with **Audition in
viewer**. **Accept as new take** selects the rendered clip, preserving the original
take in the shot's history and leaving adjacent shots unchanged. Longer alternates
are cut at the shot boundary. This version replaces the entire clip's audio; it
does not separate dialogue from an ambience already mixed into the original.

The audition is a local render, not a paid generation. The replacement audio
asset remains in the media library. Accepting it makes a new combined take. An
independent music/dialogue mixer, arbitrary regional replacements and a qualified
regeneration provider are follow-up work, not implied by this control.

Timeline placement uses the exporter's per-clip rounding to 24 fps while retaining
exact source-frame ranges. Splitting a source at another frame rate can change
the combined output length by one frame through independent rounding. Source
ranges shorter than one output frame remain subject to the exporter's empty-range
validation. Review these boundaries before final editorial acceptance.

## Agent placement contract

Use `timeline.selection` in the active Sequencer to read the project and shot ID,
selected take, 24 fps timeline range, source seconds, neighboring clips and an
edit revision. After an already imported audio result exists, call
`timeline.stage_dialogue` with `project_id`, `shot_id`, `revision` and
`audio_asset_id`. A stale target fails rather than replacing another clip.
Staging does not edit the project, start a provider request or accept the take.
The operator auditions and accepts in the viewer. Scope or selection changes do
not apply any outstanding candidate.

Offline validation:

```sh
cargo test --locked sequencer_ui::tests
python3 -m unittest discover -s tests -v
```

## Scene locators: place and date

Select a shot and turn on **Scene locator** above the clip tools. Give the scene
a **Place** (e.g. *Åsle*) and optionally a **Date** (e.g. *1389* or *Winter
1393–94*). Every shot in the scene shares these settings. Old projects start
with locators off; a blank place hides the card. Flashbacks can use their own
scene IDs and date text, independent of the order they appear in the cut.

The lower-left card uses ivory text, an oxblood rule and a dark backing. It
appears for the first three seconds of each consecutive scene run in the
current cut, carrying across short shots without restarting. Re-entering the
scene after another scene shows the card again. Trims, reordering and scene
filters recompute when it appears. Scrub to the scene entry to check it.

**Export MP4** composites the card into the new movie with FFmpeg's `drawtext`
filter; existing media and dialogue-audition renders are untouched. Preview
and export share placement, timing and colors; exact typefaces depend on the
native viewer and FFmpeg's installed fonts. The export's `.timeline.json`
sidecar carries the per-clip `scene_locator` text, entry offset and shown
frame count for recreating a card in Filmcraft or Effectcraft. The
full-screen Broken Seal wordmark remains a separate title asset.
