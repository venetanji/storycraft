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
  t.after(()=>rm(dir,{recursive:true,force:true}));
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
  process.env.PATH=dir+':'+process.env.PATH;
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

test('a client exit between catalog reads rejects without waiting on a new RPC timeout',async t=>{
  const dir=await mkdtemp(join(tmpdir(),'storycraft-catalog-exit-'));
  t.after(()=>rm(dir,{recursive:true,force:true}));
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
  process.env.PATH=dir+':'+process.env.PATH;
  process.env.STORYCRAFT_STUDIO_CWD=dir;
  const start=Date.now();
  await assert.rejects(withStudioCanvas('fixture',()=>assert.fail('work ran after disconnect'),{tools:['read_canvas']}),
    error=>error.studioSource==='transport_disconnected');
  assert(Date.now()-start<5000,'Disconnect waited for the 90-second RPC timeout.');
});
