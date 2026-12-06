# Studio Authentication Has Moved

Use the external agent's authenticated Studio MCP connection at
`https://bfl-studio.preview.bfl.ai/mcp`. Follow [Studio MCP](STUDIO-MCP.md) for the
current queue, reference-binding, receipt, recovery and local import contract.

The dedicated Chrome/API Anything bootstrap described at this path in RC1 is
retired. Its Node helpers, catalog installer and runtime dependency have been
removed. The old helper sent cookie-authenticated HTTP requests through API
Anything; that cannot reuse an MCP client's OAuth connection. Storycraft does
not read a browser profile, import cookies, refresh the old sealed session or
copy the external client's OAuth tokens. There is no cookie fallback.

Existing private profiles/session files, browser service definitions and running
services are outside this source migration. This change does not alter, copy or
delete them. Historical jobs, receipts and generated media also remain intact.
Old catalog/source-freeze/release evidence describes the prior implementation,
not a current setup procedure. No dedicated browser service is required for the
Studio MCP route.

Generating remains explicit paid work. **Generate queues a request waiting for
the MCP agent**; connecting the two MCP services does not start an unattended
worker. Migration qualification does not authorize generation or resuming a
different host's production work.
