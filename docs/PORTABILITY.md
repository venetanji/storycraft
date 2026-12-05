# Portability Delta

The baseline is the completed Prometheus app source of 5 December 2026, including
Character Sheet and inspector work. The live app/source/workspaces were not changed.
There was no app Git history before this freeze. The initial repository commit pins
this source plus these deployment-only adaptations:

- Shared runtime path lookup uses the current host's XDG data home and exact local
  npm pins. Explicit data/socket/package overrides remain supported. Host-specific
  npm-cache hashes and Prometheus workspace defaults are removed from MCP/relay/tests.
- The launcher defaults to the current host's Storycraft data directory; it still
  builds current source and refuses another owner/stale binary fallback.
- MCP media import remains contained, with configurable `STORYCRAFT_PROJECT_MEDIA_DIR`
  and a workspace-local fallback instead of Prometheus's absolute media root.
- Timeline export resolves the unmodified, licensed shared assembly helper bundled
  with this checkout instead of requiring the separate production repository path.
- A minimal sanitized Studio operation catalog has no historical requests, credentials
  or creative prompts. Installation merges missing operations and retains existing ones.
- npm dependencies and transitive resolution are locked. Authentication/provider
  semantics, character-sheet envelope, native model/UI, one-POST ledger and recovery
  remain the accepted implementation.
- Original host-specific README is replaced with installation/control instructions;
  no browser, service or desktop settings are changed by installation commands.

The private publishing handoff retains the exact baseline file digests and per-file
diffs. The app uses compile-time checkout paths for its helper scripts, so build/run
from the retained checkout; moving only the binary is not a supported installation.

Official BFL integration is future work. Thor owns local VNC authentication/provider
qualification and its replica branch; no generation is part of this publication.
