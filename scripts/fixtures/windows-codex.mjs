// Test-only adapter for the extensionless Codex shebang fixtures. Never fall
// through to an installed Codex on Windows.
import child from 'node:child_process';
import {syncBuiltinESMExports} from 'node:module';
import {join} from 'node:path';

if (process.platform === 'win32') {
  const spawn = child.spawn;
  child.spawn = (name, args, options) => {
    if (name !== 'codex') return spawn(name, args, options);
    const dir = process.env.FIXTURE_BIN || process.env.STORYCRAFT_STUDIO_CWD;
    if (!dir) throw Error('Missing fixture directory');
    return spawn(process.execPath, [join(dir, 'codex'), ...args], options);
  };
  syncBuiltinESMExports();
}
