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

### Try the workspace offline

Start with the [illustrated workspace guide](WORKSPACE-GUIDE.md). You can import
a project, compare media, use scene writing drafts, and edit a cut without
connecting a generation provider. Use a separate workspace for experiments.
