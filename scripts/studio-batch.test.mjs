import test,{after} from 'node:test';
import assert from 'node:assert/strict';
import {mkdtemp,rm} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {batchCommand} from './studio-batch.mjs';

const continuationRoot=await mkdtemp(join(tmpdir(),'storycraft-continuation-intent-'));
after(()=>rm(continuationRoot,{recursive:true,force:true}));

function fixture(count=4,{loseReply,canvases=Array(count).fill('b'),concurrency=2,observe}={}) {
  const nodes=Array.from({length:count},(_,i)=>({id:'n'+i,name:'Shot '+i,kind:'video',inputs:['sheet'],supplied:false,
    prompt:'@cast holds the rail.',camera:'Slow push.',videoSettings:{model:'flux-3-omni',resolution:'uhd',speed:'quality'},
    selections:{video:{assetId:'accepted-'+i}}}));
  const targets=nodes.map((node,i)=>({canvas_id:canvases[i],node_id:node.id}));
  const project={id:'p',board_library:{boards:[...new Set(canvases)].map(id=>({
    id,cards:nodes.filter((_,i)=>canvases[i]===id),
  }))}};
  const entries=[];const calls=[];const runs=new Map();
  const sheet={id:'sheet',kind:'image',alias:'cast',supplied:true,selected:'reviewed-cast'};
  const active=new Set();
  let now=1_000_000, opens=0,peak=0,preparedSnapshot;
  function state() {return structuredClone({project_id:'p',batch_id:'batch',entries,now_ms:now});}
  async function local(name,args) {
    calls.push({local:name,args:structuredClone(args)});
    if(name==='projects.get') return {project};
    if(name==='canvas.batch_prepare') {
      if(!preparedSnapshot) {
        for(const e of args.entries) entries.push({canvas_id:e.canvas_id,node_id:e.node_id,run:{operation:e.provider_operation_id,
          run_id:'',status:'pending',outputs:[],batch:{id:'batch',approved_quote:e.approved_quote,concurrency:args.concurrency,next_check_ms:0,error:''}}});
        preparedSnapshot=state();
      }
      return structuredClone(preparedSnapshot);
    }
    if(name==='canvas.batch_get') return state();
    const e=entries.find(e=>e.run.operation===args.provider_operation_id);
    assert.ok(e,name);
    if(name==='canvas.batch_reject') {
      assert.equal(e.run.status,'pending');e.run.status='failed';e.run.batch.error='preflight';return {};
    }
    if(name==='canvas.batch_claim') {
      const claimed=e.run.status==='pending'&&!e.run.run_id&&entries.filter(e=>e.run.status==='submission_unknown').length<e.run.batch.concurrency;
      if(claimed)e.run.status='submission_unknown';
      return {claimed};
    }
    if(name==='canvas.batch_check') {
      const due=now>=e.run.batch.next_check_ms;
      if(due)e.run.batch.next_check_ms=now+30_000;
      return {due};
    }
    if(name==='canvas.batch_record') {
      assert.notEqual(args.status,'pending','native pending is reserved for an unclaimed operation');
      if(args.unavailable)e.run.batch.error='unavailable';
      else {e.run.run_id=args.run_id;e.run.status=args.status;e.run.outputs=args.outputs;e.run.batch.error='';}
      e.run.batch.next_check_ms=now+30_000;
      return {recorded:true};
    }
    assert.fail(name);
  }
  async function studio(name,args) {
    calls.push({studio:name,args:structuredClone(args)});
    if(name==='read_canvas') return args.nodeId
      ? {projectId:args.projectId,revision:1,node:structuredClone(nodes.find(n=>n.id===args.nodeId))}
      : {projectId:args.projectId,revision:1,scenes:[],nodes:structuredClone([
        sheet,...nodes.filter((_,i)=>canvases[i]===args.projectId)
      ])};
    if(name==='quote_canvas') return {projectId:args.projectId,revision:1,quote:'quote/'+args.target,credits:1,readyCredits:1,waiting:0,
      steps:[{key:args.target,state:'pending'}]};
    if(name==='run_canvas') {
      const e=entries.find(e=>e.run.operation===args.operationId);
      assert.equal(e.run.status,'submission_unknown','paid call requires a saved uncertainty record');
      assert.equal(args.projectId,e.canvas_id);
      assert.equal(args.target,e.node_id+':video');
      assert.equal(args.operationId,e.run.operation);
      assert.equal(args.fresh,true);assert.equal(args.maxCredits,1);
      assert.ok(!active.has(e.canvas_id),'synthetic provider rejects simultaneous writes to one canvas');
      active.add(e.canvas_id);peak=Math.max(peak,active.size);
      observe?.(1);
      try {await new Promise(resolve=>setTimeout(resolve,15));}
      finally {active.delete(e.canvas_id);observe?.(-1);}
      const id='run-'+e.node_id;
      runs.set(id,{projectId:e.canvas_id,run:{id,state:'active',maxCredits:1,steps:[{key:args.target,state:'submitted',requestId:'request-'+e.node_id,outputIds:[]}]}});
      if(e.node_id===loseReply)throw Error('accepted, response lost');
      return {run:{id,state:'active'}};
    }
    if(name==='get_canvas_run')return structuredClone(runs.get(args.runId));
    assert.fail(name);
  }
  const deps={local,root:continuationRoot,withStudio:async work=>{opens++;return work(studio);}};
  const quote=()=>batchCommand('canvas.quote_batch',{project_id:'p',targets,concurrency},deps);
  const run=approved=>batchCommand('canvas.run_batch',{project_id:'p',operation_id:'batch',confirm:true,approved_batch:approved},deps);
  const status=extra=>batchCommand('canvas.batch_status',{project_id:'p',batch_id:'batch',...extra},deps);
  return {quote,run,status,deps,targets,entries,calls,runs,nodes,sheet,get opens(){return opens;},get peak(){return peak;},advance(ms){now+=ms;}};
}

async function continuationFixture(count=2,options={}) {
  const f=fixture(count,options);
  await f.run(await f.quote());
  for(const r of f.runs.values())Object.assign(r.run.steps[0],{state:'pending',requestId:null,outputIds:[]});
  const original=f.deps.withStudio;let active=0,peak=0;
  f.deps.withStudio=(work,allowed)=>{
    assert.deepEqual(allowed,['get_canvas_run','resume_canvas_submissions']);
    return original(call=>work(async(name,args)=>{
      if(name!=='resume_canvas_submissions')return call(name,args);
      f.calls.push({studio:name,args:structuredClone(args)});active++;peak=Math.max(peak,active);
      try {
        await new Promise(resolve=>setTimeout(resolve,5));
        const r=f.runs.get(args.runId);assert.equal(r.projectId,args.projectId);
        Object.assign(r.run.steps[0],{state:'submitted',requestId:'resumed-'+args.runId});
        return structuredClone(r);
      } finally {active--;}
    }));
  };
  const resume=extra=>batchCommand('canvas.resume_batch',{project_id:'p',batch_id:'batch',confirm:true,
    provider_operation_ids:f.entries.map(e=>e.run.operation),...extra},f.deps);
  return {...f,resume,get continuationPeak(){return peak;}};
}

test('approved pending shells continue with their original run/step IDs and saved budget',async()=>{
  const f=await continuationFixture(3,{canvases:['a','b','c']});
  const frozen=structuredClone(f.entries.map(e=>e.run.batch.approved_quote));
  const paidBefore=f.calls.filter(c=>c.studio==='run_canvas').length;
  const result=await f.resume();
  assert.equal(result.continuations.length,3);assert.ok(result.continuations.every(r=>r.continued));
  assert.equal(f.calls.filter(c=>c.studio==='run_canvas').length,paidBefore);
  assert.deepEqual(f.entries.map(e=>e.run.batch.approved_quote),frozen);
  assert.ok(f.entries.every(e=>e.run.run_id==='run-'+e.node_id));
  assert.deepEqual(result.continuations.map(r=>r.provider_operation_id),f.entries.map(e=>e.run.operation));
  for(const c of f.calls.filter(c=>c.studio==='resume_canvas_submissions'))
    assert.deepEqual(Object.keys(c.args).sort(),['projectId','runId']);
  const before=f.calls.filter(c=>c.studio==='resume_canvas_submissions').length;
  await f.resume();assert.equal(f.calls.filter(c=>c.studio==='resume_canvas_submissions').length,before);
});

test('continuation serializes shared canvases and respects saved batch concurrency',async()=>{
  const f=await continuationFixture(4,{canvases:['a','a','b','c'],concurrency:2});
  await f.resume();assert.equal(f.continuationPeak,2);
});
test('concurrent continuation callers recheck the same run under the canvas writer lock',async()=>{
  const f=await continuationFixture(1);
  const results=await Promise.all([f.resume(),f.resume()]);
  assert.equal(f.calls.filter(c=>c.studio==='resume_canvas_submissions').length,1);
  assert.equal(results.flatMap(r=>r.continuations).filter(r=>r.continued).length,1);
});

for(const fault of ['unbound','unconfirmed','duplicate','foreign','budget','scope','identity'])
test(`invalid continuation ${fault} never dispatches a provider write`,async()=>{
  const f=await continuationFixture();let extra={};
  if(fault==='unbound')f.entries[0].run.run_id='';
  if(fault==='unconfirmed')extra.confirm=false;
  if(fault==='duplicate')extra.provider_operation_ids=Array(2).fill(f.entries[0].run.operation);
  if(fault==='foreign')extra.provider_operation_ids=['foreign'];
  if(fault==='budget')f.runs.get('run-n1').run.maxCredits=2;
  if(fault==='scope')f.runs.get('run-n1').run.steps.push({key:'other:video',state:'pending'});
  if(fault==='identity')f.runs.get('run-n1').projectId='foreign';
  await assert.rejects(f.resume(extra));
  assert.equal(f.calls.filter(c=>c.studio==='resume_canvas_submissions').length,0);
});

test('a lost continuation reply preserves the bound run for read-only recovery',async()=>{
  const f=await continuationFixture(1),original=f.deps.withStudio;
  f.deps.withStudio=(work,allowed)=>original(call=>work(async(name,args)=>{
    const result=await call(name,args);
    if(name==='resume_canvas_submissions')throw Error('accepted; connection lost');
    return result;
  }),allowed);
  const result=await f.resume();
  assert.equal(result.continuations[0].recovery_required,true);
  assert.equal(f.entries[0].run.run_id,'run-n0');
  assert.equal(f.calls.filter(c=>c.studio==='resume_canvas_submissions').length,1);
  await f.resume();assert.equal(f.calls.filter(c=>c.studio==='resume_canvas_submissions').length,1);
});
test('lost acceptance with stale pending readbacks is held by durable intent across new callers',async()=>{
  const f=await continuationFixture(1),original=f.deps.withStudio;
  f.deps.withStudio=(work,allowed)=>original(call=>work(async(name,args)=>{
    const result=await call(name,args);
    if(name==='resume_canvas_submissions') {
      Object.assign(f.runs.get(args.runId).run.steps[0],{state:'pending',requestId:null});
      throw Error('accepted; delayed request visibility and lost reply');
    }
    return result;
  }),allowed);
  const first=await f.resume();assert.equal(first.continuations[0].recovery_required,true);
  const later=await batchCommand('canvas.resume_batch',{project_id:'p',batch_id:'batch',confirm:true,
    provider_operation_ids:[f.entries[0].run.operation]},{...f.deps});
  assert.equal(later.continuations[0].continued,false);
  assert.equal(later.continuations[0].reason,'continuation_already_attempted');
  assert.equal(f.calls.filter(c=>c.studio==='resume_canvas_submissions').length,1);
  assert.equal(f.entries[0].run.run_id,'run-n0');
});

test('a mixed batch with a dangling video alias requests no provider quotes',async()=>{
  const f=fixture(3,{canvases:['b','b','c']});
  f.nodes[1].inputs=[];
  await assert.rejects(f.quote(),/Video node n1 needs connected media for @cast/);
  assert.equal(f.calls.filter(c=>c.studio==='quote_canvas').length,0);
});

test('targets share one fresh outline per canvas for each quote and run',async()=>{
  const f=fixture(4,{canvases:['b','b','c','b']});
  const outlines=()=>f.calls.filter(c=>c.studio==='read_canvas'&&!c.args.nodeId).map(c=>c.args.projectId).sort();
  const approved=await f.quote();
  assert.deepEqual(outlines(),['b','c']);
  assert.equal((await f.run(approved)).counts.active,4);
  assert.deepEqual(outlines(),['b','b','c','c']);
});

test('mismatched outline and node revisions stop batch quote preflight',async()=>{
  const f=fixture(2);
  const original=f.deps.withStudio;
  f.deps.withStudio=work=>original(call=>work(async(name,args)=>{
    const reply=await call(name,args);
    return name==='read_canvas'&&!args.nodeId?{...reply,revision:2}:reply;
  }));
  await assert.rejects(f.quote(),/revision changed during video reference validation/);
  assert.equal(f.calls.filter(c=>c.studio==='read_canvas'&&!c.args.nodeId).length,1);
  assert.equal(f.calls.filter(c=>c.studio==='quote_canvas').length,0);
});

test('run reads current aliases before any paid claim, even when an old quote has the same revision',async()=>{
  const f=fixture(2);const quote=await f.quote();
  f.sheet.alias='reviewed-cast';
  const result=await f.run(quote);
  assert.equal(result.counts.failed,2);
  assert.equal(f.calls.filter(c=>c.local==='canvas.batch_claim').length,0);
  assert.equal(f.calls.filter(c=>c.studio==='run_canvas').length,0);
});

test('a confirmed batch orders writes per canvas and overlaps independent canvases without starving them',async()=>{
  const f=fixture(8,{canvases:['b','b','b','c','d','b','c','d']});
  const before=structuredClone(f.nodes);const q=await f.quote();
  assert.equal(q.entries.length,8);assert.equal(q.maxCredits,8);assert.equal(f.opens,1);
  const result=await f.run(q);
  assert.equal(f.opens,2);assert.equal(f.peak,2);assert.equal(result.total,8);
  assert.equal(result.counts.active,8);
  assert.deepEqual(f.nodes,before,'references, settings and selections are not edited');
  const writes=f.calls.filter(c=>c.studio==='run_canvas').map(c=>c.args);
  assert.equal(writes.length,8);
  assert.deepEqual(writes.slice(0,2).map(args=>args.target),['n0:video','n3:video']);
  for(const [canvas,expected] of [
    ['b',['n0:video','n1:video','n2:video','n5:video']],
    ['c',['n3:video','n6:video']],
    ['d',['n4:video','n7:video']],
  ])assert.deepEqual(writes.filter(args=>args.projectId===canvas).map(args=>args.target),expected);
  assert.ok(f.calls.findIndex(c=>c.local==='canvas.batch_prepare')<f.calls.findIndex(c=>c.studio==='run_canvas'));
});
test('concurrent resumes keep one paid request at a time on one canvas',async()=>{
  const f=fixture(4,{concurrency:4});
  const quote=await f.quote();
  await Promise.all([f.run(quote),f.run(quote)]);
  const result=await f.status();
  assert.equal(f.peak,1);
  assert.equal(result.counts.active,4,'accepted renders can remain active together');
  assert.deepEqual(f.calls.filter(c=>c.studio==='run_canvas').map(c=>c.args.target),
    ['n0:video','n1:video','n2:video','n3:video']);
});
test('concurrent batches share the global limit of eight active submissions',async()=>{
  let active=0, peak=0;
  const observe=change=>{active+=change;peak=Math.max(peak,active);};
  const fixtures=['first','second'].map(prefix=>fixture(8,{concurrency:8,observe,
    canvases:Array.from({length:8},(_,index)=>prefix+'-'+index)}));
  const quotes=await Promise.all(fixtures.map(f=>f.quote()));
  const results=await Promise.all(fixtures.map((f,index)=>f.run(quotes[index])));
  assert.equal(peak,8);
  assert.deepEqual(results.map(result=>result.counts.active),[8,8]);
});
test('replay reads current journal, never rebuys accepted or ambiguous work, and siblings finish',async()=>{
  const f=fixture(4,{loseReply:'n1'});const q=await f.quote();
  const first=await f.run(q);assert.equal(first.counts.active,3);assert.equal(first.counts.submission_unknown,1);
  assert.equal(first.recovery_required,true);
  const opens=f.opens;await f.run(q);
  assert.equal(f.opens,opens);assert.equal(f.calls.filter(c=>c.studio==='run_canvas').length,4);
  // A known provider "pending" state also stays out of the dispatch pool.
  f.entries[0].run.status='pending';await f.run(q);
  assert.equal(f.calls.filter(c=>c.studio==='run_canvas').length,4);
});
test('a known pending Studio run retains its identity without re-entering the dispatch pool',async()=>{
  const f=fixture(1),original=f.deps.withStudio;
  f.deps.withStudio=(work,tools)=>original(call=>work(async(name,args)=>{
    const result=await call(name,args);
    return name==='run_canvas'?{run:{...result.run,state:'pending'}}:result;
  }),tools);
  const q=await f.quote(),first=await f.run(q);
  assert.equal(first.entries[0].run_id,'run-n0');
  assert.equal(first.entries[0].status,'submitted');
  assert.equal(first.recovery_required,false);
  await f.run(q);
  assert.equal(f.calls.filter(c=>c.studio==='run_canvas').length,1);
  f.runs.get('run-n0').run.state='pending';
  f.runs.get('run-n0').run.steps[0].state='pending';
  delete f.runs.get('run-n0').run.steps[0].requestId;
  f.advance(30_000);
  const pending=await f.status();
  assert.equal(pending.entries[0].run_id,'run-n0');
  assert.equal(pending.entries[0].status,'submitted');
  assert.equal(f.calls.filter(c=>c.studio==='run_canvas').length,1);
});
test('batch status uses cache before its deadline and one concurrent refresh for due runs',async()=>{
  const f=fixture();await f.run(await f.quote());const opens=f.opens;
  const cached=await f.status();assert.equal(cached.next_check_after_ms,30_000);assert.equal(f.opens,opens);
  f.advance(30_000);
  await Promise.all([f.status(),f.status()]);
  assert.equal(f.calls.filter(c=>c.studio==='get_canvas_run').length,4);
  const after=f.opens;await f.status();assert.equal(f.opens,after);
});
test('status coalesces repeated provider run IDs and attributes only matching node outputs',async()=>{
  const f=fixture(2);await f.run(await f.quote());
  const first=f.entries[0].run.run_id;
  f.entries[1].run.run_id=first;
  f.runs.get(first).run={id:first,state:'ready',steps:[
    {key:'n0:video',state:'ready',requestId:'request-n0',outputIds:['take-0']},
    {key:'n1:video',state:'ready',requestId:'request-n1',outputIds:['take-1']}
  ]};
  f.advance(30_000);const s=await f.status();
  assert.equal(f.calls.filter(c=>c.studio==='get_canvas_run').length,1);
  assert.deepEqual(s.entries.map(e=>e.outputs[0].assetId),['take-0','take-1']);
  const opens=f.opens;await f.status();assert.equal(f.opens,opens);
});
test('unknown acceptance recovers only a supplied matching run, without any paid call',async()=>{
  const f=fixture(2,{loseReply:'n1'});await f.run(await f.quote());
  const op=f.entries[1].run.operation;
  const recovered=await f.status({recoveries:[{provider_operation_id:op,run_id:'run-n1'}]});
  assert.equal(recovered.recovery_required,false);assert.equal(recovered.entries[1].run_id,'run-n1');
  assert.equal(f.calls.filter(c=>c.studio==='run_canvas').length,2);
  await assert.rejects(f.status({recoveries:[{provider_operation_id:op,run_id:'run-n0'}]}),/cannot replace/);
});
test('foreign, duplicate and oversized targets fail before opening Studio',async()=>{
  for(const targets of [[{canvas_id:'foreign',node_id:'n0'}],[{canvas_id:'b',node_id:'n0'},{canvas_id:'b',node_id:'n0'}],Array(9).fill({canvas_id:'b',node_id:'n0'})]) {
    const f=fixture();await assert.rejects(batchCommand('canvas.quote_batch',{project_id:'p',targets},f.deps));assert.equal(f.opens,0);
  }
});

test('stale preflight quotes fail without claiming a paid operation or stranding an unknown receipt',async()=>{
  const f=fixture();const approved=await f.quote();const original=f.deps.withStudio;
  f.deps.withStudio=(work,tools)=>original(call=>work(async(name,args)=>{
    const result=await call(name,args);
    return name==='read_canvas'?{...result,revision:2}:result;
  }),tools);
  const result=await f.run(approved);
  assert.equal(result.counts.failed,4);assert.equal(result.recovery_required,false);
  assert.equal(f.calls.filter(c=>c.studio==='run_canvas').length,0);
  assert.equal(f.calls.filter(c=>c.local==='canvas.batch_claim').length,0);
});
test('confirmation, project and aggregate budget guards precede durable reservation or submission',async()=>{
  const f=fixture();const approved=await f.quote();
  const p={project_id:'p',operation_id:'batch',confirm:true,approved_batch:approved};
  for(const changed of [{...p,confirm:false},{...p,project_id:'elsewhere'},{...p,approved_batch:{...approved,maxCredits:99}}]) {
    await assert.rejects(batchCommand('canvas.run_batch',changed,f.deps));
  }
  assert.equal(f.entries.length,0);assert.equal(f.calls.filter(c=>c.studio==='run_canvas').length,0);
});

test('post-claim diagnostics preserve structured source and codes without releasing a held operation',async()=>{
  const secret='Do not record https://private.invalid/?token=fixture';
  for(const [error,expected] of [
    [{studioSource:'rpc_error',studioCode:-32602},{kind:'rpc_rejection',rpc_code:-32602}],
    [{studioSource:'rpc_error',studioCode:-32603},{kind:'rpc_error',rpc_code:-32603}],
    [{studioSource:'tool_result',studioCode:71,studioHttpStatus:403},{kind:'tool_result',tool_code:71,http_status:403}],
    [{studioSource:'transport_timeout'},{kind:'transport_timeout'}],
    [{studioSource:'transport_disconnected'},{kind:'transport_disconnected'}],
  ]) {
    const f=fixture(1),original=f.deps.withStudio;
    f.deps.withStudio=(work,tools)=>original(call=>work(async(name,args)=>{
      const result=await call(name,args);
      if(name==='run_canvas') throw Object.assign(Error(secret),error);
      return result;
    }),tools);
    const quote=await f.quote();
    const result=await f.run(quote);
    assert.equal(result.counts.submission_unknown,1);
    const mutation=f.calls.find(c=>c.local==='canvas.batch_record').args;
    assert.deepEqual(mutation.diagnostic,expected);
    assert.doesNotMatch(JSON.stringify(mutation),/private|fixture/);
    await f.run(quote);
    assert.equal(f.calls.filter(c=>c.studio==='run_canvas').length,1);
  }
});

test('a returned run ID stays a candidate when its native receipt write fails',async()=>{
  const f=fixture(1),original=f.deps.local;
  f.deps.local=async(name,args)=>{
    if(name==='canvas.batch_record'&&!args.unavailable) throw Error('native receipt rejected');
    return original(name,args);
  };
  const result=await f.run(await f.quote());
  assert.equal(result.entries[0].status,'submission_unknown');
  assert.equal(result.entries[0].run_id,null);
  assert.deepEqual(f.calls.find(c=>c.local==='canvas.batch_record').args.diagnostic,
    {kind:'native_receipt_failed',candidate_run_id:'run-n0'});
});
