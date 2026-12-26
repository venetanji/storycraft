import './fixtures/windows-codex.mjs';
import test from 'node:test';
import assert from 'node:assert/strict';
import {mkdtemp,writeFile,readFile,chmod,rm} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {decodeStudioReply,studioConfigOverride,studioClientCwd,studioToolsReady,withStudioCanvas} from './studio-canvas-client.mjs';

test('Studio scoping preserves the registered HTTP or stdio transport and OAuth owner',()=>{
  const cfg=studioConfigOverride('bfl-studio',['read_canvas','run_canvas']);
  assert.equal(cfg,'mcp_servers.bfl-studio.enabled_tools=["read_canvas","run_canvas"]');
  assert.doesNotMatch(cfg,/\b(url|command|args|env|bearer_token|oauth)\s*=/);
});
test('server names cannot escape their configuration key',()=>{
  for(const name of ['','bfl.studio','bfl-studio\nurl','server={url="elsewhere"}']) {
    assert.throws(()=>studioConfigOverride(name,['read_canvas']),/Invalid Studio/);
  }
});
test('client and ephemeral read-only thread resolve the approved project registrations',()=>{
  assert.equal(studioClientCwd({},'/project'),'/project');
  assert.equal(studioClientCwd({STORYCRAFT_STUDIO_CWD:'/approved/project'},'/source'),'/approved/project');
});

test('Studio tool errors retain their origin and structured status for the adapter',()=>{
  assert.throws(()=>decodeStudioReply({isError:true,structuredContent:{error:{message:'provider text',code:9,status:429}}}),
    {message:'provider text',studioSource:'tool_result',studioCode:9,studioHttpStatus:429});
  assert.throws(()=>decodeStudioReply({content:[{text:'invalid JSON'}]}),{studioSource:'invalid_reply'});
  const preview={content:[{type:'image',data:'abc'}]};
  assert.equal(decodeStudioReply(preview,true),preview);
});

test('an initializing selected server can publish tools after its first catalog reply',async()=>{
  const allowed=['read_canvas','preview_canvas_edits'];
  const replies=[{data:[]},{data:[{name:'studio',tools:{read_canvas:{}}}]},
    {data:[{name:'studio',authStatus:'oAuth',tools:Object.fromEntries(allowed.map(name=>[name,{}]))}]}];
  const calls=[],pauses=[];
  const result=await studioToolsReady(async(method,args)=>{
    calls.push({method,args});return replies.shift();
  },'thread','studio',allowed,{pause:async ms=>pauses.push(ms)});
  assert.deepEqual(Object.keys(result.tools),allowed);
  assert.equal(calls.length,3);
  assert(calls.every(call=>call.method==='mcpServerStatus/list' && call.args.threadId==='thread' &&
    call.args.serverName==='studio' && call.args.detail==='toolsAndAuthOnly'));
  assert.deepEqual(pauses,[100,250]);
});

test('a persistent missing catalog stays bounded and cannot borrow another registration',async()=>{
  let reads=0;const pauses=[];
  await assert.rejects(studioToolsReady(async()=>{
    reads++;return {data:[{name:'other',tools:{preview_canvas_edits:{}}},{name:'studio',tools:{read_canvas:{}}}]};
  },'thread','studio',['preview_canvas_edits'],{delays:[0,0],pause:async ms=>pauses.push(ms)}),
  /must expose preview_canvas_edits/);
  assert.equal(reads,3);
  assert.deepEqual(pauses,[0,0]);
});

test('authentication, discovery and transport failures stop catalog waits immediately',async()=>{
  const failure=Object.assign(Error('transport stopped'),{studioSource:'transport_disconnected'});
  const cases=[
    [{data:[{name:'studio',authStatus:'notLoggedIn',tools:{}}]},/sign-in required/],
    [{data:[{name:'studio',authStatus:'unknown',runtimeStatus:'authenticationRequired',tools:{}}]},/sign-in required/],
    [{data:[{name:'studio',tools:{},toolsError:'Private endpoint details'}]},{
      message:'Studio could not discover the configured tool catalog.'
    }],
    [{},/unreadable tool catalog/],
    [failure,error=>error===failure],
  ];
  for(const [reply,expected] of cases) {
    let reads=0,pauses=0;
    await assert.rejects(studioToolsReady(async()=>{
      reads++;if(reply===failure)throw failure;return reply;
    },'thread','studio',['read_canvas'],{pause:async()=>pauses++}),expected);
    assert.equal(reads,1);
    assert.equal(pauses,0);
  }
});

test('the stdio client waits for its scoped catalog before invoking work once',async t=>{
  const dir=await mkdtemp(join(tmpdir(),'storycraft-catalog-ready-'));
  t.after(()=>rm(dir,{recursive:true,force:true,maxRetries:10}));
  const log=join(dir,'rpc.jsonl'),binary=join(dir,'codex');
  await writeFile(binary,`#!${process.execPath}
import {appendFileSync} from 'node:fs';
import {createInterface} from 'node:readline';
let catalogs=0;
createInterface({input:process.stdin}).on('line',line=>{
 const q=JSON.parse(line);if(q.id==null)return;
 appendFileSync(process.env.STORYCRAFT_CATALOG_FIXTURE_LOG,JSON.stringify({method:q.method,params:q.params})+'\\n');
 let result;
 if(q.method==='initialize') result={};
 else if(q.method==='thread/start') result={thread:{id:'fixture-thread'}};
 else if(q.method==='mcpServerStatus/list') {
  catalogs++;result={data:catalogs===1?[]:[{name:'fixture',authStatus:'oAuth',tools:{read_canvas:{},preview_canvas_edits:{}}}]};
 } else if(q.method==='mcpServer/tool/call') {
  if(catalogs!==2||q.params.tool!=='preview_canvas_edits')throw Error('Work ran before ready or changed tool scope');
  result={structuredContent:{reviewed:true}};
 } else throw Error('Unexpected method '+q.method);
 process.stdout.write(JSON.stringify({id:q.id,result})+'\\n');
});
`);
  await chmod(binary,0o700);
  const names=['PATH','STORYCRAFT_STUDIO_CWD','STORYCRAFT_CATALOG_FIXTURE_LOG'];
  const before=Object.fromEntries(names.map(name=>[name,process.env[name]]));
  t.after(()=>{for(const name of names)if(before[name]===undefined)delete process.env[name];else process.env[name]=before[name];});
  if (process.platform !== 'win32') process.env.PATH=dir+':'+process.env.PATH;
  process.env.STORYCRAFT_STUDIO_CWD=dir;
  process.env.STORYCRAFT_CATALOG_FIXTURE_LOG=log;
  let works=0;
  const result=await withStudioCanvas('fixture',async call=>{
    works++;return call('preview_canvas_edits',{projectId:'fixture-board'});
  },{tools:['read_canvas','preview_canvas_edits']});
  assert.deepEqual(result,{reviewed:true});
  assert.equal(works,1);
  const calls=(await readFile(log,'utf8')).trim().split('\n').map(JSON.parse);
  assert.deepEqual(calls.map(call=>call.method),['initialize','thread/start','mcpServerStatus/list',
    'mcpServerStatus/list','mcpServer/tool/call']);
  assert.deepEqual(calls.at(-1).params.arguments,{projectId:'fixture-board'});
});

test('Studio sign-in uses the project thread and waits for its refreshed tool catalog',async t=>{
  const dir=await mkdtemp(join(tmpdir(),'storycraft-project-oauth-'));
  t.after(()=>rm(dir,{recursive:true,force:true,maxRetries:10}));
  const server='bfl-studio-canvas',threadId='project-thread',tools=['get_asset'];
  const scopes='models:read library:read media:preview media:download generations:read generations:prepare generations:submit generations:run canvas:read canvas:write canvas:run';
  const url=new URL('https://bfl-studio.preview.bfl.ai/oauth/authorize');
  url.searchParams.set('redirect_uri','http://127.0.0.1:8420/callback');
  url.searchParams.set('code_challenge_method','S256');
  url.searchParams.set('scope',scopes);
  const binary=join(dir,'codex');
  await writeFile(binary,`#!${process.execPath}
import assert from 'node:assert/strict';
import {createInterface} from 'node:readline';
const server=${JSON.stringify(server)},threadId=${JSON.stringify(threadId)};
const tools=${JSON.stringify(tools)},project=${JSON.stringify(dir)};
assert.equal(process.cwd(),project);
assert.deepEqual(process.argv.slice(2),['-c','mcp_servers.'+server+'.enabled_tools='+JSON.stringify(tools),
 'app-server','--listen','stdio://']);
const send=message=>process.stdout.write(JSON.stringify(message)+'\\n');
let initialized=false,hasProjectThread=false,runtimeDirty=false,credentialsReloaded=false;
createInterface({input:process.stdin}).on('line',line=>{
 const q=JSON.parse(line);
 const reply=result=>send({id:q.id,result});
 if(q.method==='initialize')return reply({});
 if(q.method==='initialized'){initialized=true;return;}
 if(q.method==='thread/start'){
  assert(initialized && !hasProjectThread);
  assert.equal(q.params.cwd,project);
  hasProjectThread=true;
  return reply({thread:{id:threadId}});
 }
 if(q.method==='mcpServer/oauth/login'){
  if(!hasProjectThread || !q.params.threadId){
   return send({id:q.id,error:{code:-32603,message:'failed to reload config: invalid transport'}});
  }
  assert.deepEqual(q.params,{name:server,threadId,scopes:${JSON.stringify(scopes.split(" "))},timeoutSecs:150});
  reply({loginId:'fixture-login',authorizationUrl:${JSON.stringify(url.href)}});
  // Codex invalidates thread MCP runtimes before publishing login success.
  runtimeDirty=true;
  send({method:'mcpServer/oauthLogin/completed',params:{name:server,threadId,loginId:'fixture-login',success:true}});
  return;
 }
 if(q.method==='mcpServerStatus/list'){
  assert.equal(q.params.threadId,threadId);
  assert.equal(q.params.serverName,server);
  assert.equal(q.params.detail,'toolsAndAuthOnly');
  if(runtimeDirty){
   credentialsReloaded=true;
   runtimeDirty=false;
  }
  return reply({data:[credentialsReloaded
   ? {name:server,authStatus:'oAuth',tools:{get_asset:{}}}
   : {name:server,authStatus:'notLoggedIn',tools:{}}]});
 }
 assert.equal(q.method,'mcpServer/tool/call');
 assert.deepEqual(q.params,{threadId,server,tool:'get_asset',arguments:{assetId:'fixture-asset'}});
 assert(credentialsReloaded);
 reply({structuredContent:{id:'fixture-asset'}});
});
`);
  await chmod(binary,0o700);
  const before={PATH:process.env.PATH,STORYCRAFT_STUDIO_CWD:process.env.STORYCRAFT_STUDIO_CWD};
  t.after(()=>{for(const [key,value] of Object.entries(before))if(value===undefined)delete process.env[key];else process.env[key]=value;});
  if (process.platform !== 'win32') process.env.PATH=dir+':'+process.env.PATH;
  process.env.STORYCRAFT_STUDIO_CWD=dir;
  const authorizationLinks=[];
  const result=await withStudioCanvas(server,async call=>{
    await assert.rejects(call('generate',{}),/Unsupported canvas tool/);
    return call('get_asset',{assetId:'fixture-asset'});
  },{tools,authorize:link=>authorizationLinks.push(link)});
  assert.deepEqual(authorizationLinks,[url.href]);
  assert.deepEqual(result,{id:'fixture-asset'});
});

test('a client exit between catalog reads rejects without waiting on a new RPC timeout',async t=>{
  const dir=await mkdtemp(join(tmpdir(),'storycraft-catalog-exit-'));
  t.after(()=>rm(dir,{recursive:true,force:true,maxRetries:10}));
  const binary=join(dir,'codex');
  await writeFile(binary,`#!${process.execPath}
import {createInterface} from 'node:readline';
createInterface({input:process.stdin}).on('line',line=>{
 const q=JSON.parse(line);if(q.id==null)return;
 let result;
 if(q.method==='initialize')result={};
 else if(q.method==='thread/start')result={thread:{id:'exit-thread'}};
 else if(q.method==='mcpServerStatus/list'){
  process.stdout.write(JSON.stringify({id:q.id,result:{data:[]}})+'\\n',()=>process.exit(0));return;
 }else throw Error('Work or a second catalog read ran after exit');
 process.stdout.write(JSON.stringify({id:q.id,result})+'\\n');
});
`);
  await chmod(binary,0o700);
  const before={PATH:process.env.PATH,STORYCRAFT_STUDIO_CWD:process.env.STORYCRAFT_STUDIO_CWD};
  t.after(()=>{for(const [key,value] of Object.entries(before))if(value===undefined)delete process.env[key];else process.env[key]=value;});
  if (process.platform !== 'win32') process.env.PATH=dir+':'+process.env.PATH;
  process.env.STORYCRAFT_STUDIO_CWD=dir;
  const start=Date.now();
  await assert.rejects(withStudioCanvas('fixture',()=>assert.fail('work ran after disconnect'),{tools:['read_canvas']}),
    error=>error.studioSource==='transport_disconnected');
  assert(Date.now()-start<5000,'Disconnect waited for the 90-second RPC timeout.');
});

for(const paidTool of ['run_canvas','resume_canvas_submissions'])
test(`${paidTool} waits past the general RPC deadline without dispatching again`,async t=>{
  const dir=await mkdtemp(join(tmpdir(),'storycraft-run-receipt-'));
  t.after(()=>rm(dir,{recursive:true,force:true,maxRetries:10}));
  const binary=join(dir,'codex'),log=join(dir,'tools.jsonl');
  await writeFile(binary,`#!${process.execPath}
import {appendFileSync} from 'node:fs';
import {createInterface} from 'node:readline';
createInterface({input:process.stdin}).on('line',line=>{
 const q=JSON.parse(line);if(q.id==null)return;
 const reply=result=>process.stdout.write(JSON.stringify({id:q.id,result})+'\\n');
 if(q.method==='initialize')return reply({});
 if(q.method==='thread/start')return reply({thread:{id:'fixture-thread'}});
 if(q.method==='mcpServerStatus/list')return reply({data:[{
  name:'fixture',authStatus:'oAuth',tools:{${paidTool}:{},read_canvas:{}}
 }]});
 if(q.method!=='mcpServer/tool/call')throw Error('Unexpected RPC method');
 const {tool,arguments:{receipt}}=q.params;
 appendFileSync(${JSON.stringify(log)},JSON.stringify({tool,receipt})+'\\n');
 if(receipt==='delayed')setTimeout(()=>reply({structuredContent:{runId:'fixture-run'}}),25);
 if(receipt==='barrier')reply({structuredContent:{read:true}});
});
`);
  await chmod(binary,0o700);
  const override='STORYCRAFT_STUDIO_RUN_CANVAS_TIMEOUT_MS';
  const names=['PATH','STORYCRAFT_STUDIO_CWD',override];
  const before=Object.fromEntries(names.map(name=>[name,process.env[name]]));
  t.after(()=>{for(const name of names)if(before[name]===undefined)delete process.env[name];else process.env[name]=before[name];});
  if (process.platform !== 'win32') process.env.PATH=dir+':'+process.env.PATH;
  process.env.STORYCRAFT_STUDIO_CWD=dir;
  t.mock.timers.enable({apis:['setTimeout']});
  const tools=[paidTool,'read_canvas'];
  const timedOut={studioSource:'transport_timeout'};
  for(const timeout of [330_000,360_000]) {
    if(timeout===330_000)delete process.env[override];else process.env[override]=String(timeout);
    await withStudioCanvas('fixture',async call=>{
      const delayed=call(paidTool,{receipt:'delayed'});
      t.mock.timers.tick(90_000);
      assert.deepEqual(await delayed,{runId:'fixture-run'});

      const read=assert.rejects(call('read_canvas',{receipt:'never'}),timedOut);
      t.mock.timers.tick(90_000);
      await read;

      const run=assert.rejects(call(paidTool,{receipt:'never'}),timedOut);
      let settled=false;
      run.then(()=>{settled=true;});
      t.mock.timers.tick(timeout-1);
      await Promise.resolve();
      assert.equal(settled,false);
      t.mock.timers.tick(1);
      await run;

      // The barrier proves that the child received all requests on this stream.
      assert.deepEqual(await call('read_canvas',{receipt:'barrier'}),{read:true});
    },{tools});
  }
  const calls=(await readFile(log,'utf8')).trim().split('\n').map(JSON.parse);
  const once=[
    {tool:paidTool,receipt:'delayed'},{tool:'read_canvas',receipt:'never'},
    {tool:paidTool,receipt:'never'},{tool:'read_canvas',receipt:'barrier'},
  ];
  assert.deepEqual(calls,[...once,...once]);

  process.env[override]='0';
  await assert.rejects(withStudioCanvas('fixture',()=>assert.fail('invalid timeout started work'),{tools}),
    /STORYCRAFT_STUDIO_RUN_CANVAS_TIMEOUT_MS/);
});
