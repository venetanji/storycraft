# Sequencer: local picture cut and dialogue audition

Open **Sequencer** from the rail or from a scene. Playback stays in the viewer with
transport and frame stepping. The strip selects a clip separately from the playhead:
scrubbing or playing into another shot does not silently change the editing target.

- Drag a picture clip onto another slot, or use **Move earlier / Move later**.
- For a video clip, set source-frame In and exclusive Out, then **Apply trim**.
  **Split at playhead** makes two retained ranges on the original video, with no
  change to the media file. Without source probe metadata, trimming is limited to
  the known range rather than letting you extend into unknown frames.
- Cut **Undo / Redo** restores edits without removing later generation receipts or
  media. Undo refuses to delete a split tail that has since acquired edits or
  provider work. Structural cut changes clear older Canvas Undo/Redo snapshots
  because those snapshots contain the entire graph; current canvas content stays
  intact. Nonstructural trims, reordering and take changes retain canvas history.
- **Export MP4** runs the existing local assembler. Watch the resulting movie in
  the same viewer or save a copy. **Export edit list (JSON)** remains available.
  A shot without either a selected video or a still blocks movie export. A
  **Black gap** is intentional: it has a duration but no media file. It plays as
  black picture with silence and is shown only in the Sequencer. Black gaps
  survive edit-list and project export without changing neighboring trims.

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

In **Sequencer → FilmCraft export**, select a shot then choose **Add an audio
take at the selected shot**. Place the approved Concept take from the library
as **Approved voice** or **Sound effect**. Set its offset relative to the
selected shot. A take can continue across cuts and is trimmed to the end of the
exported cut. Multiple overlapping placements use separate tracks. Placements
are staged for the current Sequencer scope until you leave that scope or close
Storycraft.

Choose **Export to FilmCraft…** and select the parent folder. Open the new
`Storycraft.otio` in FilmCraft, keeping its `media/` folder beside it when
moving the edit. The export carries selected picture, source trims, intentional
black gaps and the exact chosen audio files. Shots overlapped by explicitly
placed approved voice have their first embedded soundtrack copied to a muted
track you can unmute. That soundtrack plays on the ordinary source audio
track elsewhere. Sound effects and generation references alone preserve
the ordinary source audio.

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
