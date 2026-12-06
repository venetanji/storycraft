# Storycraft 0.0.1-rc1 review

This historical checklist applies to the `0.0.1-rc1` tag in both repositories: `venetanji/storycraft`
and `venetanji/klaus-storycraft`. This release combines the Production workspace,
timeline sequencer, persistent Studio authentication recovery and in-frame video
controls. The Klaus repository adds the production handoff, optional faster-cut
audition and provisional storyworld/episode board.

## Build And Offline Checks

Follow the system requirements and `npm ci --ignore-scripts` instructions in the
application README. Check out the tag before installing dependencies or building.

```sh
git checkout 0.0.1-rc1
cargo test --locked
npm test
python3 -m unittest discover -s tests -v
cargo build --locked
```

In the Klaus checkout, run its `docs/rc1-review.md` checks. Point
`STORYCRAFT_CHECKER` at the built native executable to include schema tests.
The desktop launcher is a separate entry point and should not be used as the
schema checker.

Use a separate data directory for review. Import the prompt-only Klaus JSON
through the application or with `--import-project` before starting that isolated
workspace. Keep Unix socket paths shorter than 107 bytes. Set
`STORYCRAFT_OFFLINE_QA=1` to refuse provider writes during a source/UI review.
Keep media and imports under your project media directory; do not copy the live
production SQLite workspace or authenticated browser profile between hosts.

## Review Paths

- Production: switch between Generate and Storyboard; search for an empty scene;
  switch projects with an active query; inspect a shot with long names and many
  concepts. The contextual Board inspector retains its fixed Open Generations
  action and scrollable details.
- Playback: use the video overlay to pause, restart, seek and mute. Drag through
  video, still and empty shots in a scene. Prompt typing must retain its focus.
- Sequencer: select a clip independently of playback, reorder it, trim its source
  range, split it and undo/redo. Check that a split tail retains concept bindings.
  Inspect the exact-frame agent context and export a local cut with native audio.
- Dialogue: import an alternate audio file, stage or select it for the selected
  clip, render a local audition, review it and explicitly accept the new take.
  Original media and neighboring shots must remain available.

The MCP placement surface is documented in `SEQUENCER.md`. Staging an alternate
does not submit a provider request or accept it into the cut.

## Limits

This is a release candidate for review. Audio auditions replace the entire clip
mix rather than separating dialogue from existing ambience. Suno is the visible
default; its generation lifecycle remains unconnected. Provider generation,
fresh-account clean reference roots, arbitrary regional audio edits, FilmCraft
round trips and complete Showcraft interaction parity are not established by
offline tests. The Klaus pacing and storyworld proposals remain unrendered and
do not replace the accepted v2 cut. Thor's completed replica and sealed session
remain on their frozen runtime pins.

Structural cut edits clear incompatible Canvas Undo/Redo snapshots without
changing current canvas content. Cut history is local to the editor session.
Non-24-fps source splits can gain or lose one output frame through the existing
per-clip rounding policy; sub-output-frame ranges can fail export validation.
