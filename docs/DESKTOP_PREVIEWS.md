# Run a Storycraft desktop build

For RC3, download the archive for your platform from [GitHub Releases](https://github.com/venetanji/storycraft/releases/tag/0.0.1-rc3). Extract it and keep the resources beside the executable. On Linux or macOS, the optional local MCP adapter ships in `resources/scripts`. With Node.js 22.13 or newer, run `npm ci --ignore-scripts` inside `resources` and point your MCP client at `node /absolute/path/to/resources/scripts/storycraft-mcp.mjs` while the editor is open.

For a CI preview, in **Actions → Desktop previews**, open the run for your commit and download its artifact. Unzip the GitHub download, extract the archive inside it, and keep the resources beside the executable. These are unsigned development builds, not releases, installers or self-contained distributions.

| Preview | Requirements | Start |
| --- | --- | --- |
| Linux x86-64 | Ubuntu 24.04 or compatible, libmpv2, FFmpeg/ffprobe, desktop graphics | `./storycraft` |
| macOS Apple silicon | Homebrew: `brew install mpv ffmpeg coreutils`. Put `$(brew --prefix coreutils)/libexec/gnubin` on PATH when using Studio. | From Terminal: `./storycraft` |
| Windows x64 | MSYS2 UCRT64: install `mingw-w64-ucrt-x86_64-mpv` and `mingw-w64-ucrt-x86_64-ffmpeg`. Run from UCRT64 so the matching DLLs are on PATH. | `./storycraft.exe` |

Windows is a **local editor preview**. The private Unix agent bridge is not available; no TCP fallback is opened and Studio jobs cannot be queued. On Linux/macOS a separately connected agent processes Studio jobs. A preview build does not configure that agent. Timeline export also needs Python 3 and FFmpeg. No tokens are needed for offline project loading, editorial work or CI.

CI exercises an extracted executable against a fresh project file. This checks dependency loading and the document entry point. On Linux it also opens the fixture in the extracted application under Xvfb and waits for a visible window. Neither check is a human graphics, audio or live generation test.

### Try the reviewed workflow offline

1. Open **Production**, pick a scene, then a shot. Open **Regenerate**, edit the prompt and use `@` to pick a concept image. Close to discard. **Generate new take** is the only submission button in this drawer. A Studio request waits for an external agent; opening the drawer again does not resubmit it.
2. Preview a returned take in the shot viewer. If a video already occupies the cut, it and its trim survive new imports. **Use in cut** deliberately changes the selected video; selecting the original restores its own trim. A first-ever video is selected automatically.
3. On a scene card header, **Drafts** lets you save different scene/shot writing. Preview a version, then **Use this writing**. The previous writing is retained and applying a version never changes cut order, trims, media or jobs. A revision from a different shot lineup can be read but not applied.
4. In **Concepts**, use **List** for the media records and **Story graph** to navigate relationships, notes and source citations. These relationships don't grant permission to use concept images. Open a shot’s **Agent** drawer to discuss a pinned snapshot with [Codex chat or a separate external agent](AGENT_CHAT.md).
