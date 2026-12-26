# Storycraft

Storycraft is a local-first desktop workspace for planning films, developing shots, comparing takes and editing a cut. Keep characters, locations and reference media with the project; use Studio or ElevenLabs when you want to generate new material.

[Download Storycraft RC3](https://github.com/venetanji/storycraft/releases/tag/0.0.1-rc3) · [Desktop requirements](docs/DESKTOP_PREVIEWS.md) · [Illustrated workspace guide](docs/WORKSPACE-GUIDE.md) · [Documentation site](https://venetanji.github.io/storycraft/)

[![Storycraft’s Production board with numbered scenes and lettered shots in the Harbor Study demo](docs/images/production.webp)](docs/WORKSPACE-GUIDE.md#production)

## Quick start

1. **Install.** Download the archive for Linux x64, Apple silicon or Windows x64. Extract it, keep `resources` next to the executable, and follow the [requirements for your OS](docs/DESKTOP_PREVIEWS.md). You can plan, import and edit locally without signing in.
2. **Open a project.** Use the project menu at top left → **New project**, or choose **Settings → General → Import project JSON** to open an existing project. Project JSON describes the edit; keep any linked media available separately.
3. **Build a scene.** Open **Production → List**, choose **Add scene**, then **Add to scene → Shot**. Bring images, clips or audio in through **Library → Import media**. To turn a Library image or clip into a storyboard entry, open its **… → Add to storyboard** menu.
4. **Make a cut.** Open **Sequencer** to preview the picture, arrange shots and place **Voice** or **SFX**. Use **FilmCraft export** for an editable handoff with those audio tracks. **Export MP4** includes the audio already embedded in the selected picture takes, not the added tracks.

## Workspace tabs

| Tab | Where to start |
| --- | --- |
| [Production](docs/WORKSPACE-GUIDE.md#production) | Use **List** for scenes and shots; use **Graph** for a linked production canvas. Open a shot to inspect prompts and takes. |
| [Sequencer](docs/WORKSPACE-GUIDE.md#sequencer) | Arrange and trim picture, add black gaps, place audio and export the current cut. |
| [Concepts](docs/WORKSPACE-GUIDE.md#concepts) | Build the story’s reference library in **List** or explore relationships in **Graph**. Type `@` in a shot prompt to pick a concept. |
| [Library](docs/WORKSPACE-GUIDE.md#library) | Import and preview assets, find originals and check generation activity. |
| [Settings](docs/WORKSPACE-GUIDE.md#settings) | Use **General** for the project, generation and UI scale, or **Agent** for your chat controller and Studio connection. |

The two icons at the right of Production switch the same drawer between **Agent** and **Inspector**. **Regenerate…** opens the inspector; **Generate new take** is the distinct submission action. [See the shot workflow and screenshots](docs/WORKSPACE-GUIDE.md#inspect-and-generate-a-take).

## See a production

[**Klaus**](https://github.com/venetanji/klaus-storycraft) uses Storycraft for shot development and FilmCraft for the final cut, titles and mix. Start with the [selected-cut guide](https://github.com/venetanji/klaus-storycraft/tree/main/selected-cut) if you want to open its project. The project can load offline; playing linked footage requires the media.

## MCP and automation

- [Agent chat](docs/AGENT_CHAT.md): configure embedded Codex chat, a trusted Responses API endpoint, or an external MCP agent. Review the shot context before sending it.
- [Studio MCP](docs/STUDIO-MCP.md): configure image and video generation through an authenticated Studio connection. The read-only model catalog in **Settings → Agent** does not grant generation access. Windows source builds use a private local named pipe. See [Windows setup](docs/DESKTOP_PREVIEWS.md).
- [Production through Storycraft MCP](docs/MCP-WORKFLOW.md) and [batch generation](docs/BATCH-GENERATION.md): inspect exact references, review and submit bounded batches, and recover saved operations instead of resubmitting them.
- [Prompt authoring](docs/PROMPT-AUTHORING.md): read this before preparing production prompts or changing their compilation.

## Build from source

On Linux, install Rust with Cargo, Node.js 22.13+, Python 3.11+, FFmpeg/ffprobe with libx264, and libmpv with development headers and pkg-config metadata. See [Desktop requirements](docs/DESKTOP_PREVIEWS.md) for other platforms.

```sh
git clone https://github.com/venetanji/storycraft.git
cd storycraft
npm ci --ignore-scripts
cargo build --locked
./target/debug/storycraft
```

With the target workspace closed, check or import a project from the terminal:

```sh
./target/debug/storycraft --check-project /path/to/project.storycraft.json
./target/debug/storycraft --import-project /path/to/project.storycraft.json
```

Use a separate `STORYCRAFT_DATA_DIR` and `STORYCRAFT_OFFLINE_QA=1` for offline verification.

```sh
cargo test --locked
npm test
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
```

[Maintain the docs site](docs/DOCUMENTATION.md) · [Operations](docs/OPERATIONS.md) · [Feature coverage](docs/FUNCTIONALITY.md) · [Portability](docs/PORTABILITY.md) · [License](LICENSE.md) · [Third-party notices](docs/THIRD_PARTY_NOTICES.md)
