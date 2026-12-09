import {createHash,randomUUID} from 'node:crypto';
import {mkdir,open} from 'node:fs/promises';
import {join,resolve} from 'node:path';
import {operate,prepareGeneration} from './studio-node.mjs';

const check=(ok,message)=>{if(!ok) throw Error(message);};
const terminal=status=>['ready','completed','failed','cancelled','canceled','rejected'].includes(status);
class NoDispatchSlot extends Error {}
export async function concurrent(items,limit,work) {
  const results=new Array(items.length);
  let next=0;
  await Promise.all(Array.from({length:Math.min(limit,items.length)},async()=>{
    for (;;) {
      const index=next++;
      if(index>=items.length) return;
      try {results[index]={ok:true,value:await work(items[index])};}
      catch(error) {results[index]={ok:false,error:error.message};}
    }
  }));
  return results;
}

const canvasWriters = new Map();
async function dispatchByCanvas(entries, concurrency, work) {
  const queue = [...entries];
  const active = new Set();
  while (queue.length) {
    // An earlier node waiting for its canvas leaves capacity for other canvases.
    const index = queue.findIndex(entry => !canvasWriters.has(entry.canvas_id));
    if (index < 0 || active.size >= concurrency || canvasWriters.size >= 8) {
      await Promise.race(active.size >= concurrency ? active : canvasWriters.values());
      continue;
    }
    const [entry] = queue.splice(index, 1);
    const task = Promise.resolve().then(() => work(entry)).catch(() => {}).finally(() => {
      canvasWriters.delete(entry.canvas_id);
      active.delete(task);
    });
    canvasWriters.set(entry.canvas_id, task);
    active.add(task);
  }
  await Promise.all(active);
}

function validateTargets(project,targets) {
  check(Array.isArray(targets)&&targets.length>0&&targets.length<=8,'Choose 1-8 independent canvas nodes.');
  const seen=new Set();
  for(const t of targets) {
    check(typeof t.canvas_id==='string'&&typeof t.node_id==='string','Canvas and node IDs are required.');
    check(!seen.has(t.canvas_id+':'+t.node_id),'Duplicate batch target.');
    seen.add(t.canvas_id+':'+t.node_id);
    check(project.board_library?.boards.some(b=>b.id===t.canvas_id&&b.cards.some(c=>c.id===t.node_id)),'Batch node is not on this project canvas.');
  }
}
function limit(n=4) {check(Number.isInteger(n)&&n>=1&&n<=8,'Concurrency must be 1-8.');return n;}
function summary(state) {
  const counts={};
  const entries=state.entries.map(e=>{
    const r=e.run;counts[r.status]=(counts[r.status]??0)+1;
    return {canvas_id:e.canvas_id,node_id:e.node_id,operation_id:r.operation,run_id:r.run_id||null,
      status:r.status,outputs:r.outputs,error:r.batch.error||null};
  });
  const checks=state.entries.filter(e=>e.run.run_id&&!terminal(e.run.status)).map(e=>e.run.batch.next_check_ms);
  return {project_id:state.project_id,batch_id:state.batch_id,total:entries.length,counts,entries,
    next_check_after_ms:checks.length?Math.max(0,Math.min(...checks)-state.now_ms):null,
    recovery_required:entries.some(e=>e.status==='submission_unknown')};
}
function context(params,batchId=params.batch_id) {
  return {project_id:params.project_id,batch_id:batchId};
}
function mutation(base,entry) {
  return {...base,provider_operation_id:entry.run.operation,operation_id:randomUUID()};
}
async function record(local,base,entry,result) {
  // A durable Studio run may still await dispatch; native pending means unclaimed.
  const status=result.runId&&result.status==='pending'?'submitted':result.status??'submitted';
  await local('canvas.batch_record',{...mutation(base,entry),run_id:result.runId,
    status,outputs:result.outputs??[]});
}
async function unavailable(local,base,entry,diagnostic) {
  // Never retry a paid call, even when Studio may have accepted before timing out.
  await local('canvas.batch_record',{...mutation(base,entry),unavailable:true,...(diagnostic?{diagnostic}:{})});
}
function dispatchDiagnostic(error, replied, result) {
  if (result) return {kind:'native_receipt_failed',candidate_run_id:result.runId};
  if (replied) return {kind:'invalid_run_reply'};
  const rpc = error?.studioSource === 'rpc_error';
  const code = error?.studioCode;
  const kind = rpc && [-32700,-32600,-32601,-32602].includes(code) ? 'rpc_rejection' : {
    rpc_error:'rpc_error', tool_result:'tool_result', invalid_reply:'invalid_run_reply',
    transport_disconnected:'transport_disconnected', transport_timeout:'transport_timeout',
  }[error?.studioSource] ?? 'unclassified';
  const status = error?.studioHttpStatus;
  return {kind,
    ...(rpc && Number.isInteger(code) && code >= -32700 && code <= -32000 ? {rpc_code:code} : {}),
    ...(kind === 'tool_result' && Number.isInteger(code) && code >= 0 && code <= 9999 ? {tool_code:code} : {}),
    ...(Number.isInteger(status) && status >= 400 && status <= 599 ? {http_status:status} : {}),
  };
}
function continuationStep(result,entry) {
  const run=result.detail.run,q=entry.run.batch.approved_quote;
  check(run.steps.length===1&&run.steps[0].key===q.target,
    'Continuation run scope does not match the saved independent node.');
  check(Number.isFinite(run.maxCredits)&&run.maxCredits>=0&&run.maxCredits<=q.maxCredits,
    'Continuation cannot exceed the saved approved budget.');
  return run.steps[0];
}
function unsubmitted(result,entry) {
  const step=continuationStep(result,entry);
  return step.state==='pending'&&!step.requestId&&!(step.outputIds??[]).length&&
    ['active','pending'].includes(result.runStatus);
}
async function syncContinuationDirectory(path) {
  if(process.platform==='win32')return;
  const directory=await open(path,'r');
  try {await directory.sync();}finally{await directory.close();}
}
async function claimContinuation(root,base,entry) {
  check(typeof root==='string'&&root,'The workspace data directory is required for durable continuation intent.');
  const intent={...base,provider_operation_id:entry.run.operation,run_id:entry.run.run_id,
    canvas_id:entry.canvas_id,target:entry.run.batch.approved_quote.target,
    max_credits:entry.run.batch.approved_quote.maxCredits};
  const key=createHash('sha256').update(JSON.stringify([base.project_id,base.batch_id,
    entry.run.operation,entry.run.run_id])).digest('hex');
  const directory=join(resolve(root),'studio-canvas-continuations');
  await mkdir(directory,{recursive:true,mode:0o700});
  await syncContinuationDirectory(resolve(root));
  let file;
  try {file=await open(join(directory,key+'.json'),'wx',0o600);}
  catch(error){if(error.code==='EEXIST')return false;throw error;}
  try {await file.writeFile(JSON.stringify({...intent,attempted_at:new Date().toISOString()})+'\n');await file.sync();}
  finally {await file.close();}
  await syncContinuationDirectory(directory);
  return true;
}

export async function batchCommand(method,params,{local,withStudio,root}) {
  if(method==='canvas.resume_batch') {
    check(params.confirm===true,'Explicit confirmation is required to continue approved submissions.');
    const base=context(params);
    const state=await local('canvas.batch_get',base);
    const ids=params.provider_operation_ids;
    check(Array.isArray(ids)&&ids.length>0&&ids.length<=8&&new Set(ids).size===ids.length,
      'Choose 1-8 distinct saved provider operations.');
    const entries=ids.map(id=>{
      const e=state.entries.find(e=>e.run.operation===id);
      check(e&&e.run.run_id,'Continuation requires an already-bound durable run. Reconcile unknown acceptance first.');
      const q=e.run.batch.approved_quote;
      check(q?.projectId===e.canvas_id&&q.nodeId===e.node_id&&(q.mode??'node')==='node'&&
        q.target===q.detail?.steps?.[0]?.key&&q.steps?.length===1&&q.steps[0].key===q.target&&
        q.target.startsWith(e.node_id+':')&&q.waiting===0&&q.fresh===true&&
        Number.isFinite(q.maxCredits)&&q.maxCredits>=0&&q.maxCredits===q.detail?.credits,
        'Continuation requires the saved independent-node approval.');
      return e;
    });
    const results=[];
    await withStudio(async call=>{
      // Validate every durable scope before continuing any paid step.
      const checked=await concurrent(entries,4,async e=>{
        const result=await operate(call,{projectId:e.canvas_id,nodeId:e.node_id,
          action:'status',runId:e.run.run_id,mode:'node'});
        continuationStep(result,e);
        return {entry:e,result};
      });
      const failures=checked.filter(r=>!r.ok);
      check(!failures.length,'Continuation preflight failed: '+failures.map(r=>r.error).join('; '));
      const prepared=new Map(checked.map(r=>[r.value.entry.run.operation,r.value]));
      await dispatchByCanvas(entries,limit(entries[0].run.batch.concurrency),async e=>{
        let {result}=prepared.get(e.run.operation),attempted=false;
        try {
          // Recheck under the canvas writer lock after another caller may have advanced it.
          if(unsubmitted(result,e))result=await operate(call,{projectId:e.canvas_id,nodeId:e.node_id,
            action:'status',runId:e.run.run_id,mode:'node'});
          if(!unsubmitted(result,e)) {
            await record(local,base,e,result);
            results.push({provider_operation_id:e.run.operation,run_id:e.run.run_id,continued:false});
            return;
          }
          // Studio retains the approved immutable scope, budget and submission IDs.
          if(!await claimContinuation(root,base,e)) {
            results.push({provider_operation_id:e.run.operation,run_id:e.run.run_id,
              continued:false,recovery_required:true,reason:'continuation_already_attempted'});
            return;
          }
          attempted=true;
          await call('resume_canvas_submissions',{projectId:e.canvas_id,runId:e.run.run_id});
          const updated=await operate(call,{projectId:e.canvas_id,nodeId:e.node_id,
            action:'status',runId:e.run.run_id,mode:'node'});
          continuationStep(updated,e);
          await record(local,base,e,updated);
          results.push({provider_operation_id:e.run.operation,run_id:e.run.run_id,continued:true});
        } catch {
          await unavailable(local,base,e);
          results.push({provider_operation_id:e.run.operation,run_id:e.run.run_id,
            continued:attempted,recovery_required:true});
        }
      });
    },['get_canvas_run','resume_canvas_submissions']);
    const byId=new Map(results.map(r=>[r.provider_operation_id,r]));
    check(byId.size===ids.length,'A continuation receipt could not be saved. Reconcile the existing runs before continuing.');
    return {...summary(await local('canvas.batch_get',base)),continuations:ids.map(id=>byId.get(id))};
  }
  if(method==='canvas.quote_batch') {
    const {project}=await local('projects.get',{project_id:params.project_id});
    validateTargets(project,params.targets);
    const concurrency=limit(params.concurrency);
    return withStudio(async call=>{
      const outlines=new Map();
      const prepared=await concurrent(params.targets,concurrency,async t=>({
        target:t,quote:await prepareGeneration(call,{
          projectId:t.canvas_id,nodeId:t.node_id,action:'quote',mode:'node',fresh:true},{outlines})
      }));
      const invalid=prepared.filter(r=>!r.ok);
      check(!invalid.length,'Batch quote incomplete: '+invalid.map(r=>r.error).join('; '));
      const results=await concurrent(prepared.map(r=>r.value),concurrency,async ({target,quote})=>({
        ...target,provider_operation_id:randomUUID(),approved_quote:await quote()
      }));
      const failures=results.filter(r=>!r.ok);
      check(!failures.length,'Batch quote incomplete: '+failures.map(r=>r.error).join('; '));
      const entries=results.map(r=>r.value);
      check(entries.every(e=>e.approved_quote.waiting===0&&e.approved_quote.steps.length===1),'Resolve upstream selections before quoting an independent batch.');
      return {project_id:params.project_id,concurrency,entries,
        maxCredits:entries.reduce((total,e)=>total+e.approved_quote.maxCredits,0)};
    },['read_canvas','quote_canvas']);
  }
  if(method==='canvas.run_batch') {
    check(params.confirm===true&&typeof params.operation_id==='string'&&params.operation_id,'Explicit confirmation and a stable batch operation ID are required.');
    const approved=params.approved_batch;
    check(approved?.project_id===params.project_id,'Approved batch belongs to another project.');
    const concurrency=limit(approved.concurrency);
    check(Array.isArray(approved.entries)&&approved.entries.length>0&&approved.entries.length<=8,'Choose 1-8 approved nodes.');
    check(approved.entries.every(e=>Number.isFinite(e.approved_quote?.maxCredits)&&e.approved_quote.maxCredits>=0)&&
      approved.maxCredits===approved.entries.reduce((sum,e)=>sum+e.approved_quote.maxCredits,0),'Batch credit ceiling does not match the approved node quotes.');
    await local('canvas.batch_prepare',{project_id:params.project_id,operation_id:params.operation_id,concurrency,entries:approved.entries});
    const base=context(params,params.operation_id);
    // Re-read the live journal: an idempotent prepare reply can be an old snapshot.
    let state=await local('canvas.batch_get',base);
    let pending=state.entries.filter(e=>e.run.status==='pending'&&!e.run.run_id);
    if(pending.length) await withStudio(async call=>{
      const outlines=new Map();
      for(let wave=0;pending.length&&wave<8;wave++) {
        let claimed=0;
        await dispatchByCanvas(pending,concurrency,async e=>{
          let dispatching=false, replied=false, result;
          try {
            result=await operate(async (name,args)=>{
              const reply=await call(name,args);
              if (name==='run_canvas') replied=true;
              return reply;
            },{projectId:e.canvas_id,nodeId:e.node_id,action:'run',
              operationId:e.run.operation,approvedQuote:e.run.batch.approved_quote},{outlines,beforeSubmit:async()=>{
                const claim=await local('canvas.batch_claim',mutation(base,e));
                if(!claim.claimed) throw new NoDispatchSlot();
                claimed++;dispatching=true;
              }});
            await record(local,base,e,result);
          } catch(error) {
            if(dispatching) await unavailable(local,base,e,dispatchDiagnostic(error,replied,result));
            else if(!(error instanceof NoDispatchSlot)) await local('canvas.batch_reject',mutation(base,e));
          }
        });
        if(!claimed) break;
        const current=await local('canvas.batch_get',base);
        pending=current.entries.filter(e=>e.run.status==='pending'&&!e.run.run_id);
      }
    },['read_canvas','run_canvas']);
    state=await local('canvas.batch_get',base);
    return summary(state);
  }
  if(method==='canvas.batch_status') {
    const base=context(params);
    let state=await local('canvas.batch_get',base);
    const recoveries=params.recoveries??[];
    check(Array.isArray(recoveries)&&recoveries.length<=8,'At most eight recovery run IDs are allowed.');
    const supplied=new Map();
    for(const r of recoveries) {
      const entry=state.entries.find(e=>e.run.operation===r.provider_operation_id);
      check(entry&&typeof r.run_id==='string'&&r.run_id&&!supplied.has(r.provider_operation_id),'Recovery must identify one existing batch operation.');
      check(!entry.run.run_id||entry.run.run_id===r.run_id,'Recovery cannot replace a saved run identity.');
      supplied.set(r.provider_operation_id,r.run_id);
    }
    const due=state.entries.filter(e=>supplied.has(e.run.operation)||
      (e.run.run_id&&!terminal(e.run.status)&&e.run.batch.next_check_ms<=state.now_ms));
    if(!due.length) return summary(state);
    const concurrency=limit(state.entries[0].run.batch.concurrency);
    const groups=new Map();
    for(const e of due) {
      if(!supplied.has(e.run.operation)) {
        const lease=await local('canvas.batch_check',mutation(base,e));
        if(!lease.due) continue;
      }
      const runId=supplied.get(e.run.operation)??e.run.run_id;
      const key=e.canvas_id+':'+runId;
      if(!groups.has(key)) groups.set(key,{canvasId:e.canvas_id,runId,entries:[]});
      groups.get(key).entries.push(e);
    }
    if(groups.size) await withStudio(async call=>{
      await concurrent([...groups.values()],concurrency,async group=>{
        let detail;
        try {detail=await call('get_canvas_run',{projectId:group.canvasId,runId:group.runId});}
        catch {for(const e of group.entries) await unavailable(local,base,e);return;}
        for(const e of group.entries) {
          try {
            const result=await operate(async()=>detail,{projectId:e.canvas_id,nodeId:e.node_id,
              action:'status',runId:group.runId,mode:'node'});
            await record(local,base,e,result);
          } catch {await unavailable(local,base,e);}
        }
      });
    },['get_canvas_run']);
    state=await local('canvas.batch_get',base);
    return summary(state);
  }
  throw Error('Unknown Studio batch method.');
}
