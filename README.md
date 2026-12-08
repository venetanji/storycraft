# Storycraft

Prompt authors and compiler contributors must read the
[prompt authoring guide](docs/PROMPT-AUTHORING.md) before preparing new shots.

Storycraft is a native Linux workspace for developing a film shot by shot. Authors connect characters and locations to shots, prepare FLUX requests, compare takes and trim a picture sequence. An external agent runs generation through the authenticated BFL Studio MCP.

[Discuss shots with Codex or an external agent](docs/AGENT_CHAT.md). For the shared Storycraft skill and production workflows, see [Agent and MCP](docs/AGENT_MCP.md).

[Download Storycraft RC3](https://github.com/venetanji/storycraft/releases/tag/0.0.1-rc3) for Linux x64, Apple silicon or Windows x64. [Desktop requirements](docs/DESKTOP_PREVIEWS.md)

## See a production

*Klaus Störtebeker* used Storycraft for shot development and FilmCraft for the final cut, titles and sound mix. The production repository contains the prompts, reference roles and a way to refresh the Storycraft picture sequence after a FilmCraft edit. [Explore the Klaus project](https://github.com/venetanji/klaus-storycraft)

## Install and start

Install Rust with Cargo, Node.js 22.13 or newer, Python 3.11 or newer, FFmpeg and ffprobe with libx264, and libmpv with development headers and pkg-config metadata. Run the native app on an X11 or Wayland desktop.

```sh
git clone https://github.com/venetanji/storycraft.git
cd storycraft
npm ci --ignore-scripts
cargo build --locked
export PATH="$PWD/target/debug:$PATH"
storycraft
```

In **Settings → Import project JSON**, choose a Storycraft project. To import from a terminal with the workspace closed, run the following commands from the app checkout. Substitute the path to your copy of the Klaus project.

```sh
storycraft --check-project /path/to/klaus-storycraft/selected-cut/Klaus-selected.storycraft.json
storycraft --import-project /path/to/klaus-storycraft/selected-cut/Klaus-selected.storycraft.json
storycraft
```

The prompt project opens offline. For linked moving footage or the picture sequence from the latest cut, follow the [selected-cut guide](https://github.com/venetanji/klaus-storycraft/tree/main/selected-cut).

## MCP and automation

[Batch generation through MCP](docs/BATCH-GENERATION.md) quotes and submits up
to eight independent Canvas shots concurrently, with durable receipts and one
combined status call that respects backoff.

Storycraft owns the local document. Selecting **Generate** queues a reviewed request for an external agent. The agent checks the frozen references, binds them to Studio Library assets, submits the job through BFL Studio MCP and returns the result to the shot. The provider operation ID identifies the same job across recovery and restart. [Studio MCP setup and lifecycle](docs/STUDIO-MCP.md)

## Documentation

- [Production workspace](docs/PRODUCTION-WORKSPACE.md) for the storyboard, generation gallery and inspector.
- [Sequencer](docs/SEQUENCER.md) for shot order, trims, dialogue and local MP4 export.
- [Working in Storycraft](docs/OPERATIONS.md) for take selection, import limits, workspace sockets and local MCP commands.
- [Feature coverage](docs/FUNCTIONALITY.md) and [portability](docs/PORTABILITY.md) for implementation boundaries.
- [RC1 review](docs/RC1-REVIEW.md) for the historical release checklist.

## Development

```sh
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
cargo fmt --check
npm test
```

Use a separate workspace with `STORYCRAFT_OFFLINE_QA=1` for offline checks. See [license status](LICENSE.md) and [third-party notices](docs/THIRD_PARTY_NOTICES.md).
