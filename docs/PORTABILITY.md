# Portability

Storycraft keeps one native owner per workspace. The application and the local MCP adapter must use the same data directory and socket. Keep socket paths short on Linux. Keep the source checkout when moving an installation because the built application resolves helper scripts from that checkout.

- `STORYCRAFT_DATA_DIR` selects the workspace. The launcher defaults to the user’s XDG data directory.
- `STORYCRAFT_PROJECT_MEDIA_DIR` adds a local media root for authorized imports.
- `STORYCRAFT_MCP_SDK` overrides local SDK discovery when necessary. The checkout supplies a locked npm dependency.
- The external agent authenticates to BFL Studio MCP. A new host needs its own authorized connection for generation.
- Timeline assembly uses the vendored helper and its retained license. See [third-party notices](THIRD_PARTY_NOTICES.md).

Workspace startup and portable project import preserve blank anchor prompts on
shots using concept references. The legacy description fallback applies when
the shot has its anchor enabled and no authored anchor prompt.

The initial source freeze and portability changes are recorded in [SOURCE_FREEZE.json](https://github.com/venetanji/storycraft/blob/main/docs/SOURCE_FREEZE.json). Current provider setup is documented in [Studio MCP](STUDIO-MCP.md).
