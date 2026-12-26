import test from 'node:test';
import assert from 'node:assert/strict';
import {dataRoot,mcpSdkDirectory} from './runtime-paths.mjs';
import {readFileSync} from 'node:fs';
import {join} from 'node:path';

test('portable workspace respects both overrides and XDG data home',()=>{
  assert.equal(dataRoot({STORYCRAFT_DATA_DIR:'/replica',SHOWCRAFT_DATA_DIR:'/old'},'/operator'),'/replica');
  assert.equal(dataRoot({SHOWCRAFT_DATA_DIR:'/old'},'/operator'),'/old');
  assert.equal(dataRoot({XDG_DATA_HOME:'/data'},'/operator'),join('/data','storycraft'));
  assert.equal(dataRoot({},'/operator'),join('/operator','.local/share','storycraft'));
  if (process.platform === 'win32') assert.equal(dataRoot({APPDATA:'C:/Roaming'}),join('C:/Roaming','local','storycraft','data'));
});
test('portable package lookup resolves the retained MCP SDK pin',()=>{
  assert.equal(JSON.parse(readFileSync(join(mcpSdkDirectory(),'../../package.json'))).version,'1.32.2');
});
