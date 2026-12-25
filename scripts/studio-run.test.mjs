import assert from 'node:assert/strict';
import {mkdtemp, rm} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {test} from 'node:test';
import {reconcileRun} from './studio-run.mjs';
import {tools} from './storycraft-mcp.mjs';

function fixture() {
  const steps = [
    {key:'ref:image', state:'reused', outputIds:['image']},
    {key:'deck:video', state:'ready', requestId:'request', outputIds:['video']},
    {key:'shore:video', state:'submitted', requestId:'request-2', outputIds:[]},
    {key:'quay:video', state:'pending', outputIds:[]},
  ];
  const cards = ['ref', 'deck', 'shore', 'quay'].map(id => ({id, runs:[]}));
  const project = {id:'project', board_library:{boards:[{id:'canvas',cards}]}};
  const params = {project_id:'project',canvas_id:'canvas',run_id:'approved',approved_quote:{
    projectId:'canvas',mode:'all',waiting:0,maxCredits:3,
    steps:steps.map(step => ({key:step.key,state:step.state === 'reused' ? 'reused' : 'ready'})),
  }};
  params.approved_quote.detail = {credits:3,steps:structuredClone(params.approved_quote.steps)};
  const reply = {projectId:'canvas',run:{id:'approved',state:'active',maxCredits:3,steps}};
  const reads = [], writes = [];
  const deps = {
    local: async (method, args) => {
      if (method === 'projects.get') return {project:structuredClone(project)};
      assert.equal(method,'canvas.record_run');
      writes.push(args);
      const card = cards.find(card => card.id === args.node_id);
      card.runs = [{run_id:args.run_id,status:args.status,outputs:args.outputs}];
    },
    withStudio: (run, allowed) => {
      assert.deepEqual(allowed,['get_canvas_run']);
      return run(async (tool, input) => {
        assert.equal(tool,'get_canvas_run');
        reads.push(input);
        return structuredClone(reply);
      });
    },
  };
  return {reads,writes,params,reply,deps,cards,run: () => reconcileRun(params,deps)};
}

test('reconcile one whole run in one Studio call and record only changed node receipts',async () => {
  const f = fixture();
  assert.deepEqual((await f.run()).recorded_node_ids,['deck','shore']);
  assert.deepEqual(f.reads,[{projectId:'canvas',runId:'approved'}]);
  assert.deepEqual(f.writes[0].outputs,[{assetId:'video',kind:'video',nodeId:'deck',requestId:'request'}]);
  assert.deepEqual((await f.run()).recorded_node_ids,[]);
  assert.equal(f.writes.length,2);
  f.reply.run.steps[3].state = 'submitted';
  f.reply.run.steps[3].requestId = 'request-3';
  assert.deepEqual((await f.run()).recorded_node_ids,['quay']);
  assert.equal(f.reads.length,3);
});

test('a generated sheet and its previously waiting dependent reconcile from the original approval', async () => {
  const f = fixture();
  const quote = f.params.approved_quote;
  quote.waiting = quote.detail.waiting = 1;
  quote.steps[0] = {key:'ref:sheet',state:'pending'};
  quote.steps[1].state = 'waiting';
  quote.detail.steps = structuredClone(quote.steps);
  f.reply.run.steps[0] = {key:'ref:sheet',state:'ready',requestId:'sheet-request',outputIds:['sheet-asset']};

  const result = await f.run();
  assert.deepEqual(result.recorded_node_ids,['ref','deck','shore']);
  assert.deepEqual(f.writes[0].outputs,[{assetId:'sheet-asset',kind:'sheet',nodeId:'ref',requestId:'sheet-request'}]);
  assert.equal(result.continuation,'not_needed');
  assert.deepEqual((await f.run()).recorded_node_ids,[]);
  assert.equal(f.writes.length,3);
});

test('a bad run identity, scope or budget never writes native receipts',async () => {
  for (const change of [
    f => {f.reply.run.id = 'another-run';},
    f => {f.reply.run.steps.pop();},
    f => {f.reply.run.maxCredits = 4;},
    f => {f.params.approved_quote.waiting = 1;},
  ]) {
    const f = fixture();
    change(f);
    await assert.rejects(f.run(), /scope or budget|saved approval/);
    assert.equal(f.writes.length,0);
  }
});

test('the typed MCP catalog exposes grouped run reconciliation',() => {
  const entry = tools.find(tool => tool.name === 'storycraft_canvas_reconcile_run');
  assert.deepEqual(entry.inputSchema.required,['project_id','canvas_id','run_id','approved_quote']);
});

test('scope continuation retains the approved run and does not repeat an uncertain write',async t => {
  const f = fixture();
  f.deps.root = await mkdtemp(join(tmpdir(),'storycraft-run-progress-'));
  t.after(() => rm(f.deps.root,{recursive:true,force:true}));
  f.params.continue_pending = true;
  await assert.rejects(f.run(), /confirmation/);
  f.params.confirm = true;
  let attempted = 0;
  f.deps.withStudio = (work, allowed) => {
    assert.deepEqual(allowed,['get_canvas_run','resume_canvas_submissions']);
    return work(async (method,args) => {
      assert.deepEqual(args,{projectId:'canvas',runId:'approved'});
      if (method === 'get_canvas_run') return structuredClone(f.reply);
      assert.equal(method,'resume_canvas_submissions');
      attempted++;
      const step = f.reply.run.steps[3];
      step.state = 'submitted';
      step.requestId = 'request-3';
      if (attempted === 1) {
        f.reply.run.steps.push({key:'temporary:video',state:'ready'});
        throw Error('reply lost while Studio readback is inconsistent');
      }
      return structuredClone(f.reply);
    });
  };
  assert.equal((await f.run()).continuation,'recovery_required');
  f.reply.run.steps.pop();
  Object.assign(f.reply.run.steps[3],{state:'pending',requestId:null});
  assert.equal((await f.run()).continuation,'recovery_required');
  assert.equal(attempted,1);
  Object.assign(f.reply.run.steps[2],{state:'ready',outputIds:['video-2']});
  const reconciled = await f.run();
  assert.equal(reconciled.continuation,'confirmed');
  assert.deepEqual(reconciled.recorded_node_ids,['shore','quay']);
  assert.equal((await f.run()).continuation,'not_needed');
  assert.equal(attempted,2);
});

test('an uncertain continuation reads accepted steps on the existing run',async t => {
  const f = fixture();
  f.deps.root = await mkdtemp(join(tmpdir(),'storycraft-run-readback-'));
  t.after(() => rm(f.deps.root,{recursive:true,force:true}));
  Object.assign(f.params,{continue_pending:true,confirm:true});
  const calls = [];
  f.deps.withStudio = work => work(async method => {
    calls.push(method);
    if (method==='get_canvas_run') return structuredClone(f.reply);
    Object.assign(f.reply.run.steps[3],{state:'submitted',requestId:'accepted-partial'});
    throw Error('resume response lost');
  });
  const result = await f.run();
  assert.deepEqual(calls,['get_canvas_run','resume_canvas_submissions','get_canvas_run']);
  assert.equal(result.continuation,'recovery_required');
  assert.equal(result.run.steps[3].requestId,'accepted-partial');
  assert.deepEqual(result.recorded_node_ids,['deck','shore','quay']);
});
