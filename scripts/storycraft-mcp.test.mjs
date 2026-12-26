import test from 'node:test';
import assert from 'node:assert/strict';
import net from 'node:net';
import { randomUUID } from 'node:crypto';
import { mkdtemp, rm, mkdir, readFile, writeFile, copyFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { agentTool, command, tools } from './storycraft-mcp.mjs';
import { mcpSdkDirectory } from './runtime-paths.mjs';

const fixtureArgs = process.platform === 'win32'
  ? ['--import', new URL('./fixtures/windows-codex.mjs', import.meta.url).href] : [];

async function fixture(run, project, handler) {
  const dir = await mkdtemp(join(tmpdir(), 'storycraft-mcp-'));
  const socket = join(dir, 'control.sock');
  let endpoint = socket;
  if (process.platform === 'win32') {
    const token = randomUUID();
    await writeFile(socket, token);
    endpoint = '\\\\.\\pipe\\storycraft-' + token;
  }
  const requests = [];
  const server = net.createServer(stream => {
    let bytes = '';
    stream.on('data', chunk => {
      bytes += chunk.toString();
      const end = bytes.indexOf('\n');
      if (end < 0) return;
      const request = JSON.parse(bytes.slice(0, end));
      requests.push(request);
      let result={method:request.method,params:request.params};
      if(project&&request.method==='projects.get')result={project:structuredClone(project)};
      if(project&&request.method==='canvas.import_board'){project.board_library.boards[0]=structuredClone(request.params.board);result={imported:true};}
      if(handler)result=handler(request,result);
      stream.end(JSON.stringify({ id: request.id, result }) + '\n');
    });
  });
  await new Promise((resolve, reject) => { server.once('error', reject); server.listen(endpoint, resolve); });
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

test('single-node runs reject a suffixed Studio operation UUID before lookup or dispatch',async()=>{
  await fixture(async(socket,requests)=>{
    await assert.rejects(command('canvas.run_node',{
      project_id:'fixture',operation_id:'11111111-1111-4111-8111-111111111111:retry',confirm:true
    },socket),/stable UUID operation_id/);
    assert.equal(requests.length,0);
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
    const bulk = await agentTool({ ...request, args: { query: 'canvas_inspect' } }, socket);
    assert.equal(bulk[0].name, 'storycraft_canvas_inspect');
    assert.equal(bulk[0].inputSchema.properties.node_ids.maxItems, 8);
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

test('packaged MCP performs bulk inspect/preview/apply through the official SDK without provider generation',async t=>{
  const dir=await mkdtemp(join(tmpdir(),'storycraft-bulk-sdk-'));t.after(()=>rm(dir,{recursive:true,force:true}));
  const scripts=join(dir,'app','scripts');await mkdir(scripts,{recursive:true});
  const packaging=await readFile(new URL('./package-preview.py',import.meta.url),'utf8');
  const shipped=[...packaging.matchAll(/"((?:scripts|\.agents|docs)\/[^"\n]+\.(?:mjs|md))"/g)].map(m=>m[1]);
  assert.ok(shipped.includes('scripts/studio-workflow.mjs'));
  assert.ok(shipped.includes('docs/MCP-WORKFLOW.md'));
  for(const path of shipped) {
    const target=join(dir,'app',path);await mkdir(dirname(target),{recursive:true});
    await copyFile(new URL('../'+path,import.meta.url),target);
  }
  const raw={revision:1,scenes:[{id:'s',name:'Sea',position:{x:0,y:0},size:{width:900,height:600},inputs:[]}],nodes:[
    {id:'sheet',kind:'image',name:'Sheet',alias:'cast',scene:'s',position:{x:0,y:0},inputs:[],supplied:true,selections:{image:{assetId:'chosen-sheet'}}},
    {id:'shot',kind:'video',name:'Shot',scene:'s',position:{x:300,y:0},inputs:['sheet'],prompt:'@cast waits.',camera:'Wide.',supplied:false,videoSettings:{model:'flux-3-omni',mode:'references',resolution:'uhd'},selections:{video:{assetId:'prior-take'}}}
  ]};
  const project={id:'project',shots:[{id:'native-shot',video_asset:'keep-local'}],nodes:[],board_library:{boards:[{id:'board',title:'Sea',revision:1,groups:[{id:'s',name:'Sea',xy:[0,0],size:[900,600],inputs:[]}],cards:raw.nodes.map(n=>({id:n.id,name:n.name,kind:n.kind,alias:n.alias,scene:n.scene,xy:[n.position.x,n.position.y],inputs:n.inputs,text:n.prompt??'',selected_asset:Object.values(n.selections)[0].assetId,...(n.id==='shot'?{local_shot:'native-shot',runs:[{run_id:'prior-run',status:'ready'}]}:{})}))}]}};
  const data=join(dir,'provider.json'),log=join(dir,'calls.jsonl'),bin=join(dir,'bin');await mkdir(bin);await writeFile(data,JSON.stringify(raw));
  await writeFile(join(bin,'codex'),'#!'+process.execPath+'\n'+String.raw`
import {createInterface} from 'node:readline';
import {readFileSync,writeFileSync,appendFileSync} from 'node:fs';
const lines=createInterface({input:process.stdin});
lines.on('line',line=>{
 const q=JSON.parse(line);if(q.id==null)return;let result={};
 if(q.method==='thread/start')result={thread:{id:'synthetic'}};
 if(q.method==='mcpServerStatus/list')result={data:[{name:q.params.serverName,tools:Object.fromEntries(['read_canvas','get_asset','confirm_download','preview_canvas_edits','update_canvas'].map(t=>[t,{}]))}]};
 if(q.method==='mcpServer/tool/call') {
  const {tool,arguments:a}=q.params;appendFileSync(process.env.FIXTURE_LOG,JSON.stringify({tool,args:a})+'\n');
  if(tool==='get_asset' && a.transferableDownload) {
   const scoped=JSON.parse(process.argv.find(arg=>arg.startsWith('mcp_servers.')).split('=')[1]);
   if(scoped.join(',')!=='get_asset,confirm_download')throw Error('Unexpected download tools');
   result={isError:true,structuredContent:{error:{code:'insufficient_scope',status:403,message:'Permission unavailable'}},content:[]};
   process.stdout.write(JSON.stringify({id:q.id,result})+'\n');return;
  }
  const d=JSON.parse(readFileSync(process.env.FIXTURE_DATA));let value;
  if(tool==='read_canvas')value=a.nodeId?{projectId:'board',revision:d.revision,node:d.nodes.find(n=>n.id===a.nodeId)}:{projectId:'board',revision:d.revision,title:'Sea',scenes:d.scenes,nodes:d.nodes};
  if(tool==='get_asset')value={id:a.assetId,kind:'image',state:'ready'};
  if(tool==='preview_canvas_edits')value={projectId:'board',baseNumber:d.revision,proposalHash:'reviewed'};
  if(tool==='update_canvas'){for(const e of a.edits)if(e.type==='put_card')d.nodes[d.nodes.findIndex(n=>n.id===e.card.id)]=e.card;d.revision++;writeFileSync(process.env.FIXTURE_DATA,JSON.stringify(d));value={projectId:'board',revision:d.revision};}
  if(!value)throw Error('Unexpected provider tool '+tool);result={structuredContent:value,content:[{type:'text',text:JSON.stringify(value)},...(tool==='get_asset'?[{type:'image',mimeType:'image/png',data:'c3ludGhldGlj'}]:[])]};
 }
 process.stdout.write(JSON.stringify({id:q.id,result})+'\n');
});
`,{mode:0o700});
  const sdk=mcpSdkDirectory(),{Client}=await import(pathToFileURL(join(sdk,'client/index.js')).href),{StdioClientTransport}=await import(pathToFileURL(join(sdk,'client/stdio.js')).href);
  const workspace=join(dir,'workspace');
  const item={operation_id:'11111111-1111-4111-8111-111111111111',path:join(workspace,'assets','reviewed.mp3'),
    mime:'audio/mpeg',bytes:3,sha256:'a'.repeat(64)};
  const upload=join(workspace,'studio-library-uploads',item.operation_id);
  await mkdir(upload,{recursive:true});
  await writeFile(join(upload,'creating.json'),JSON.stringify({project_id:'project',...item}));
  await writeFile(join(upload,'completed.json'),JSON.stringify({asset_id:'22222222-2222-4222-8222-222222222222',kind:'audio'}));
  const cachedId='33333333-3333-4333-8333-333333333333', missingId='44444444-4444-4444-8444-444444444444';
  const cached=join(workspace,'canvas-media','fixture',cachedId);
  await mkdir(cached,{recursive:true});
  await writeFile(join(cached,'output.mp3'),'abc');
  await writeFile(join(cached,'original.json'),JSON.stringify({assetId:cachedId,kind:'audio',bytes:3,file:'output.mp3'}));
  await fixture(async(socket,requests)=>{
    const client=new Client({name:'packaged-bulk-qa',version:'1'});
    try {
      await client.connect(new StdioClientTransport({command:process.execPath,args:[...fixtureArgs,join(scripts,'storycraft-mcp.mjs'),'--socket',socket],env:{...process.env,FIXTURE_BIN:bin,PATH:process.platform==='win32'?process.env.PATH:bin+':'+process.env.PATH,FIXTURE_DATA:data,FIXTURE_LOG:log,STORYCRAFT_CANVAS_SERVER:'fixture',STORYCRAFT_DATA_DIR:workspace,STORYCRAFT_MCP_SDK:sdk},stderr:'pipe'}));
      const tools=await client.listTools();assert.ok(tools.tools.some(t=>t.name==='storycraft_canvas_inspect'));
      assert.ok(tools.tools.some(t=>t.name==='storycraft_library_upload_batch'));
      const reused=await client.callTool({name:'storycraft_library_upload_batch',arguments:{project_id:'project',items:[item]}});
      assert.equal(reused.isError,undefined,JSON.stringify(reused));
      assert.equal(reused.structuredContent.results[0].status,'completed');
      assert.equal(reused.structuredContent.results[0].asset_id,'22222222-2222-4222-8222-222222222222');
      assert.ok(tools.tools.some(t=>t.name==='storycraft_library_download_batch'));
      const downloaded=await client.callTool({name:'storycraft_library_download_batch',arguments:{project_id:'project',
        items:[{asset_id:cachedId,max_bytes:3},{asset_id:missingId,max_bytes:3},{asset_id:item.operation_id,max_bytes:3}],concurrency:1}});
      assert.equal(downloaded.isError,undefined,JSON.stringify(downloaded));
      assert.equal(downloaded.structuredContent.dispatch_stopped,'studio_permission_required');
      assert.deepEqual(downloaded.structuredContent.results.map(row=>row.status),['completed','error','not_started']);
      assert.equal(downloaded.structuredContent.results[0].sha256,'ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad');
      const guide=await client.callTool({name:'storycraft_agent_reference',arguments:{topic:'workflows'}});
      assert.equal(guide.isError,undefined,JSON.stringify(guide));
      assert.match(guide.structuredContent.guide,/canvas\.inspect/);
      const inspect=await client.callTool({name:'storycraft_canvas_inspect',arguments:{project_id:'project',canvas_id:'board',node_ids:['shot'],previews:[{node_id:'sheet',asset_id:'chosen-sheet'}]}});
      assert.equal(inspect.isError,undefined,JSON.stringify(inspect));assert.equal(inspect.structuredContent.references[0].selections.image.assetId,'chosen-sheet');
      assert.equal(inspect.content.filter(c=>c.type==='image').length,1);assert.equal(inspect.structuredContent.preview_content,undefined);
      const params={project_id:'project',canvas_id:'board',base_revision:1,operation_id:'11111111-1111-4111-8111-111111111111',edits:[{type:'put_card',card:{...raw.nodes[1],prompt:'@cast grips the rail.'}}]};
      const invalid={...params,operation_id:params.operation_id+':retry'};
      const invalidPreview=await client.callTool({name:'storycraft_canvas_preview_edits',arguments:invalid});
      assert.equal(invalidPreview.isError,true);
      assert.match(invalidPreview.content[0].text,/UUID/);
      const invalidApply=await client.callTool({name:'storycraft_command',arguments:{
        method:'canvas.apply_edits',params:{...invalid,proposal_hash:'reviewed'}
      }});
      assert.equal(invalidApply.isError,true);
      assert.match(invalidApply.content[0].text,/UUID/);
      const preview=await client.callTool({name:'storycraft_canvas_preview_edits',arguments:params});assert.equal(preview.isError,undefined,JSON.stringify(preview));
      const apply=await client.callTool({name:'storycraft_canvas_apply_edits',arguments:{...params,proposal_hash:preview.structuredContent.proposal_hash}});assert.equal(apply.isError,undefined,JSON.stringify(apply));assert.equal(apply.structuredContent.cached,true);
      const card=project.board_library.boards[0].cards.find(c=>c.id==='shot');assert.equal(card.text,'@cast grips the rail.');assert.equal(card.selected_asset,'prior-take');assert.equal(card.local_shot,'native-shot');assert.equal(card.runs[0].run_id,'prior-run');
      assert.equal(project.shots[0].video_asset,'keep-local');assert.equal(requests.filter(r=>r.method==='canvas.import_board').length,1);
      const calls=(await readFile(log,'utf8')).trim().split('\n').map(JSON.parse);
      assert.deepEqual(calls.filter(c=>['preview_canvas_edits','update_canvas'].includes(c.tool))
        .map(c=>[c.tool,c.args.operationId]),[
        ['preview_canvas_edits',params.operation_id],['update_canvas',params.operation_id]
      ]);
      assert.deepEqual(calls.filter(c=>c.args.transferableDownload).map(c=>c.args.assetId),[missingId]);
      assert.equal(calls.filter(c=>c.tool==='read_canvas').length,4);assert.equal(calls.filter(c=>c.tool==='update_canvas').length,1);assert.ok(!calls.some(c=>['generate','run_canvas'].includes(c.tool)));
    } finally {await client.close();}
  },project);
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

test('official SDK continues a saved synthetic run without exposing a new-purchase tool',async t=>{
  const dir=await mkdtemp(join(tmpdir(),'storycraft-resume-sdk-'));t.after(()=>rm(dir,{recursive:true,force:true}));
  const bin=join(dir,'bin');await mkdir(bin);
  const data=join(dir,'provider.json'),log=join(dir,'calls.jsonl');
  await writeFile(data,JSON.stringify({projectId:'board',run:{id:'saved-run',state:'active',maxCredits:1,
    steps:[{key:'shot:video',state:'pending',requestId:null,outputIds:[]}]}}));
  await writeFile(join(bin,'codex'),'#!'+process.execPath+'\n'+String.raw`
import {createInterface} from 'node:readline';
import {readFileSync,writeFileSync,appendFileSync} from 'node:fs';
createInterface({input:process.stdin}).on('line',line=>{
 const q=JSON.parse(line);if(q.id==null)return;let result={};
 if(q.method==='thread/start')result={thread:{id:'synthetic'}};
 if(q.method==='mcpServerStatus/list')result={data:[{name:q.params.serverName,tools:{get_canvas_run:{},resume_canvas_submissions:{}}}]};
 if(q.method==='mcpServer/tool/call') {
  const {tool,arguments:a}=q.params;appendFileSync(process.env.FIXTURE_LOG,JSON.stringify({tool,args:a})+'\n');
  if(!['get_canvas_run','resume_canvas_submissions'].includes(tool))throw Error('No new purchase tool is available');
  const d=JSON.parse(readFileSync(process.env.FIXTURE_DATA));
  if(a.projectId!==d.projectId||a.runId!==d.run.id)throw Error('Wrong durable identity');
  if(tool==='resume_canvas_submissions') {
   Object.assign(d.run.steps[0],{state:'submitted',requestId:'same-step-request'});
   writeFileSync(process.env.FIXTURE_DATA,JSON.stringify(d));
  }
  result={structuredContent:d,content:[{type:'text',text:JSON.stringify(d)}]};
 }
 process.stdout.write(JSON.stringify({id:q.id,result})+'\n');
});
`,{mode:0o700});
  const quote={projectId:'board',nodeId:'shot',mode:'node',target:'shot:video',fresh:true,waiting:0,
    maxCredits:1,steps:[{key:'shot:video'}],detail:{credits:1,steps:[{key:'shot:video'}]}};
  const state={project_id:'project',batch_id:'batch',now_ms:0,entries:[{canvas_id:'board',node_id:'shot',
    run:{operation:'saved-provider-operation',run_id:'saved-run',status:'submitted',outputs:[],
      batch:{approved_quote:quote,concurrency:1,next_check_ms:0,error:''}}}]};
  const sdk=mcpSdkDirectory(),{Client}=await import(pathToFileURL(join(sdk,'client/index.js')).href),
    {StdioClientTransport}=await import(pathToFileURL(join(sdk,'client/stdio.js')).href);
  await fixture(async(socket,requests)=>{
    let client=new Client({name:'resume-sdk-qa',version:'1'});
    const transport=()=>new StdioClientTransport({command:process.execPath,
      args:[...fixtureArgs,fileURLToPath(new URL('./storycraft-mcp.mjs',import.meta.url)),'--socket',socket],
      env:{...process.env,FIXTURE_BIN:bin,PATH:process.platform==='win32'?process.env.PATH:bin+':'+process.env.PATH,FIXTURE_DATA:data,FIXTURE_LOG:log,
        STORYCRAFT_CANVAS_SERVER:'fixture',STORYCRAFT_DATA_DIR:dir,STORYCRAFT_MCP_SDK:sdk},stderr:'pipe'});
    try {
      await client.connect(transport());
      const args={project_id:'project',batch_id:'batch',provider_operation_ids:['saved-provider-operation']};
      const invalid=await client.callTool({name:'storycraft_canvas_resume_batch',arguments:args});
      assert.equal(invalid.isError,true);assert.equal(requests.length,0);
      for(let i=0;i<2;i++) {
        const result=await client.callTool({name:'storycraft_canvas_resume_batch',arguments:{...args,confirm:true}});
        assert.equal(result.isError,undefined,JSON.stringify(result));
        assert.equal(result.structuredContent.entries[0].run_id,'saved-run');
        assert.equal(result.structuredContent.continuations[0].continued,i===0);
      }
      const stale=JSON.parse(await readFile(data,'utf8'));
      Object.assign(stale.run.steps[0],{state:'pending',requestId:null});
      await writeFile(data,JSON.stringify(stale));
      await client.close();
      client=new Client({name:'resume-sdk-restart-qa',version:'1'});
      await client.connect(transport());
      const replay=await client.callTool({name:'storycraft_canvas_resume_batch',arguments:{...args,confirm:true}});
      assert.equal(replay.isError,undefined,JSON.stringify(replay));
      assert.equal(replay.structuredContent.continuations[0].reason,'continuation_already_attempted');
      const calls=(await readFile(log,'utf8')).trim().split('\n').map(JSON.parse);
      assert.equal(calls.filter(c=>c.tool==='resume_canvas_submissions').length,1);
      assert.ok(calls.every(c=>c.args.runId==='saved-run'&&c.args.projectId==='board'));
      assert.equal(state.entries[0].run.operation,'saved-provider-operation');
    } finally {await client.close();}
  },undefined,(q,fallback)=>{
    if(q.method==='canvas.batch_get')return structuredClone(state);
    assert.equal(q.method,'canvas.batch_record');assert.equal(q.params.run_id,'saved-run');
    state.entries[0].run.status=q.params.status;return {recorded:true};
  });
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
  const resume=tools.find(t=>t.name==='storycraft_canvas_resume_batch').inputSchema;
  assert.equal(resume.properties.provider_operation_ids.maxItems,8);
  assert.equal(resume.properties.confirm.const,true);
  assert.ok(!resume.properties.maxCredits&&!resume.properties.approved_batch);
});

test('bulk authoring tools expose bounded scopes and explicit revision/proposal identities',()=>{
  const inspect=tools.find(t=>t.name==='storycraft_canvas_inspect').inputSchema;
  assert.equal(inspect.properties.node_ids.maxItems,8);assert.ok(!inspect.properties.confirm);
  const apply=tools.find(t=>t.name==='storycraft_canvas_apply_edits').inputSchema;
  assert.ok(apply.required.includes('operation_id'));assert.ok(apply.required.includes('proposal_hash'));
  assert.equal(apply.properties.edits.maxItems,30);
  const select=tools.find(t=>t.name==='storycraft_canvas_select_outputs').inputSchema;
  assert.equal(select.properties.selections.maxItems,8);
  assert.ok(tools.some(t=>t.name==='storycraft_canvas_sync'));
});

test('Canvas schemas require UUIDs for Studio operations and retain native string IDs',()=>{
  const operationId = name=>tools.find(t=>t.name==='storycraft_'+name).inputSchema.properties.operation_id;
  for(const name of ['canvas_create','canvas_add_concept_reference','canvas_preview_edits','canvas_apply_edits',
    'canvas_select_outputs','canvas_run_node']) assert.equal(operationId(name).format,'uuid',name);
  for(const name of ['canvas_load','canvas_sync','canvas_import_board','canvas_recover_run','canvas_run_batch',
    'concepts_create']) assert.equal(operationId(name).format,undefined,name);
});

test('Library download batch advertises strict exact IDs, per-item limits and bounded concurrency',()=>{
  const {inputSchema}=tools.find(t=>t.name==='storycraft_library_download_batch');
  assert.deepEqual(inputSchema.required,['project_id','items']);
  assert.equal(inputSchema.additionalProperties,false);
  const {items,concurrency}=inputSchema.properties;
  assert.equal(items.minItems,1);
  assert.equal(items.maxItems,8);
  assert.equal(items.items.additionalProperties,false);
  assert.deepEqual(items.items.required,['asset_id','max_bytes']);
  const props=items.items.properties;
  assert.deepEqual(props.max_bytes,{type:'integer',minimum:1,maximum:512*1024*1024});
  const id=new RegExp(props.asset_id.pattern);
  assert.match('asset:1234ABCD-1234-1234-1234-1234ABCD1234',id);
  assert.doesNotMatch('asset:arbitrary-id',id);
  assert.deepEqual(concurrency,{type:'integer',minimum:1,maximum:4,default:2});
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
