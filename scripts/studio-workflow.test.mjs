import test from 'node:test';
import assert from 'node:assert/strict';
import {createHash,randomUUID} from 'node:crypto';
import {mkdtemp,rm,writeFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {workflowCommand,mergeBoardEdits} from './studio-workflow.mjs';

const editOperationId='1446B475-5276-4B94-BCC3-96FF4607910E';

function fixture({count=2,loseReply=false,cacheFails=false,failRead=false}={}) {
  const group={id:'g',name:'Sea',position:{x:100,y:200},size:{width:1200,height:900},inputs:[]};
  const sheet={id:'sheet',kind:'image',name:'Klaus sheet',alias:'klaus',scene:'g',position:{x:10,y:10},inputs:[],supplied:true,selections:{image:{assetId:'exact-sheet'}}};
  const audio={id:'audio',kind:'audio',name:'Dialogue',alias:'dialogue',scene:'g',position:{x:10,y:100},inputs:[],supplied:true,selections:{audio:{assetId:'exact-mp3'}}};
  const videos=Array.from({length:count},(_,i)=>({id:'v'+i,kind:'video',name:'Shot '+i,alias:'shot-'+i,scene:'g',position:{x:20+i*300,y:350},
    inputs:['sheet','audio'],prompt:'@klaus braces. Voices from @dialogue.',camera:'Slow push.',supplied:false,
    videoSettings:{model:'flux-3-omni',resolution:'uhd',speed:'quality',mode:'references',sound:true},selections:{video:{assetId:'old-'+i}}}));
  const cards=[sheet,audio,...videos],rows=cards.map(c=>({id:c.id,kind:c.kind,name:c.name,alias:c.alias,scene:c.scene,
    xy:[100+c.position.x,200+c.position.y],inputs:c.inputs,text:c.prompt??'',selected_asset:Object.values(c.selections)[0].assetId,
    ...(c.kind==='video'?{local_shot:'native-'+c.id,runs:[{run_id:'prior-'+c.id,status:'ready'}]}:{})}));
  const board={id:'b',title:'Boats',revision:1,groups:[{id:'g',name:'Sea',xy:[100,200],size:[1200,900],inputs:[]}],cards:rows};
  const project={id:'p',shots:videos.map(c=>({id:'native-'+c.id,video_asset:'kept-local-'+c.id})),nodes:[{id:'cast',concept_kind:'Character'}],board_library:{boards:[board]}};
  let revision=1,opens=0,active=0,peak=0;
  const calls=[],localCalls=[];
  const runs=new Map([['run',{projectId:'b',run:{id:'run',state:'ready',steps:videos.map((c,i)=>({key:c.id+':video',state:'ready',outputIds:['new-'+i],requestId:'request-'+i}))}}]]);
  async function local(name,args) {
    localCalls.push({name,args:structuredClone(args)});
    if(name==='projects.get')return {project:structuredClone(project)};
    assert.equal(name,'canvas.import_board');if(cacheFails)throw Error('cache unavailable');
    project.board_library.boards[0]=structuredClone(args.board);return {imported:true};
  }
  async function studio(name,args,options) {
    calls.push({name,args:structuredClone(args)});
    assert.ok(!['generate','run_canvas'].includes(name),'authoring cannot buy a generation');
    if(name==='read_canvas') {
      if(!args.nodeId)return {projectId:'b',revision,title:'Boats',scenes:[structuredClone(group)],nodes:cards.map(c=>({id:c.id,kind:c.kind,scene:c.scene,inputs:c.inputs,alias:c.alias,selected:Object.values(c.selections??{})[0]?.assetId}))};
      if(failRead)throw Error('read unavailable');
      active++;peak=Math.max(peak,active);await new Promise(r=>setTimeout(r,3));active--;
      return {projectId:'b',revision,node:structuredClone(cards.find(c=>c.id===args.nodeId))};
    }
    if(name==='get_canvas_run')return structuredClone(runs.get(args.runId??'run'));
    if(name==='get_asset') {
      const asset={id:args.assetId,state:'ready',kind:args.assetId==='exact-mp3'?'audio':'image'};
      return options?.raw ? {structuredContent:asset,content:[{type:'image',mimeType:'image/png',data:'c3ludGhldGlj'}]} : asset;
    }
    if(name==='preview_canvas_edits')return {projectId:'b',baseNumber:revision,proposalHash:'exact-proposal',added:[],changed:args.edits.map(e=>e.card?.id??e.id),removed:[]};
    assert.equal(name,'update_canvas');assert.equal(args.baseNumber,revision);assert.equal(args.proposalHash,'exact-proposal');
    for(const e of args.edits)if(e.type==='put_card') {
      const i=cards.findIndex(c=>c.id===e.card.id);if(i<0)cards.push(structuredClone(e.card));else cards[i]=structuredClone(e.card);
    } else if(e.type==='select')cards.find(c=>c.id===e.id).selections={video:e.selection};
    revision++;if(loseReply)throw Error('accepted edit, lost response');return {projectId:'b',revision};
  }
  const deps={local,withStudio:async(work,allowed)=>{opens++;return work((name,args,options)=>{assert.ok(allowed.includes(name));return studio(name,args,options);});}};
  const invoke=(method,p={})=>workflowCommand(method,{project_id:'p',canvas_id:'b',...p},deps);
  const edits=()=>[{type:'put_card',card:{...structuredClone(cards.find(c=>c.id==='v0')),prompt:'@klaus waits. Dialogue from @dialogue.',camera:'Wide track.'}}];
  return {project,board,cards,videos,runs,calls,localCalls,deps,invoke,edits,get opens(){return opens;},get peak(){return peak;},set revision(n){revision=n;}};
}

test('one inspection returns several targets and deduplicated exact image/audio bindings in parallel',async()=>{
  const f=fixture({count:8}),result=await f.invoke('canvas.inspect',{node_ids:f.videos.map(v=>v.id)});
  assert.equal(f.opens,1);assert.equal(f.peak,4);assert.equal(result.nodes.length,8);assert.equal(result.references.length,2);
  assert.equal(f.calls.filter(c=>c.name==='read_canvas'&&c.args.nodeId==='sheet').length,1);
  assert.deepEqual(result.nodes[0].videoSettings,f.videos[0].videoSettings);
  assert.equal(result.nodes[0].camera,'Slow push.');assert.equal(result.references.find(r=>r.kind==='audio').selections.audio.assetId,'exact-mp3');
  assert.equal(f.localCalls.filter(c=>c.name!=='projects.get').length,0);
});
test('cross-canvas inspection shares one Studio client and one native project snapshot',async()=>{
  const f=fixture(),other=structuredClone(f.board);other.id='other';f.project.board_library.boards.push(other);
  const original=f.deps.withStudio;
  f.deps.withStudio=(work,allowed)=>original(call=>work(async(name,args)=>{const result=await call(name,args);return name==='read_canvas'?{...result,projectId:args.projectId}:result;}),allowed);
  const r=await f.invoke('canvas.inspect_batch',{targets:[{canvas_id:'b',node_id:'v0'},{canvas_id:'other',node_id:'v1'}]});
  assert.equal(f.opens,1);assert.equal(f.localCalls.filter(c=>c.name==='projects.get').length,1);
  assert.deepEqual(r.snapshots.map(s=>s.canvas_id),['b','other']);assert.ok(r.snapshots.every(s=>s.references.length===2));
  const before=f.opens;await assert.rejects(f.invoke('canvas.inspect_batch',{targets:[{canvas_id:'foreign',node_id:'v0'}]}),/not on a loaded/);assert.equal(f.opens,before);
});
test('cross-canvas groups overlap with one global four-RPC bound and ordered typed snapshots',{timeout:4000},async()=>{
  const f=fixture(),boards=['c0','c1','c2','c3'];
  f.project.board_library.boards=boards.map(id=>({...structuredClone(f.board),id}));
  const before=structuredClone(f.project),original=f.deps.withStudio;
  let active=0,peak=0,release;
  const overlap=new Promise(resolve=>{release=resolve;}),outlines=new Set();
  f.deps.withStudio=(work,allowed)=>original(call=>work(async(name,args,options)=>{
    active++;peak=Math.max(peak,active);
    try {
      if(name==='read_canvas'&&!args.nodeId){outlines.add(args.projectId);if(outlines.size>=2)release();await overlap;}
      await new Promise(resolve=>setTimeout(resolve,2));
      const result=await call(name,args,options);
      return ['read_canvas','get_canvas_run'].includes(name)?{...result,projectId:args.projectId}:result;
    } finally {active--;}
  }),allowed);
  const targets=[['c2','v1'],['c0','v0'],['c2','v0'],['c3','v1'],['c1','v0']].map(([canvas_id,node_id])=>({canvas_id,node_id}));
  const result=await f.invoke('canvas.inspect_batch',{targets,latest_run:true});
  assert.equal(f.opens,1);assert.equal(peak,4);assert.equal(active,0);
  assert.equal(f.localCalls.filter(c=>c.name==='projects.get').length,1);
  assert.deepEqual(result.snapshots.map(s=>s.canvas_id),['c2','c0','c3','c1']);
  assert.deepEqual(result.snapshots[0].nodes.map(n=>n.id),['v1','v0']);
  for(const snapshot of result.snapshots) {
    assert.equal(snapshot.references.find(r=>r.kind==='audio').selections.audio.assetId,'exact-mp3');
    assert.equal(snapshot.references.find(r=>r.kind==='image').selections.image.assetId,'exact-sheet');
    assert.equal(snapshot.latest_run_candidate.projectId,snapshot.canvas_id);
    assert.match(snapshot.recovery_note,/No receipt was rebound/);
    for(const nodeId of ['sheet','audio'])assert.equal(f.calls.filter(c=>c.name==='read_canvas'&&c.args.projectId===snapshot.canvas_id&&c.args.nodeId===nodeId).length,1);
  }
  assert.deepEqual(f.project,before);
  assert.ok(f.calls.every(c=>['read_canvas','get_canvas_run'].includes(c.name)));
});
for(const fault of ['transport','revision'])test(`cross-canvas ${fault} failure drains active reads and stops queued groups/references`,async()=>{
  const f=fixture(),boards=Array.from({length:8},(_,i)=>'c'+i);
  f.project.board_library.boards=boards.map(id=>({...structuredClone(f.board),id}));
  const before=structuredClone(f.project),original=f.deps.withStudio,started=[];
  let active=0,peak=0;
  f.deps.withStudio=(work,allowed)=>original(call=>work(async(name,args,options)=>{
    started.push({name,args});active++;peak=Math.max(peak,active);
    try {
      const broken=args.projectId==='c0'&&args.nodeId==='v0';
      await new Promise(resolve=>setTimeout(resolve,broken?1:8));
      if(broken&&fault==='transport')throw Error('focused read outage');
      const result=await call(name,args,options);
      return {...result,projectId:args.projectId,...(broken&&fault==='revision'?{revision:2}:{})};
    } finally {active--;}
  }),allowed);
  await assert.rejects(f.invoke('canvas.inspect_batch',{targets:boards.map(canvas_id=>({canvas_id,node_id:'v0'})),latest_run:true}),fault==='transport'?/focused read outage/:/revision changed/);
  assert.ok(peak<=4);assert.equal(active,0);assert.equal(f.opens,1);
  assert.ok(started.length<=8);
  assert.ok(started.every(c=>c.name==='read_canvas'&&(!c.args.nodeId||c.args.nodeId==='v0')));
  assert.ok(started.every(c=>['c0','c1','c2','c3'].includes(c.args.projectId)));
  assert.deepEqual(f.localCalls.map(c=>c.name),['projects.get']);assert.deepEqual(f.project,before);
});
test('a saturated cross-canvas node queue stops before releasing an invalid snapshot permit',async()=>{
  const f=fixture(),boards=['c0','c1','c2','c3'];
  f.project.board_library.boards=boards.map(id=>({...structuredClone(f.board),id}));
  const original=f.deps.withStudio,late=[];
  let invalid=false,active=0,peak=0;
  f.deps.withStudio=(work,allowed)=>original(call=>work(async(name,args,options)=>{
    if(invalid)late.push({name,args});active++;peak=Math.max(peak,active);
    try {
      const broken=args.projectId==='c0'&&args.nodeId==='v0';
      await new Promise(resolve=>setTimeout(resolve,args.nodeId&&!broken?20:1));
      const result=await call(name,args,options);
      if(broken)invalid=true;
      return {...result,projectId:args.projectId,...(broken?{revision:2}:{})};
    } finally {active--;}
  }),allowed);
  await assert.rejects(f.invoke('canvas.inspect_batch',{targets:boards.flatMap(canvas_id=>['v0','v1'].map(node_id=>({canvas_id,node_id}))),latest_run:true}),/revision changed/);
  assert.deepEqual(late,[]);assert.ok(peak<=4);assert.equal(active,0);
});
test('Studio metadata batches permit only focused reads and never forward download or purchase fields',async()=>{
  const calls=[];let opens=0;
  const deps={local:async()=>({project:{id:'p'}}),withStudio:async(work,allowed)=>{opens++;return work(async(name,args)=>{assert.ok(allowed.includes(name));calls.push({name,args});return {ok:true};});}};
  const result=await workflowCommand('studio.inspect',{project_id:'p',requests:[{id:'cast',kind:'search',query:'Klaus Margaret',media_kind:'image'},{id:'asset',kind:'asset',asset_id:'exact',transferableDownload:true},{id:'active',kind:'active',media_kind:'video'},{id:'request',kind:'generation',request_id:'known'}]},deps);
  assert.equal(opens,1);assert.equal(result.results.length,4);
  assert.deepEqual(calls.find(c=>c.name==='get_asset').args,{assetId:'exact'});
  assert.deepEqual(calls.find(c=>c.name==='get_generation').args,{requestId:'known',waitSeconds:0});
  assert.equal(calls.find(c=>c.name==='list_generations').args.state,'running');
  const before=opens;await assert.rejects(workflowCommand('studio.inspect',{project_id:'p',requests:[{id:'bad',kind:'generate'}]},deps),/focused/);assert.equal(opens,before);
  const wait={id:'wait',kind:'generation',request_id:'known',wait_seconds:45};
  await workflowCommand('studio.inspect',{project_id:'p',requests:[wait]},deps);
  assert.deepEqual(calls.at(-1).args,{requestId:'known',waitSeconds:45});
  await assert.rejects(workflowCommand('studio.inspect',{project_id:'p',requests:[{...wait,wait_seconds:61}]},deps),/0-60/);
});
test('canvas creation uses the saved UUID and caches only the acknowledged new board',async()=>{
  const calls=[],localCalls=[];
  const deps={local:async(name,args)=>{localCalls.push({name,args});return name==='projects.get'?{project:{id:'p',board_library:{boards:[]}}}:{imported:true};},
    withStudio:async(work,allowed)=>work(async(name,args)=>{assert.ok(allowed.includes(name));calls.push({name,args});return name==='create_canvas'?{projectId:'new-board'}:{projectId:'new-board',revision:0,title:'New',nodes:[],scenes:[]};})};
  const id='1446b475-5276-4b94-bcc3-96ff4607910e';
  const r=await workflowCommand('canvas.create',{project_id:'p',operation_id:id,title:'Night'},deps);
  assert.equal(r.cached,true);assert.equal(r.canvas_id,'new-board');
  assert.deepEqual(calls[0],{name:'create_canvas',args:{operationId:id,title:'Night'}});
  assert.equal(localCalls[1].name,'canvas.import_board');assert.equal(localCalls[1].args.board.id,'new-board');
});
test('canvas discovery forwards only bounded read-only pagination',async()=>{
  const calls=[];
  const deps={local:async()=>({project:{id:'p'}}),withStudio:async(work,allowed)=>work(async(name,args)=>{assert.deepEqual(allowed,['list_canvases']);calls.push({name,args});return {items:[]};})};
  await workflowCommand('studio.inspect',{project_id:'p',requests:[{id:'boards',kind:'canvases',cursor:'page',limit:25,query:'ignored',download:true}]},deps);
  assert.deepEqual(calls,[{name:'list_canvases',args:{limit:25,before:'page'}}]);
  await assert.rejects(workflowCommand('studio.inspect',{project_id:'p',requests:[{id:'boards',kind:'canvases',limit:26}]},deps),/1-25/);
});
test('recent generation inspection reads history without reusing active-only filters or retrying',async()=>{
  const calls=[];
  const deps={local:async()=>({project:{id:'p'}}),withStudio:async(work,allowed)=>work(async(name,args)=>{assert.deepEqual(allowed,['list_generations']);calls.push({name,args});return {items:[]};})};
  await workflowCommand('studio.inspect',{project_id:'p',requests:[{id:'history',kind:'recent',media_kind:'image',limit:25,cursor:'page',operationId:'ignored'}]},deps);
  assert.deepEqual(calls,[{name:'list_generations',args:{limit:25,cursor:'page',kind:'image'}}]);
});
test('audio remains searchable in Library but is rejected before unsupported generation-history calls',async()=>{
  const calls=[];let opens=0;
  const deps={local:async()=>({project:{id:'p'}}),withStudio:async(work,allowed)=>{opens++;return work(async(name,args)=>{assert.ok(allowed.includes(name));calls.push({name,args});return {items:[]};});}};
  for(const kind of ['active','recent'])await assert.rejects(workflowCommand('studio.inspect',{project_id:'p',requests:[{id:'audio',kind,media_kind:'audio'}]},deps),/use a Library search for audio/);
  assert.equal(opens,0);
  await workflowCommand('studio.inspect',{project_id:'p',requests:[{id:'audio',kind:'search',query:'Klaus dialogue',media_kind:'audio'}]},deps);
  assert.deepEqual(calls,[{name:'search_library',args:{limit:20,query:'Klaus dialogue',kind:'audio'}}]);
});
test('an existing canvas loads through the maintained reader and links as Concepts without a provider write',async()=>{
  const id='1446b475-5276-4b94-bcc3-96ff4607910e',calls=[],localCalls=[];
  const deps={local:async(name,args)=>{localCalls.push({name,args});return name==='projects.get'?{project:{id:'p',board_library:{boards:[]}}}:{imported:true};},
    withStudio:async(work,allowed)=>work(async(name,args)=>{assert.deepEqual(allowed,['read_canvas']);assert.equal(name,'read_canvas');calls.push(args);return {projectId:id,revision:2,title:'Knowledge',nodes:[],scenes:[]};})};
  const r=await workflowCommand('canvas.load',{project_id:'p',canvas_id:id,operation_id:'load',concept:true},deps);
  assert.equal(r.cached,true);assert.equal(r.cards,0);assert.ok(calls.every(c=>c.projectId===id));
  assert.equal(localCalls[1].args.concept,true);assert.equal(localCalls[1].args.board.id,id);
  const before=calls.length;await assert.rejects(workflowCommand('canvas.load',{project_id:'p',canvas_id:'a title',operation_id:'load'},deps),/exact/);assert.equal(calls.length,before);
});
test('loading preserves existing native links and reports cache failure without modifying Studio',async()=>{
  const id='1446b475-5276-4b94-bcc3-96ff4607910e',f=fixture({cacheFails:true});
  f.board.id=id;const old=f.deps.withStudio;
  f.deps.withStudio=(work,allowed)=>old(call=>work(async(name,args)=>({...await call(name,args),projectId:id})),allowed);
  const r=await f.invoke('canvas.load',{canvas_id:id,operation_id:'load'});
  assert.equal(r.cached,false);assert.equal(r.canvas_id,id);assert.match(r.cache_error,/cache unavailable/);
  const cached=f.localCalls.find(c=>c.name==='canvas.import_board').args.board;
  assert.equal(cached.cards.find(c=>c.id==='v0').local_shot,'native-v0');
  assert.equal(f.calls.filter(c=>['update_canvas','run_canvas','create_canvas'].includes(c.name)).length,0);
});
test('canvas creation refuses invalid identity before connecting and retains an acknowledged ID after read failure',async()=>{
  let opens=0,creates=0;
  const deps={local:async()=>({project:{id:'p'}}),withStudio:async work=>{opens++;return work(async name=>{if(name==='create_canvas'){creates++;return {projectId:'created-once'};}throw Error('read unavailable');});}};
  const p={project_id:'p',operation_id:'1446b475-5276-4b94-bcc3-96ff4607910e',title:'Night'};
  await assert.rejects(workflowCommand('canvas.create',{...p,operation_id:'not-a-uuid'},deps),/stable UUID/);assert.equal(opens,0);
  const r=await workflowCommand('canvas.create',p,deps);assert.equal(r.cached,false);assert.equal(r.canvas_id,'created-once');assert.equal(creates,1);assert.match(r.recovery,/do not create a replacement/);
});
test('inspection rejects duplicate/excess targets without opening Studio',async()=>{
  const f=fixture();await assert.rejects(f.invoke('canvas.inspect',{node_ids:['v0','v0']}),/Duplicate/);
  await assert.rejects(f.invoke('canvas.inspect',{node_ids:Array.from({length:9},(_,i)=>'v'+i)}),/1-8/);assert.equal(f.opens,0);
});
test('inspection previews exact bound references inline and refuses unrelated Library assets',async()=>{
  const f=fixture(),r=await f.invoke('canvas.inspect',{node_ids:['v0'],previews:[{node_id:'sheet',asset_id:'exact-sheet'}]});
  assert.equal(r.previews[0].asset_id,'exact-sheet');assert.equal(r.preview_content.filter(c=>c.type==='image').length,1);
  await assert.rejects(f.invoke('canvas.inspect',{node_ids:['v0'],previews:[{node_id:'sheet',asset_id:'unrelated'}]}),/must be selected/);
  assert.equal(f.calls.filter(c=>c.name==='get_asset').length,1);
});
test('ready Library previews can omit state when the exact typed inline image is supplied',async()=>{
  const f=fixture(),original=f.deps.withStudio;
  f.deps.withStudio=(work,allowed)=>original(call=>work(async(name,args,options)=>{const reply=await call(name,args,options);if(name==='get_asset')delete reply.structuredContent.state;return reply;}),allowed);
  const r=await f.invoke('canvas.inspect',{node_ids:['v0'],previews:[{node_id:'sheet',asset_id:'exact-sheet'}]});assert.equal(r.previews[0].inline_images,1);
});
test('inspection rejects changed revisions and does not silently return cached prompts',async()=>{
  const f=fixture();const original=f.deps.withStudio;
  f.deps.withStudio=(work,allowed)=>original(async call=>work(async(name,args)=>{const r=await call(name,args);if(args.nodeId)r.revision++;return r;}),allowed);
  await assert.rejects(f.invoke('canvas.inspect',{node_ids:['v0']}),/revision changed/);
});
test('latest run is an explicit unbound candidate and never records or resubmits an operation',async()=>{
  const f=fixture(),r=await f.invoke('canvas.inspect',{node_ids:['v0'],latest_run:true,include_references:false});
  assert.equal(r.latest_run_candidate.run.id,'run');assert.match(r.recovery_note,/No receipt was rebound/);assert.equal(r.references.length,0);
  assert.deepEqual(f.localCalls.map(c=>c.name),['projects.get']);
});
test('Canvas writes reject malformed operation UUIDs before native or Studio calls',async()=>{
  const f=fixture();
  for(const method of ['canvas.create','canvas.add_concept_reference','canvas.preview_edits','canvas.apply_edits','canvas.select_outputs']) {
    for(const operation_id of [undefined,editOperationId+':retry']) {
      await assert.rejects(f.invoke(method,{operation_id}),/stable UUID operation_id/);
    }
  }
  assert.equal(f.opens,0);
  assert.deepEqual(f.calls,[]);
  assert.deepEqual(f.localCalls,[]);
});
test('a reviewed multi-card edit applies once and updates native cache without a full reload',async()=>{
  const f=fixture(),original=structuredClone(f.project.shots),params={base_revision:1,operation_id:editOperationId,edits:f.edits()};
  const preview=await f.invoke('canvas.preview_edits',params);assert.equal(f.project.board_library.boards[0].revision,1);
  const result=await f.invoke('canvas.apply_edits',{...params,proposal_hash:preview.proposal_hash});
  assert.equal(result.cached,true);assert.equal(f.opens,2);assert.equal(f.calls.filter(c=>c.name==='update_canvas').length,1);
  assert.deepEqual(f.calls.map(c=>c.args.operationId),[editOperationId,editOperationId]);
  assert.equal(f.localCalls.find(c=>c.name==='canvas.import_board').args.operation_id,editOperationId+':cache');
  assert.equal(f.calls.filter(c=>c.name==='read_canvas').length,0);
  const card=f.project.board_library.boards[0].cards.find(c=>c.id==='v0');
  assert.equal(card.text,'@klaus waits. Dialogue from @dialogue.');assert.equal(card.selected_asset,'old-0');
  assert.deepEqual(card.inputs,['sheet','audio']);assert.equal(card.local_shot,'native-v0');assert.equal(card.runs[0].run_id,'prior-v0');
  assert.deepEqual(f.project.shots,original);
});
test('stale native revisions, missing proposal hash and cleared selections fail before write',async()=>{
  const f=fixture(),params={base_revision:0,operation_id:editOperationId,edits:f.edits(),proposal_hash:'exact-proposal'};
  await assert.rejects(f.invoke('canvas.apply_edits',params),/Sync/);
  await assert.rejects(f.invoke('canvas.apply_edits',{...params,base_revision:1,proposal_hash:''}),/proposal_hash/);
  await assert.rejects(f.invoke('canvas.preview_edits',{...params,base_revision:1,edits:[{type:'select',id:'v0',selection:null}]}),/confirm_removal/);
  assert.equal(f.opens,0);
});
test('the live Studio limit permits thirty edits and rejects thirty-one before connecting',async()=>{
  const f=fixture({count:31}),edits=f.videos.map(v=>({type:'put_card',card:{...v,prompt:'@klaus waits.'}}));
  await f.invoke('canvas.preview_edits',{base_revision:1,operation_id:editOperationId,edits:edits.slice(0,30)});
  assert.equal(f.opens,1);
  await assert.rejects(f.invoke('canvas.preview_edits',{base_revision:1,operation_id:editOperationId,edits}),/1-30/);
  assert.equal(f.opens,1);
});
test('a full Studio board fails locally without deleting existing cards or opening a client',async()=>{
  const f=fixture({count:97}),add=i=>({type:'put_card',card:{id:'new-'+i,kind:'text',name:'Note',text:'Study',position:{x:10,y:20},inputs:[]}});
  await f.invoke('canvas.preview_edits',{base_revision:1,operation_id:editOperationId,edits:[add(0)]});
  assert.equal(f.opens,1);
  await assert.rejects(f.invoke('canvas.preview_edits',{base_revision:1,operation_id:editOperationId,edits:[add(0),add(1)]}),/100-card limit/);
  assert.equal(f.opens,1);assert.equal(f.project.board_library.boards[0].cards.length,99);
});
test('lost edit reply preserves uncertainty and does not mutate native cache or retry',async()=>{
  const f=fixture({loseReply:true});await assert.rejects(f.invoke('canvas.apply_edits',{base_revision:1,operation_id:editOperationId,edits:f.edits(),proposal_hash:'exact-proposal'}),new RegExp(editOperationId+'.*no retry','i'));
  assert.equal(f.calls.filter(c=>c.name==='update_canvas').length,1);assert.equal(f.localCalls.filter(c=>c.name==='canvas.import_board').length,0);
  assert.equal(f.project.board_library.boards[0].revision,1);
});
test('accepted edit followed by failed cache import returns an honest sync-only recovery',async()=>{
  const f=fixture({cacheFails:true}),r=await f.invoke('canvas.apply_edits',{base_revision:1,operation_id:editOperationId,edits:f.edits(),proposal_hash:'exact-proposal'});
  assert.equal(r.cached,false);assert.equal(r.revision,2);assert.match(r.recovery,/do not submit the edit again/);
  assert.equal(f.calls.filter(c=>c.name==='update_canvas').length,1);
});
test('bulk output selection verifies each node, coalesces its run and uses one provider edit',async()=>{
  const f=fixture(),old=structuredClone(f.project.shots),r=await f.invoke('canvas.select_outputs',{operation_id:editOperationId,selections:[{node_id:'v0',run_id:'run',asset_id:'new-0'},{node_id:'v1',run_id:'run',asset_id:'new-1'}]});
  assert.equal(r.cached,true);assert.equal(f.opens,1);assert.equal(f.calls.filter(c=>c.name==='get_canvas_run').length,1);
  assert.equal(f.calls.filter(c=>c.name==='preview_canvas_edits').length,1);assert.equal(f.calls.filter(c=>c.name==='update_canvas').length,1);
  assert.equal(f.localCalls.filter(c=>c.name==='canvas.import_board').length,1);assert.deepEqual(f.project.shots,old);
  assert.deepEqual(f.project.board_library.boards[0].cards.filter(c=>c.kind==='video').map(c=>c.selected_asset),['new-0','new-1']);
});
test('cross-node and unfinished outputs cannot be selected',async()=>{
  const f=fixture();await assert.rejects(f.invoke('canvas.select_outputs',{operation_id:editOperationId,selections:[{node_id:'v0',run_id:'run',asset_id:'new-1'}]}),/not an output/);
  f.runs.get('run').run.steps[0].state='submitted';
  await assert.rejects(f.invoke('canvas.select_outputs',{operation_id:editOperationId,selections:[{node_id:'v0',run_id:'run',asset_id:'new-0'}]}),/not completed/);
  assert.equal(f.calls.filter(c=>c.name==='update_canvas').length,0);
});
test('native links must exist in the explicit project',async()=>{
  const f=fixture();await assert.rejects(f.invoke('canvas.preview_edits',{base_revision:1,operation_id:editOperationId,edits:f.edits(),links:[{node_id:'v0',shot_id:'foreign'}]}),/another project/);assert.equal(f.opens,0);
});
test('scene moves preserve relative positions, native media links and selection geometry',()=>{
  const f=fixture(),b=mergeBoardEdits(f.board,[{type:'put_scene',scene:{id:'g',name:'Moved sea',position:{x:500,y:600},size:{width:1200,height:900},inputs:[]}}],2);
  assert.deepEqual(b.cards.find(c=>c.id==='v0').xy,[520,950]);assert.equal(b.cards.find(c=>c.id==='v0').local_shot,'native-v0');
  assert.equal(f.board.revision,1);assert.deepEqual(f.board.groups[0].xy,[100,200]);
});
test('a full sync overlaps reads but stops starting network calls after an outage',async()=>{
  const f=fixture({count:8});f.revision=2;await f.invoke('canvas.sync',{operation_id:'sync'});assert.equal(f.opens,1);assert.equal(f.peak,4);
  const down=fixture({count:8,failRead:true});down.revision=2;await assert.rejects(down.invoke('canvas.sync',{operation_id:'sync'}),/read unavailable/);
  assert.ok(down.calls.filter(c=>c.name==='read_canvas'&&c.args.nodeId).length<=4);assert.equal(down.localCalls.filter(c=>c.name==='canvas.import_board').length,0);
});
test('an unchanged canvas needs only one outline read',async()=>{
  const f=fixture();await f.invoke('canvas.sync',{operation_id:'fast-sync'});
  assert.deepEqual(f.calls,[{name:'read_canvas',args:{projectId:'b'}}]);
});
test('an agent-created concept adds its current image once without editing takes or prompts',async t=>{
  const f=fixture();const original=structuredClone(f.project.board_library.boards[0].cards);
  const dir=await mkdtemp(join(tmpdir(),'studio-reference-'));t.after(()=>rm(dir,{recursive:true,force:true}));
  const path=join(dir,'image.png'),image='exact frozen image';await writeFile(path,image);
  f.project.assets=[{id:'local',path,kind:'Image',sha256:createHash('sha256').update(image).digest('hex'),remote_asset_id:randomUUID()}];
  f.project.nodes.push({id:'cog',title:'Merchant cog with full crew',concept_kind:'Prop',reference_name:'cog_full_crew',asset:'local'});
  const args={concept_id:'cog',operation_id:randomUUID(),expected_revision:1};
  const added=await f.invoke('canvas.add_concept_reference',args);
  assert.equal(added.cached,true);assert.equal(added.alias,'cog_full_crew');assert.equal(added.revision,2);
  const cached=f.project.board_library.boards[0].cards;
  assert.deepEqual(cached.slice(0,-1),original);
  assert.equal(cached.at(-1).selected_asset,f.project.assets[0].remote_asset_id);
  assert.equal(cached.at(-1).local_asset,'local');assert.equal(cached.at(-1).local_concept,'cog');
  assert.equal((await f.invoke('canvas.add_concept_reference',{...args,expected_revision:2})).reference_id,added.reference_id);
  assert.equal(f.calls.filter(c=>c.name==='update_canvas').length,1);
  assert.equal(f.calls.filter(c=>c.name==='read_canvas'&&c.args.nodeId).length,0);
});
