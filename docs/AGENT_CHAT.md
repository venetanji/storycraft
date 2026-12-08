# Discuss a shot

Select a shot in **Production** and click **Agent** on the right rail. **Agent**
and **Inspector** switch the same drawer. In **Graph**, Agent is available for
a selected node that links to a local shot. Changing shots preserves each shot’s
chat history and in-session generation draft. A streaming reply stays tied to
the shot that sent it. **Regenerate…** opens the Inspector without submitting a
request.

[See the drawer in the illustrated workspace guide](WORKSPACE-GUIDE.md#inspect-and-generate-a-take).

## Embedded Codex

1. Install the [official native Codex CLI](https://developers.openai.com/codex/cli/) and verify `codex --version` in the terminal you use to launch Storycraft. This preview checks for **0.172.0** or **0.172.0-alpha.2**. Put Codex on PATH. Storycraft launches the native executable (including a discoverable native binary in standard npm installs), not a shell or script shim. Storycraft does not install it automatically. Unknown protocol versions leave chat unavailable rather than falling back to broader tools.
2. In **Settings → Agent**, select **Codex chat**, choose **Check account**, then **Sign in with ChatGPT**. Follow the official device-verification link and enter the one-time code shown in the app. If device authorization is disabled in your ChatGPT security settings, enable it there or choose External MCP. This is a separate managed login from your usual Codex CLI. Storycraft does not read the Codex credential store or ask for a token. This ChatGPT account’s Codex usage limits apply.
3. Back in the shot’s **Agent** drawer, ask about its prompt, staging or continuity. Type `@` and choose a concept; text-only concepts work. Press **Enter** or click **Send** to stream a reply. Use **Ctrl+Enter** for a new line and **Stop** to interrupt. Disconnection does not retry. A failed or stopped request leaves the draft available. **History** shows the project’s recent discussions, and **New chat** starts a separate discussion on the pinned shot without erasing its previous draft or transcript.

**What is shared:** the message, the visible scene/shot text and their IDs, the explicitly mentioned concepts’ backstories, relationship notes/citations between those concepts, and up to five recent completed exchanges in the current discussion. Open **Context** to review the snapshot before sending. Codex receives no attached images, assets, absolute file paths, or other project records. Authored text is sent as written, so don't paste secrets into a prompt. Storycraft keeps the transcript and draft locally in workspace SQLite, separate from the project JSON you export. Inference is not local; it uses the signed-in Codex account. Sign out stops access through this login but leaves your local history.

**Limits:** an isolated, stdio-only native app-server uses ephemeral threads with no execution environments, read-only sandbox, no approvals, and no inherited MCP, browser or plugin tools. The drawer suggests edits; it does not write the project, call media providers, change takes or run shell commands. Builds support the editor on macOS/Windows/Linux, but live authentication/model playback is not covered by preview CI. CI checks the protocol and editor interactions with a synthetic local app-server. No tokens, network requests, or paid turns are used by those tests.

## External MCP

Choose **External MCP** in **Settings → Agent** to continue in your separately configured agent. **Copy shot context** copies the inspected text snapshot, without an embedded composer or send. The existing private local [Storycraft MCP setup](../README.md#mcp-and-automation) is separate from Codex chat. On Windows, the Unix bridge isn’t available; the snapshot can still be copied manually. Studio generation still requires an agent with the proper BFL Studio connection and does not happen in the discussion drawer.

## Custom Responses API

Choose **Responses API** in **Settings → Agent**. Enter the full endpoint (for example, `https://api.openai.com/v1/responses`, or a trusted local service at `http://localhost:1234/v1/responses`) and the provider’s model ID.

To reuse a key from the environment, enter its variable name in **API key environment variable** and save the connection settings. Storycraft stores the name with the endpoint and reads its value from the desktop process environment. The value never enters workspace SQLite. On Linux, a variable exported only in a terminal or Codex session may be missing from the desktop launcher. Export it in the environment that starts Storycraft before opening the app.

Leave the variable field blank to enter a session key after saving. A session key is optional on loopback and clears when you quit or change the endpoint or key source. Saving settings makes no provider call. Responses requests use your selected credential and keep redirects and system proxies disabled.

Open **Context** in the shot’s Agent drawer to preview the scoped text. **Send** submits it and shows the request status above the conversation. The composer stays in view as replies scroll. The request uses [OpenAI’s Responses format](https://developers.openai.com/api/reference/resources/responses/methods/create), with `store: false` and a streamed reply; complete JSON responses also work. History replay is limited to five completed exchanges from the same conversation, endpoint and model. Old conversations stay visible locally when you switch providers, but their content is not automatically sent to the new provider. A non-OpenAI provider may handle retention differently; send private material only to a provider you trust.

**Stop** disconnects Storycraft’s request and keeps your original draft. It cannot guarantee the provider stops processing or waives usage charges. Errors are shown without provider response bodies or headers, and failed requests are not retried. With the private Storycraft MCP bridge available, Responses uses local tools to inspect or change the project as requested. The conversation shows each tool call as it starts and when it finishes. Tool results return to the configured provider within that turn. The Agent may stage or submit jobs through the same method and confirmation contracts documented in [Agent and MCP](AGENT_MCP.md).

## Link BFL Studio for the embedded Codex discussion

When BFL Studio is selected, Storycraft checks the saved model-catalog session in the background on launch. If Studio requests authorization, open **Settings → Agent → BFL Studio**, choose **Sign in to BFL Studio**, and open the displayed authorization link on `bfl-studio.preview.bfl.ai`. This connects the [Studio MCP endpoint](https://bfl-studio.preview.bfl.ai/mcp), not the public FLUX MCP or a pasted API key. The app requests only `models:read`; links that request broader scope or go to another origin are rejected. Codex app-server manages the OAuth grant and its short-lived, loopback-only callback in a separate local profile. Storycraft does not read or export the grant. **Close connection** clears the active connection and cached catalog from the app; revoke the grant separately with BFL to remove server-side access.

Click **Read model catalog** to retrieve the current Studio model list. The app calls one vetted tool, `list_models`, with no arguments. In the shot’s Agent drawer, open **Context** and select **Include BFL Studio model catalog** to send the validated model IDs with the reviewed text context. The model itself does not receive MCP credentials or general tool access. The catalog is not forwarded to custom Responses endpoints. The auth broker does not run an inference turn, open browser tools, read project files, upload, or generate anything.

**To generate takes**, still use the reviewed Regenerate flow and a connected external Studio agent. Running that safely inside Storycraft would additionally require an explicit upload preview of the exact frozen hashes, authorization for the exact model and payload, operation-ID deduplication, and durable verified receipts/import. The read-only connection does not authorize any of those steps.
