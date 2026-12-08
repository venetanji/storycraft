"""Check the same rendered site that CI packages, without provider access."""
import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SITE = ROOT / ".docs-build/site"


def main() -> None:
    subprocess.run([sys.executable, "scripts/docs/build.py"], cwd=ROOT, check=True)
    home = (SITE / "index.html").read_text()
    guide = (SITE / "docs/WORKSPACE-GUIDE/index.html").read_text()
    reference = (SITE / "reference/mcp-tools/index.html").read_text()
    assert 'id="quick-start"' in home
    for name in ("production", "sequencer", "concepts", "library", "settings"):
        assert f'id="{name}"' in guide
    assert '../images/production.webp' in guide
    assert len(list((SITE / "docs/images").glob("*.webp"))) >= 7
    assert 'https://venetanji.github.io/storycraft/docs/WORKSPACE-GUIDE/' in guide
    assert (SITE / "search/search_index.json").is_file()
    assert not (SITE / "docs/superpowers").exists()

    current = subprocess.check_output([
        "node", "--input-type=module", "-e",
        "import {tools} from './scripts/storycraft-mcp.mjs'; console.log(JSON.stringify(tools))",
    ], cwd=ROOT, text=True)
    revision = subprocess.check_output(
        ["git", "rev-parse", "HEAD"], cwd=ROOT, text=True,
    ).strip()
    assert f'/blob/{revision}/scripts/storycraft-mcp.mjs' in reference
    assert "The workspace screenshots show Linux RC3" in reference
    expected = sorted(json.loads(current), key=lambda tool: tool["name"])
    actual = json.loads((SITE / "reference/mcp-tools.json").read_text())
    assert actual == expected
    assert len({tool["name"] for tool in actual}) == len(actual)
    for tool in actual:
        assert re.search(r'<code>' + re.escape(tool["name"]) + r'</code>', reference)
    print(f"Verified guide, screenshots, search, project-site links and {len(actual)} MCP tools.")


if __name__ == "__main__":
    main()
