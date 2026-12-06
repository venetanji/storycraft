# Dedicated Studio Login

`scripts/studio-bootstrap.mjs` initializes API Anything's local encrypted session
from the dedicated Chrome window after the user completes Discord login. It
reuses the pinned session store and Storycraft's existing Studio transport.
It does not submit a generation or change the app's generation/recovery code.

Install the locked dependencies and credential-free request templates first:

```sh
npm ci --ignore-scripts
npm run studio:catalog
```

Use the existing dedicated browser if it is already running. For a fresh Linux
desktop, start a separate Chrome profile; substitute the installed Chrome
executable if its name differs:

```sh
umask 077
mkdir -p "$HOME/.api-anything/profile" "$HOME/.local/state/storycraft"
google-chrome-stable \
  --user-data-dir="$HOME/.api-anything/profile" \
  --remote-debugging-address=127.0.0.1 --remote-debugging-port=9226 \
  --no-first-run --no-default-browser-check \
  https://bfl-studio.preview.bfl.ai/
```

Complete login in that window. Record the dedicated connection locally, keeping
an existing record and its additional metadata intact:

```sh
python3 - <<'PY'
import json, os
from pathlib import Path
p = Path.home() / '.local/state/storycraft/bfl-browser.json'
if not p.exists():
    fd = os.open(p, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    with os.fdopen(fd, 'w') as f:
        json.dump({'profile_root': str(Path.home() / '.api-anything/profile'),
                   'profile': 'Default',
                   'authorized_site': 'bfl-studio.preview.bfl.ai',
                   'cdp_url': 'http://127.0.0.1:9226'}, f)
        f.write('\n')
PY
node scripts/studio-bootstrap.mjs --check
```

The check confirms that the current Linux user's browser process owns the
loopback listening socket, using `/proc` socket inodes and file descriptors,
and has the recorded profile root, Default profile and debugging port before
reading cookies. Its bounded CDP connection rejects discovery redirects and
WebSocket endpoints outside that loopback address/port. It attaches only to an
existing Studio page to request cookies applicable to the Studio URL, then
detaches without initializing page emulation, scripts or download settings.
Only the exact Studio host's secure, HTTP-only access/refresh cookies are kept
and passed to admission verification. It reports
role/mode/counts, without printing account IDs or credentials. `--check` does
not read or write the sealed session file.

Initialize the local jar after a fresh intentional login:

```sh
node scripts/studio-bootstrap.mjs
cargo run --locked -- --check-bfl
```

API Anything normally seals its jar with the user's OS key store. On a headless
host with a locked/unavailable desktop keyring, its supported `API_ANYTHING_KEY`
option can seal the jar with a machine-local secret. Choose this before the
first session is sealed and retain the same key for the CLI and running app.
Existing sealed files require their original key. This example creates a new
private key file only when one does not already exist, without printing it:

```sh
python3 - <<'PY'
import os, secrets
from pathlib import Path
p = Path.home() / '.local/state/storycraft/studio-session.env'
if not p.exists():
    fd = os.open(p, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    with os.fdopen(fd, 'w') as f:
        f.write('API_ANYTHING_KEY=' + secrets.token_urlsafe(48) + '\n')
PY
set -a
. "$HOME/.local/state/storycraft/studio-session.env"
set +a
node scripts/studio-bootstrap.mjs
cargo run --locked -- --check-bfl
cargo run --locked
```

A supervisor can read that same private environment file for the app process.
Keep it, the browser record/profile and API Anything's sealed data outside Git.
The bootstrap requires a working SDK encryption key before saving; it refuses
the SDK's plaintext fallback, including an explicit plaintext preference.
It replaces the exact host/root-path auth-cookie family under the SDK session
lock, removing obsolete chunks while preserving unrelated cookies and fields,
and records the existing
`storycraft:dedicated-chrome` import marker. Subsequent generation uses the
app's existing refresh and receipt/recovery lifecycle. Re-import only after an
intentional browser login, with active generation finished; normal requests
should keep using the sealed session's refresh lifecycle.

This helper supports a same-host Linux browser with readable `/proc` metadata.
A browser in another process namespace or an ambiguous CDP context fails before
cookie access. It neither migrates browser data nor changes another service.

Verification: offline tests cover wrong endpoints/profiles/owners, bounded
CDP reads, exact-host filtering, failed admission, obsolete cookie chunks,
state preservation and check-only behavior. Isolated tests against the pinned
SDK reject plaintext and verify encrypted 0600 persistence using synthetic
credentials. Thor passed the original bootstrap's live check against its
dedicated signed-in browser; the stricter integrated CDP path is qualified
offline only and does not re-import Thor's active session.
API Anything remains 0.6.1 with the existing npm lock; no dependency
version, model setting, license notice or generation endpoint changes here.

## Keep The Approved Profile Available

The profile directory persists on disk; BFL can still expire or invalidate its
server credentials. Keep its dedicated browser available across desktop logins
with the included user service, after checking the Chrome executable path:

```sh
install -Dm644 contrib/systemd/storycraft-bfl-browser.service \
  "$HOME/.config/systemd/user/storycraft-bfl-browser.service"
systemctl --user daemon-reload
systemctl --user enable --now storycraft-bfl-browser.service
systemctl --user is-enabled storycraft-bfl-browser.service
```

This uses the existing Default profile and normal desktop keyring, and starts
only with the graphical session. It does not copy a profile or change everyday
Chrome. A transient `systemd-run` unit alone does not install this behavior for
the next login. To stop automatic startup, disable this exact user service.

The approved connection record accepts `cdp_url` or the older `debugging_origin`.
Conflicting or invalid endpoints fail closed. The process check also handles
Chrome's single flattened process-title argument when it is unambiguous; UID,
profile, listening-socket and exact-host cookie checks remain required.

An explicit, admitted, encrypted bootstrap now pins the verified user and
workspace in the private session. Run it once when upgrading an older session.
The ordinary auth adapter keeps using its saved refresh lifecycle. If credentials
are missing or unusable, it can recover from this approved browser: Safe Storage
first, then guarded local CDP. Candidate credentials and identity-response cookies
stay in memory until both pinned IDs match, then replace only the exact host's
auth-cookie family. Old chunks are removed, unrelated session state is preserved,
and a missing pin or another account cannot silently replace the session.

The ten-minute access-token lead time triggers proactive rotation of the saved
session; it is not a minimum lifetime for approved browser recovery. Browser
access and refresh cookies must still be unexpired, and access must remain valid
after the pinned identity GET. A matching sent refresh fingerprint stays in the
journal even after explicit bootstrap or successful browser recovery. Valid
browser cookies can be used without replaying that refresh; an expired or
unverified candidate still stops the operation before generation.

This recovery does not repeat a generation POST or an ambiguous refresh. A real
Discord logout, revoked session or interactive challenge can still require the
user to authenticate in the same dedicated window. No software can guarantee
that a provider will keep a credential valid indefinitely.
