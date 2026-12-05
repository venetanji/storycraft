import test from 'node:test';
import assert from 'node:assert/strict';
import net from 'node:net';
import { mkdtemp, rm } from 'node:fs/promises';
import { tmpdir, homedir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { command, tools } from './storycraft-mcp.mjs';

async function fixture(run) {
  const dir = await mkdtemp(join(tmpdir(), 'storycraft-mcp-'));
  const socket = join(dir, 'control.sock');
  const requests = [];
  const server = net.createServer(stream => {
    let bytes = '';
    stream.on('data', chunk => {
      bytes += chunk.toString();
      const end = bytes.indexOf('\n');
      if (end < 0) return;
      const request = JSON.parse(bytes.slice(0, end));
      requests.push(request);
      stream.end(JSON.stringify({ id: request.id, result: { method: request.method, params: request.params } }) + '\n');
    });
  });
  await new Promise((resolve, reject) => { server.once('error', reject); server.listen(socket, resolve); });
  try { await run(socket, requests); } finally { await new Promise(resolve => server.close(resolve)); await rm(dir, { recursive: true, force: true }); }
}

test('socket adapter preserves method, params and operation identity', async () => {
  await fixture(async (socket, requests) => {
    const params = { project_id: 'fixture', title: 'Character', operation_id: 'stable-create' };
    const result = await command('concepts.create', params, socket);
    assert.equal(result.method, 'concepts.create');
    assert.deepEqual(result.params, params);
    assert.equal(requests.length, 1);
  });
});

test('oversized requests fail before connecting', async () => {
  await assert.rejects(command('nodes.update', { prompt: 'x'.repeat(256 * 1024) }, '/not-a-socket'), /256 KiB/);
});

test('official SDK initializes, lists typed tools and calls generic and typed methods', async () => {
  const sdk = process.env.STORYCRAFT_MCP_SDK || join(homedir(), '.local/share/storycraft/mcp-runtime/node_modules/@modelcontextprotocol/sdk/dist/esm');
  const { Client } = await import(pathToFileURL(join(sdk, 'client/index.js')).href);
  const { StdioClientTransport } = await import(pathToFileURL(join(sdk, 'client/stdio.js')).href);
  await fixture(async socket => {
    const client = new Client({ name: 'storycraft-adapter-test', version: '1.0.0' }, { capabilities: {} });
    const transport = new StdioClientTransport({ command: process.execPath, args: [fileURLToPath(new URL('./storycraft-mcp.mjs', import.meta.url)), '--socket', socket], stderr: 'pipe' });
    try {
      await client.connect(transport);
      const listed = await client.listTools();
      assert.ok(listed.tools.some(t => t.name === 'storycraft_command'));
      assert.ok(listed.tools.some(t => t.name === 'storycraft_scene_render'));
      const ping = await client.callTool({ name: 'storycraft_ping', arguments: {} });
      assert.equal(JSON.parse(ping.content[0].text).method, 'ping');
      const create = await client.callTool({ name: 'storycraft_command', arguments: { method: 'concepts.create', params: { operation_id: 'fixture-create', project_id: 'fixture', title: 'Fixture concept' } } });
      assert.equal(JSON.parse(create.content[0].text).params.operation_id, 'fixture-create');
    } finally { await client.close(); }
  });
});

test('mutating and paid tools expose their distinct confirmation contracts', () => {
  const create = tools.find(t => t.name === 'storycraft_concepts_create');
  assert.ok(create.inputSchema.required.includes('operation_id'));
  const submit = tools.find(t => t.name === 'storycraft_generation_submit');
  assert.equal(submit.inputSchema.properties.confirm.const, true);
  assert.ok(submit.inputSchema.required.includes('preparation_id'));
  const update = tools.find(t => t.name === 'storycraft_shots_update');
  assert.ok(update.inputSchema.properties.edit);
});

test('Character Sheet preparation exposes one selected source and strict tool options',()=>{
  for(const name of ['storycraft_generation_prepare','storycraft_concept_render']) {
    const properties=tools.find(tool=>tool.name===name).inputSchema.properties;
    assert.equal(properties.source_asset_id.type,'string');
    assert.equal(properties.character_sheet.additionalProperties,false);
    assert.deepEqual(properties.character_sheet.properties.mode.enum,['fast','quality']);
    assert.equal(properties.character_sheet.properties.instruction.maxLength,500);
  }
  assert.deepEqual(tools.find(tool=>tool.name==='storycraft_nodes_update').inputSchema.properties.generator_task.enum,['Image','CharacterSheet']);
});
