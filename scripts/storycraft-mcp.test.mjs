import test from 'node:test';
import assert from 'node:assert/strict';
import net from 'node:net';
import { mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { agentTool, command, tools } from './storycraft-mcp.mjs';
import { mcpSdkDirectory } from './runtime-paths.mjs';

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

test('socket path is normalized before applying the Unix path length limit', async () => {
  await fixture(async socket => {
    const padded = socket.replace('control.sock', `${'unused/../'.repeat(16)}control.sock`);
    assert.equal((await command('ping', {}, padded)).method, 'ping');
  });
});

test('desktop Agent discovers scoped schemas and calls the same native bridge', async () => {
  await fixture(async (socket, requests) => {
    const request = { name: 'find_storycraft_tools', args: { query: 'concepts_create' } };
    const schemas = await agentTool(request, socket);
    assert.equal(schemas[0].name, 'storycraft_concepts_create');
    assert.equal(requests.length, 0);
    const call = {
      name: 'call_storycraft_tool', project_id: 'pinned-project', operation_id: 'fixture-operation',
      args: { tool: 'storycraft_concepts_create', arguments: { title: 'Crewed cog' } },
    };
    const result = await agentTool(call, socket);
    assert.deepEqual(result, { method: 'concepts.create', params: {
      title: 'Crewed cog', project_id: 'pinned-project', operation_id: 'fixture-operation',
    }});
    assert.deepEqual(await agentTool({
      ...call, args: {tool:'storycraft_generation_submit',arguments:{preparation_id:'prep',confirm:true}},
    }, socket), {method:'generation.submit_desktop',params:{preparation_id:'prep',confirm:true}});
    for (const tool of ['storycraft_command', 'storycraft_agent_send']) {
      await assert.rejects(agentTool({...call,args:{tool,arguments:{}}}, socket), /Discover the exact/);
    }
    assert.equal(requests.length, 2);
  });
});

test('desktop Agent can discover and open the exact concept in its pinned project', async () => {
  await fixture(async (socket, requests) => {
    const schemas = await agentTool({ name: 'find_storycraft_tools', args: { query: 'ui_navigate' } }, socket);
    assert.equal(schemas[0]?.name, 'storycraft_ui_navigate');
    assert.equal(requests.length, 0);
    const params = { page: 'story_canvas', concept_id: 'crewed-cog', preview_selected_image: true };
    const result = await agentTool({
      name: 'call_storycraft_tool', project_id: 'pinned-project',
      args: { tool: 'storycraft_ui_navigate', arguments: params },
    }, socket);
    assert.deepEqual(result, { method: 'ui.navigate', params: { ...params, project_id: 'pinned-project' } });
    assert.equal(requests.length, 1);
  });
});

test('official SDK initializes, lists typed tools and calls generic and typed methods', async () => {
  const sdk = mcpSdkDirectory();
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
      const bindings={project_id:'fixture',preparation_id:'frozen-generation',operation_id:'stable-reference-bind',bindings:[{asset_id:'selected-local-variant',sha256:'a'.repeat(64),remote_asset_id:'studio-library-variant'}]};
      const bound=await client.callTool({name:'storycraft_generation_mcp_bind',arguments:bindings});
      assert.equal(bound.structuredContent.method,'generation.mcp_bind');
      assert.deepEqual(bound.structuredContent.params,bindings);
      const camera={project_id:'fixture',shot_id:'shot',operation_id:'camera-request',kind:'Video',camera:''};
      const prepared=await client.callTool({name:'storycraft_generation_prepare',arguments:camera});
      assert.equal(prepared.structuredContent.method,'generation.prepare');
      assert.deepEqual(prepared.structuredContent.params,camera);
      const receipt={project_id:'fixture',preparation_id:'frozen-generation',operation_id:'stable-receipt',provider_operation_id:'frozen-generation',request_id:null,state:'submission_unknown',output_ids:[]};
      const recorded=await client.callTool({name:'storycraft_generation_mcp_receipt',arguments:receipt});
      assert.equal(recorded.structuredContent.method,'generation.mcp_receipt');
      assert.deepEqual(recorded.structuredContent.params,receipt);
      const imported={project_id:'fixture',preparation_id:'frozen-generation',operation_id:'stable-output-import',remote_asset_id:'studio-output',path:'/project/media/result.mp4',sha256:'b'.repeat(64),bytes:32*1024*1024+1};
      const attached=await client.callTool({name:'storycraft_generation_mcp_import',arguments:imported});
      assert.equal(attached.structuredContent.method,'generation.mcp_import');
      assert.deepEqual(attached.structuredContent.params,imported);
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

test('batch tools expose bounded scope, one confirmation and read-only recovery',()=>{
  const quote=tools.find(t=>t.name==='storycraft_canvas_quote_batch').inputSchema;
  assert.equal(quote.properties.targets.maxItems,8);
  assert.equal(quote.properties.concurrency.maximum,8);
  const run=tools.find(t=>t.name==='storycraft_canvas_run_batch').inputSchema;
  assert.ok(run.required.includes('operation_id'));assert.equal(run.properties.confirm.const,true);
  const status=tools.find(t=>t.name==='storycraft_canvas_batch_status').inputSchema;
  assert.equal(status.properties.recoveries.maxItems,8);
  assert.ok(!Object.hasOwn(status.properties,'confirm'));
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

test('shot editing and request preparation expose bounded camera direction',()=>{
  for(const name of ['storycraft_shots_create','storycraft_shots_update','storycraft_generation_prepare']) {
    const tool=tools.find(t=>t.name===name);
    assert.equal(tool.inputSchema.properties.camera.type,'string');
    assert.equal(tool.inputSchema.properties.camera.maxLength,500);
    assert.ok(!tool.inputSchema.required.includes('camera'));
  }
});
