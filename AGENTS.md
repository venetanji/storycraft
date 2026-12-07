# Storycraft

Before changing image/video prompt authoring or compilation, read
[docs/PROMPT-AUTHORING.md](docs/PROMPT-AUTHORING.md) and its pinned model guide.
Inspect authored and effective prompts, while preserving actual references,
selected variants, hashes, complete dialogue and frozen submission history.
Production notes and previous-stage generator prompts must not silently become
new shot directions. Explicit Prompt/Style/References stages remain authored
direction. Do not use keyword bans as a substitute for reading the prompt.

Use isolated branches/worktrees. Do not restart an installed app, touch live
workspace databases/authentication, or submit paid work to test source changes.

Use the [Storycraft MCP workflow](docs/MCP-WORKFLOW.md) for production authoring,
reference inspection, edits, take selection and generation. Group independent
work into its bulk tools and honor batch backoff; do not build a per-node agent
loop around direct Studio calls. Preserve uncertain submissions for recovery.
