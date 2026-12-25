"""Create an unsigned CI preview and exercise the executable inside the unpacked archive."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

target = sys.argv[1]
windows = target.endswith("windows-gnu")
name = "storycraft.exe" if windows else "storycraft"
source = Path(__file__).resolve().parents[1]
dest = source / "dist"
dest.mkdir(exist_ok=True)
with tempfile.TemporaryDirectory() as tmp:
    work = Path(tmp)
    root = work / "stage" / "Storycraft"
    root.mkdir(parents=True)
    shutil.copy2(source / "target" / target / "release" / name, root / name)
    for src in ("scripts/storycraft-mcp.mjs", "scripts/runtime-paths.mjs", "scripts/canvas-plan.mjs",
                "scripts/story-graph-canvas.mjs", "scripts/story-graph-sync.mjs",
                "scripts/desktop-generation.mjs", "scripts/canvas-output-media.mjs", "scripts/studio-node.mjs", "scripts/studio-batch.mjs", "scripts/studio-run.mjs", "scripts/studio-workflow.mjs", "scripts/studio-library.mjs", "scripts/load-studio-board.mjs", "scripts/studio-canvas-client.mjs", "scripts/sync-story-canvas.mjs",
                ".agents/skills/storycraft/SKILL.md", ".agents/skills/storycraft/references/production.md",
                "docs/AGENT_MCP.md", "docs/OPERATIONS.md", "docs/STUDIO-MCP.md",
                "docs/MCP-WORKFLOW.md", "docs/BATCH-GENERATION.md",
                "docs/PROMPT-AUTHORING.md", "docs/SEQUENCER.md",
                "package.json", "package-lock.json", "scripts/storycraft-export.py", "vendor/creative-skills/storyboard/lib/assemble.py","vendor/creative-skills/LICENSE","vendor/creative-skills/PIN.json"):
        dst = root / "resources" / src
        dst.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(source / src, dst)
    for src in ("LICENSE.md", "docs/THIRD_PARTY_NOTICES.md", "docs/DESKTOP_PREVIEWS.md", "docs/AGENT_CHAT.md"):
        shutil.copy2(source / src, root)
    shutil.copytree(source / "licenses", root / "licenses")
    file = shutil.make_archive(str(dest / f"Storycraft-{target}"), "zip" if windows else "gztar",
                               root_dir=root.parent, base_dir=root.name)
    smoke = work / "unpacked"
    shutil.unpack_archive(file, smoke)
    fixture = work / "fixture.storycraft.json"
    fixture.write_text(json.dumps({"format":"storycraft-project","version":1,"project":{
        "id":"ci-demo","name":"Preview fixture","notes":"","sessions":["Offline"],"nodes":[],"edges":[],
        "assets":[],"shots":[],"scenes":[],"jobs":[]}}))
    binary = smoke / root.name / name
    result = subprocess.run([str(binary), "--check-project", str(fixture)], cwd=work,
                            env={**os.environ, "STORYCRAFT_DATA_DIR": str(work/"fresh"),"STORYCRAFT_OFFLINE_QA":"1"},
                            text=True, capture_output=True, check=True)
    assert "Preview fixture: 0 scenes, 0 shots" in result.stdout, result.stdout
    if target.endswith("linux-gnu"):
        # Wait for a mapped native window, not merely a running process. In Xvfb
        # this uses software OpenGL and disposable, offline workspace data.
        gui_env = {**os.environ, "STORYCRAFT_DATA_DIR": str(work / "gui-workspace"),
                   "STORYCRAFT_QA_WINDOW":"1", "STORYCRAFT_OFFLINE_QA":"1",
                   "LIBGL_ALWAYS_SOFTWARE":"1", "WINIT_UNIX_BACKEND":"x11"}
        subprocess.run(["xvfb-run", "-a", "-s", "-screen 0 1280x720x24",
                        "sh", "-eu", "-c", """
                            "$1" --import-project "$2"
                            "$1" & pid=$!
                            trap 'kill "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true' EXIT
                            for i in $(seq 1 120); do
                                kill -0 "$pid" || exit 1
                                if xdotool search --onlyvisible --name '^Storycraft QA$' >/dev/null; then
                                    echo "Extracted editor window mapped with offline project."
                                    exit 0
                                fi
                                sleep .25
                            done
                            echo 'No mapped Storycraft window' >&2; exit 1
                        """, "native-window-smoke", str(binary), str(fixture)],
                       cwd=work, env=gui_env, check=True, timeout=45)
    print(result.stdout, file, sep="\n")
