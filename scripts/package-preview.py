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
    for src in ("scripts/storycraft-export.py", "vendor/creative-skills/storyboard/lib/assemble.py","vendor/creative-skills/LICENSE","vendor/creative-skills/PIN.json"):
        dst = root / "resources" / src
        dst.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(source / src, dst)
    for src in ("LICENSE.md", "docs/THIRD_PARTY_NOTICES.md", "docs/DESKTOP_PREVIEWS.md"):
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
    print(result.stdout, file, sep="\n")
