"""Stage the public Markdown listed in mkdocs.yml and build strict HTML."""
import argparse
import json
import shutil
import subprocess
import sys
from pathlib import Path

import yaml

ROOT = Path(__file__).resolve().parents[2]
BUILD = ROOT / ".docs-build"
STAGE = BUILD / "source"
GENERATED = "reference/mcp-tools.md"

# An ES module import reads static definitions, not MCP tools/list over a socket.
READ_TOOLS = """
import { tools } from './scripts/storycraft-mcp.mjs';
console.log(JSON.stringify(tools));
"""


def nav_paths(items):
    for item in items:
        for value in item.values():
            if isinstance(value, str):
                yield value
            else:
                yield from nav_paths(value)


def copy(path: str) -> None:
    relative = Path(path)
    if relative.is_absolute() or ".." in relative.parts:
        raise ValueError(f"Expected a repository-relative path: {path}")
    source = ROOT / relative
    if not source.resolve().is_relative_to(ROOT) or source.is_symlink():
        raise ValueError(f"Not a regular repository source: {path}")
    dest = STAGE / path
    dest.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(source, dest)


def write_reference() -> None:
    tools = sorted(json.loads(subprocess.check_output(
        ["node", "--input-type=module", "-e", READ_TOOLS], cwd=ROOT, text=True,
    )), key=lambda t: t["name"])
    if not tools or len({t["name"] for t in tools}) != len(tools):
        raise ValueError("The MCP catalog is empty or contains duplicate names.")

    revision = subprocess.check_output(
        ["git", "rev-parse", "HEAD"], cwd=ROOT, text=True,
    ).strip()
    path = STAGE / GENERATED
    path.parent.mkdir(parents=True, exist_ok=True)
    path.with_suffix(".json").write_text(json.dumps(tools, indent=2) + "\n", encoding="utf-8")
    lines = [
        "# MCP tool reference",
        "",
        f"Source: [`{revision[:12]}`](https://github.com/venetanji/storycraft/blob/{revision}/scripts/storycraft-mcp.mjs).",
        "This catalog describes that source revision. The workspace screenshots show Linux RC3;",
        "some tools listed here may require a newer build. For your installed version, check its MCP `tools/list`.",
        "",
        "The build does not run any of these tools, connect to a workspace, or call a provider.",
        "",
        "[Download the machine-readable catalog](mcp-tools.json) · [Set up an agent](../docs/AGENT_MCP.md)",
        "",
        f"**{len(tools)} tools.** Search the site for a tool name, or use the index below.",
        "",
        "## Tool index",
        "",
        *[f"- [`{t['name']}`](#{t['name']})" for t in tools],
        "",
    ]
    for t in tools:
        lines.extend([
            f"## `{t['name']}`",
            "",
            t["description"],
            "",
            "```json",
            json.dumps(t["inputSchema"], indent=2),
            "```",
            "",
        ])
    path.write_text("\n".join(lines), encoding="utf-8")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--serve", action="store_true", help="serve the staged site on localhost")
    args = parser.parse_args()
    config = yaml.safe_load((ROOT / "mkdocs.yml").read_text(encoding="utf-8"))
    if STAGE.exists():
        shutil.rmtree(STAGE)
    for path in nav_paths(config["nav"]):
        if path != GENERATED:
            copy(path)
    for path in sorted((ROOT / "docs/images").iterdir()):
        if path.is_file() and path.suffix.lower() in {".webp", ".png", ".jpg", ".jpeg"}:
            copy(path.relative_to(ROOT).as_posix())
    for path in config["extra_css"]:
        copy(path)
    write_reference()

    command = ["serve", "--dev-addr", "127.0.0.1:8000"] if args.serve else ["build"]
    subprocess.run([sys.executable, "-m", "mkdocs", *command], cwd=ROOT, check=True)


if __name__ == "__main__":
    main()
