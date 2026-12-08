# Maintain the handbook

The [Storycraft handbook](https://venetanji.github.io/storycraft/) is built from
the repository README, the Markdown guides, and the screenshots in `docs/images/`.
Edit those files in a pull request. You do not need to edit generated HTML,
duplicate instructions, or create an app release.

- **Navigation:** Add a page to `nav` in `mkdocs.yml` to publish it. Only
  the listed pages and the handbook’s local assets are staged. Drafts under
  `docs/superpowers/` and workspace files are not copied.
- **Screenshots:** Update the tracked WebP files when a visible interaction
  changes, and note the desktop build used in the workspace guide. The site
  copies the captures; deployment does not launch or re-capture the app.
- **MCP reference:** The build reads the exported descriptions and input schemas
  in `scripts/storycraft-mcp.mjs` to generate the searchable tool reference and
  a JSON catalog tied to the checked-out Git revision. Update the tool’s own definition; no separate reference table
  is kept by hand. No Studio, ElevenLabs, or local MCP session is required.
- **Links:** Keep links to other guides and images relative. Use a GitHub URL for
  a repository-only file. The build fails when a local link or heading is missing.

## Preview locally

From a Git checkout, use Node.js 22.13+ and Python 3.11+.

```sh
python -m venv .venv
. .venv/bin/activate
python -m pip install -r requirements-docs.txt
python scripts/docs/build.py --serve
```

Open `http://127.0.0.1:8000/`. Restart the preview after editing Markdown or
changing the tool catalog to re-stage the source files. To build and
run the site checks once, use `python scripts/docs/test_site.py`.
The static HTML is written to `.docs-build/site/`.

## Publish with GitHub Pages

1. In [repository Settings → Pages](https://github.com/venetanji/storycraft/settings/pages),
   set **Build and deployment → Source** to **GitHub Actions** once.
2. Merge the documentation pull request to `main`. The **Documentation Pages**
   workflow checks the build on pull requests and publishes documentation
   changes from `main` only. There are no deploy keys or repository secrets to add.
3. Check the **Documentation Pages** run in Actions and open the reported
   `github-pages` deployment URL. To publish again after changing the Pages
   setting, run the workflow manually on `main`.

A pull request build can be downloaded as the **storycraft-docs-preview**
artifact from its workflow run. Extract it and use a local web server to
browse it; opening `index.html` as a file does not serve the search assets.
