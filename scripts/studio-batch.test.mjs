import test from 'node:test';
import assert from 'node:assert/strict';
import {batchCommand} from './studio-batch.mjs';

function fixture(count=4,{loseReply}={}) {
  const nodes=Array.from({length:count},(_,i)=>({id:'n'+i,name:'Shot '+i,kind:'video',inputs:['sheet'],supplied:false,
    prompt:'@cast holds the rail.',camera:'Slow push.',videoSettings:{model:'flux-3-omni',resolution:'uhd',speed:'quality'},
    selections:{video:{assetId:'accepted-'+i}}}));
  const project={id:'p',board_library:{boards:[{id:'b',cards:nodes}]}};
  const targets=nodes.map(n=>({canvas_id:'b',node_id:n.id}));
  const entries=[];const calls=[];const runs=new Map();
  let now=1_000_000, opens=0,active=0,peak=0,preparedSnapshot;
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
    if(name==='read_canvas') return {projectId:'b',revision:1,node:structuredClone(nodes.find(n=>n.id===args.nodeId))};
    if(name==='quote_canvas') return {projectId:'b',revision:1,quote:'quote/'+args.target,credits:1,readyCredits:1,waiting:0,
      steps:[{key:args.target,state:'pending'}]};
    if(name==='run_canvas') {
      const e=entries.find(e=>e.run.operation===args.operationId);
      assert.equal(e.run.status,'submission_unknown','paid call requires a saved uncertainty record');
      assert.equal(args.target,e.node_id+':video');
      assert.equal(args.operationId,e.run.operation);
      assert.equal(args.fresh,true);assert.equal(args.maxCredits,1);
      active++;peak=Math.max(peak,active);
      await new Promise(resolve=>setTimeout(resolve,15));
      active--;
      const id='run-'+e.node_id;
      runs.set(id,{projectId:'b',run:{id,state:'active',steps:[{key:args.target,state:'submitted',requestId:'request-'+e.node_id,outputIds:[]}]}});
      if(e.node_id===loseReply)throw Error('accepted, response lost');
      return {run:{id,state:'active'}};
    }
    if(name==='get_canvas_run')return structuredClone(runs.get(args.runId));
    assert.fail(name);
  }
  const deps={local,withStudio:async work=>{opens++;return work(studio);}};
  const quote=()=>batchCommand('canvas.quote_batch',{project_id:'p',targets,concurrency:2},deps);
  const run=approved=>batchCommand('canvas.run_batch',{project_id:'p',operation_id:'batch',confirm:true,approved_batch:approved},deps);
  const status=extra=>batchCommand('canvas.batch_status',{project_id:'p',batch_id:'batch',...extra},deps);
  return {quote,run,status,deps,targets,entries,calls,runs,nodes,get opens(){return opens;},get peak(){return peak;},advance(ms){now+=ms;}};
}

test('one confirmed batch reuses a connection, overlaps submissions and caps in-flight calls',async()=>{
  const f=fixture(8);const before=structuredClone(f.nodes);const q=await f.quote();
  assert.equal(q.entries.length,8);assert.equal(q.maxCredits,8);assert.equal(f.opens,1);
  const result=await f.run(q);
  assert.equal(f.opens,2);assert.equal(f.peak,2);assert.equal(result.total,8);
  assert.equal(result.counts.active,8);
  assert.deepEqual(f.nodes,before,'references, settings and selections are not edited');
  assert.equal(f.calls.filter(c=>c.studio==='run_canvas').length,8);
  assert.ok(f.calls.findIndex(c=>c.local==='canvas.batch_prepare')<f.calls.findIndex(c=>c.studio==='run_canvas'));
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
