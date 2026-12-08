import test from 'node:test';
import assert from 'node:assert/strict';
import {operate} from './studio-node.mjs';

const base={projectId:'board',nodeId:'node'};
function fixture(supplied=false) {
  let revision=7;
  let node={id:'node',name:'Rain',kind:'video',position:{x:40,y:30},inputs:['ref'],supplied,
    videoSettings:{duration:4,model:'flux-3-omni'},selections:{video:{assetId:'take1',requestId:'prior'}}};
  const calls=[], references=[{id:'ref',kind:'sheet',alias:'storm-rig',selected:'rig'}], scenes=[];
  async function call(name,args) {
    calls.push([name,args]);
    if (name==='read_canvas') return args.nodeId
      ? {projectId:'board',revision,node:structuredClone(node)}
      : {projectId:'board',revision,nodes:structuredClone([node,...references]),scenes:structuredClone(scenes)};
    if (name==='get_canvas_run') return {projectId:'board',run:{id:'run',state:'ready',steps:[
      {key:'other:video',state:'ready',outputIds:['wrong']},{key:'node:video',state:'ready',requestId:'req',outputIds:['take1','take2']}
    ]}};
    if (name==='get_asset') return {id:args.assetId,kind:args.assetId==='image'?'image':'video'};
    if (name==='preview_canvas_edits') return {proposalHash:'hash'};
    if (name==='update_canvas') {
      assert.equal(args.proposalHash,'hash');assert.equal(args.baseNumber,revision);
      const [edit]=args.edits;
      if (edit.type==='put_card') node=edit.card;
      else node.selections.video=edit.selection;
      return {revision:++revision};
    }
    if (name==='quote_canvas') return {projectId:'board',revision,quote:'quote-token',credits:7};
    if (name==='run_canvas') return {run:{id:'run',state:'running'}};
    assert.fail(name);
  }
  return {call,calls,references,scenes,get node(){return node;}};
}
test('read exposes optional provider settings and exact run alternatives',async()=>{
  const {call}=fixture();
  const s=await operate(call,{...base,action:'read',runId:'run'});
  assert.equal(s.selected,'take1');assert.deepEqual(s.outputs.map(o=>o.assetId),['take1','take2']);
  assert.ok(s.schema.properties.camera);assert.ok(s.schema.properties.videoSettings.properties.model);
  assert.equal(s.generatable,true);
});
test('save previews a full card at the observed revision preserving untouched settings',async()=>{
  const {call,calls}=fixture();
  const params={...base,action:'save',operationId:'op',expectedRevision:7,settings:{videoSettings:{duration:10}}};
  const s=await operate(call,params);
  assert.equal(s.settings.videoSettings.model,'flux-3-omni');assert.equal(s.selected,'take1');
  assert.equal(s.settings.videoSettings.duration,10);assert.equal(s.revision,8);
  await assert.rejects(operate(call,params),/revision changed/);
  assert.equal(calls.filter(([tool])=>tool==='update_canvas').length,1);
});
test('quote and explicit run remain scoped to exactly one approved node',async()=>{
  const {call,calls}=fixture();const q=await operate(call,{...base,action:'quote',fresh:true});
  const args={...base,action:'run',approvedQuote:q,operationId:'op'};
  const result=await operate(call,args);assert.equal(result.runId,'run');
  assert.deepEqual(calls.at(-1)[1],{projectId:'board',target:'node:video',mode:'node',fresh:true,quote:'quote-token',maxCredits:7,operationId:'op'});
  await assert.rejects(operate(call,{...args,approvedQuote:{...q,nodeId:'different'}}),/does not match/);
});

test('an immediately completed run returns its exact outputs without a status round trip',async()=>{
  const f=fixture();
  const call=async(name,args)=>name==='run_canvas'?{projectId:'board',run:{id:'run',state:'ready',steps:[
    {key:'node:video',state:'ready',requestId:'req',outputIds:['new-take']}
  ]}}:f.call(name,args);
  const approvedQuote=await operate(call,{...base,action:'quote',fresh:true});
  const r=await operate(call,{...base,action:'run',approvedQuote,operationId:'op'});
  assert.equal(r.status,'ready');assert.equal(r.outputs[0].assetId,'new-take');
  assert.equal(r.outputs[0].nodeId,'node');assert.equal(r.outputs[0].requestId,'req');
  assert.equal(f.calls.filter(([tool])=>tool==='get_canvas_run').length,0);
});
test('select verifies output provenance and supports a supplied Library asset',async()=>{
  const {call}=fixture();const req={...base,action:'select',operationId:'op',expectedRevision:7,runId:'run'};
  await assert.rejects(operate(call,{...req,assetId:'wrong'}),/verified output/);
  assert.equal((await operate(call,{...req,assetId:'take2'})).selected,'take2');
  const supplied=fixture(true);
  const sreq={...req,libraryAsset:true,runId:undefined};
  await assert.rejects(operate(supplied.call,{...sreq,assetId:'image'}),/type does not match/);
  assert.equal((await operate(supplied.call,{...sreq,assetId:'library-video'})).selected,'library-video');
});
test('ambiguous writes never replay',async()=>{
  const {call}=fixture();let writes=0;
  const ambiguous=async(name,args)=>{if(name==='update_canvas'){writes++;throw Error('timeout');}return call(name,args);};
  await assert.rejects(operate(ambiguous,{...base,action:'save',settings:{name:'Wind'},expectedRevision:7,operationId:'op'}),/timeout/);
  assert.equal(writes,1);
});

test('all and downstream replay only the approved mode, target, fresh flag and credit ceiling',async()=>{
  for (const mode of ['all','downstream']) {
    const {call,calls,node}=fixture();
    node.prompt='Hold on @unconnected.';
    const approvedQuote=await operate(call,{...base,action:'quote',mode,fresh:true});
    assert.equal(approvedQuote.mode,mode);
    const args={...base,action:'run',mode,approvedQuote,operationId:'stable-op'};
    await operate(call,args);
    const [,request]=calls.at(-1);
    assert.equal(request.mode,mode);assert.equal(request.fresh,true);
    if (mode==='all') assert.equal(Object.hasOwn(request,'target'),false);
    else assert.equal(request.target,'node:video');
    await assert.rejects(operate(call,{...args,mode:'node'}),/does not match/);
    await assert.rejects(operate(call,{...args,approvedQuote:{...approvedQuote,maxCredits:100}}),/does not match/);
  }
});
test('whole-run progress and outputs remain attributable to individual nodes',async()=>{
  const wrapped=fixture();
  const call=async(name,args)=>{
    const result=await wrapped.call(name,args);
    if (name==='get_canvas_run') result.run.state='running';
    return result;
  };
  const s=await operate(call,{...base,action:'status',runId:'run',mode:'downstream'});
  assert.equal(s.status,'running');assert.equal(s.nodeStatus,'ready');
  assert.deepEqual(s.outputs.map(o=>o.assetId),['take1','take2']);
  assert.equal(s.steps.find(step=>step.nodeId==='other').outputs[0].assetId,'wrong');
  const all=await operate(call,{...base,nodeId:'unexecuted',action:'status',runId:'run',mode:'all'});
  assert.deepEqual(all.outputs,[]);assert.equal(all.status,'running');
});
test('supplied video becomes editable generator without changing selection, geometry or inputs',async()=>{
  const {call}=fixture(true);
  const s=await operate(call,{...base,action:'save',expectedRevision:7,operationId:'op',settings:{supplied:false}});
  assert.equal(s.generatable,true);assert.equal(s.selected,'take1');
  assert.deepEqual(s.node.position,{x:40,y:30});assert.deepEqual(s.node.inputs,['ref']);
});

test('requested compatibility hydration reads aliases by stable ID from the board outline',async()=>{
  const f=fixture();
  const call=(name,args)=>args.section?f.call(name,args):Promise.resolve({
    projectId:'board',nodes:[{id:'ref',name:'Different from alias',alias:'storm-rig'}, {id:'note',kind:'text'}]});
  const result=await operate(call,{...base,action:'read',includeAliases:true});
  assert.deepEqual(result.aliases,{ref:'storm-rig'});
});

test('video quotes reject aliases with no direct media edge, including aliases on notes or elsewhere',async()=>{
  const f=fixture();
  Object.assign(f.node,{inputs:['note'],scene:'scene',prompt:'(@storm-rig) follows @cast.',camera:'Pan past @storm-rig, then settle.'});
  f.scenes.push({id:'scene',inputs:['ref']});
  f.references.push({id:'note',kind:'text',alias:'cast',text:'Character notes'});
  await assert.rejects(operate(f.call,{...base,action:'quote'}),/node needs connected media for @storm-rig, @cast/);
  assert.equal(f.calls.filter(([tool])=>tool==='quote_canvas').length,0);
});

test('punctuated exact video aliases resolve and ordinary email addresses remain prose',async()=>{
  const f=fixture();
  f.references.push({id:'audio',kind:'audio',alias:'room_tone',selected:'recording'},
    {id:'style',kind:'text',text:'Use diffuse natural light. Credits: the @ editorial team.'});
  Object.assign(f.node,{inputs:['ref','audio','style'],prompt:'Film (@storm-rig), with @room_tone. Show crew+7@example.test.',
    camera:'Hold on @storm-rig\u2019s hands. Sign: <\u00e9quipe@example.test>.'});
  const q=await operate(f.call,{...base,action:'quote'});
  assert.equal(q.quote,'quote-token');
  f.node.camera='Hold on @Storm-rig.';
  await assert.rejects(operate(f.call,{...base,action:'quote'}),/connected media for @Storm-rig/);
  assert.equal(f.calls.filter(([tool])=>tool==='quote_canvas').length,1);
});

test('connected supplied-empty and generated media reach Studio for selection checkpoints',async()=>{
  const f=fixture();
  f.node.prompt='Wait for @storm-rig and @opening-frame.';
  f.node.inputs.push('anchor');
  f.references[0]={id:'ref',kind:'sheet',alias:'storm-rig',supplied:false};
  f.references.push({id:'anchor',kind:'image',alias:'opening-frame',supplied:true});
  const quote=await operate(async(name,args)=>{
    const result=await f.call(name,args);
    if(name==='quote_canvas') return {...result,waiting:2,
      steps:[{key:'ref:sheet',state:'pending'},{key:'node:video',state:'waiting'}]};
    return result;
  },{...base,action:'quote'});
  assert.equal(quote.waiting,2);
  assert.deepEqual(quote.steps.map(s=>s.state),['pending','waiting']);
  assert.deepEqual(f.calls.map(([tool])=>tool),['read_canvas','read_canvas','quote_canvas']);
});

test('run repeats reference validation before invoking the paid-submission claim',async()=>{
  const f=fixture();
  f.node.prompt='Hold on @storm-rig.';
  const approvedQuote=await operate(f.call,{...base,action:'quote'});
  f.node.inputs=[];
  await assert.rejects(operate(f.call,{...base,action:'run',approvedQuote,operationId:'op'},
    {beforeSubmit:()=>assert.fail('claim called without a wired reference')}),/connected media for @storm-rig/);
  assert.deepEqual(f.calls.map(([tool])=>tool),[
    'read_canvas','read_canvas','quote_canvas','read_canvas','read_canvas'
  ]);
});
