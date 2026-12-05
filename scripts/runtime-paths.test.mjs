import test from 'node:test';
import assert from 'node:assert/strict';
import {dataRoot,apiAnythingDirectory,mcpSdkDirectory} from './runtime-paths.mjs';
import {readFileSync} from 'node:fs';
import {join} from 'node:path';

test('portable workspace respects both overrides and XDG data home',()=>{
  assert.equal(dataRoot({STORYCRAFT_DATA_DIR:'/replica',SHOWCRAFT_DATA_DIR:'/old'},'/operator'),'/replica');
  assert.equal(dataRoot({SHOWCRAFT_DATA_DIR:'/old'},'/operator'),'/old');
  assert.equal(dataRoot({XDG_DATA_HOME:'/data'},'/operator'),'/data/storycraft');
  assert.equal(dataRoot({},'/operator'),'/operator/.local/share/storycraft');
});
test('portable package lookup resolves the exact retained dependency pins',()=>{
  assert.equal(JSON.parse(readFileSync(join(apiAnythingDirectory(),'package.json'))).version,'0.6.1');
  assert.equal(JSON.parse(readFileSync(join(mcpSdkDirectory(),'../../package.json'))).version,'1.32.2');
});
