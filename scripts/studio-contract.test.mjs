import test from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, readFileSync, writeFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import {createHash} from 'node:crypto';
import { makeArguments, normalizeJob, submitOnce, augmentLearnedEnvelope, guardedGenerationFetch } from './studio-contract.mjs';
import * as contract from './studio-contract.mjs';

const submission = '118b68a0-5549-4377-b4c7-7022165d809e';
const config = {configured:true,pricingRevision:'current',capabilities:[
  {task:'image',model:'flux-3-1-image',available:true},
  {task:'video',model:'flux-3-omni',available:true},
  {task:'video',model:'flux-3-max',available:true},
  {task:'video',model:'flux-3-video',available:true},
]};
const request = {submission_id:submission,kind:'Video',model:'flux-3-omni',prompt:'Exact authored prompt\n',aspect_ratio:'16:9',resolution:'hd',seconds:18};
test('Studio prompt-only inputs preserve prose and omit all prior references', () => {
  const args = makeArguments(request, config);
  assert.equal(args.input.prompt,request.prompt);
  assert.equal(args.input.duration,18);
  assert.equal(args.submissionId,submission);
  assert.deepEqual(args.input.references,[]);
  assert.equal(args.pricingRevision,'current');
  const image = makeArguments({...request,kind:'Image',model:'flux-3-1-image',resolution:'2k'},config);
  assert.equal(image.input.images,undefined);
  assert.equal(image.model,undefined);
  assert.throws(()=>makeArguments({...request,reference:'/old.png'},config));
  assert.throws(()=>makeArguments({...request,seconds:21},config));
  assert.throws(()=>makeArguments({...request,model:'unverified'},config));
});
test('receipt status mapping uses request state and retains output identifiers only',()=> {
  const value=normalizeJob({id:submission,state:'ready',model:'flux-3-omni',outputs:[{id:submission,kind:'video',url:'private'}],request:{submissionId:submission}},submission);
  assert.equal(value.status,'completed');
  assert.equal(value.submission_id,submission);
  assert.deepEqual(value.outputs,[{id:submission,kind:'video'}]);
  assert.equal(value.request,undefined);
});
test('moderated requests retain provider state and status despite a generic or missing error',()=>{
  for(const model of ['flux-3-video','flux-3-max'])for(const error of ['The provider could not complete this request.',undefined]) {
    const value=normalizeJob({id:submission,state:'moderated',providerStatus:'Request Moderated',model,error,outputs:[],request:{cookie:'private-session'}},submission);
    assert.equal(value.status,'failed');
    assert.equal(value.provider_state,'moderated');
    assert.equal(value.provider_status,'Request Moderated');
    assert.match(value.message,/moderated/i);
    assert.ok(value.message.includes('Request Moderated'));
    if(error)assert.ok(value.message.includes(error),'the provider error must remain visible');
    assert.equal(value.request,undefined);
    assert.ok(!JSON.stringify(value).includes('private-session'));
  }
  const value=normalizeJob({id:submission,state:'moderated',providerStatus:{private:'private-status'},error:{private:'private-error'},outputs:[]},submission);
  assert.equal(value.status,'failed');assert.equal(value.provider_state,'moderated');assert.equal(value.provider_status,undefined);assert.match(value.message,/moderated/i);
  assert.ok(!JSON.stringify(value).includes('private-status'));assert.ok(!JSON.stringify(value).includes('private-error'));
});
test('a legacy asset-only anchor cannot bypass reviewed image bytes and library sync',()=> {
  const anchor='226b68a0-5549-4377-b4c7-7022165d809e';
  assert.throws(()=>makeArguments({...request,anchor_asset_id:anchor},config),/review|sync|anchor/i);
  assert.throws(()=>makeArguments({...request,anchor_asset_id:'https://untrusted.example/image'},config));
  assert.throws(()=>makeArguments({...request,model:'flux-3-max',anchor_asset_id:anchor},config));
});

test('Omni higher resolution preserves every explicit appearance image and requires the live capability',()=>{
  const references=[
    {type:'image',name:'klaus',source:'asset:226b68a0-5549-4377-b4c7-7022165d809e'},
    {type:'image',name:'cog',source:'asset:326b68a0-5549-4377-b4c7-7022165d809e'},
    {type:'image',name:'storm-scene',source:'asset:426b68a0-5549-4377-b4c7-7022165d809e'},
  ];
  const current={...config,capabilities:config.capabilities.map(c=>c.model==='flux-3-omni'?{...c,flux31VideoOptions:true}:c),experience:{generationDefaults:{'flux-3-omni':{'video-text':{quality:'quality',showQualitySelector:true}}}}};
  for(const resolution of ['fhd','qhd','uhd']) {
    const args=makeArguments({...request,prompt:'@klaus braces aboard @cog in @storm-scene.',resolution,reference_inputs:references},current);
    assert.equal(args.input.resolution,resolution);
    assert.deepEqual(args.input.references,references);
    assert.equal(args.input.generation_mode,undefined);
    assert.equal(args.input.start_frame,undefined);
    assert.equal(args.input.keyframes,undefined);
    assert.throws(()=>makeArguments({...request,resolution,reference_inputs:references},config),/capability|endpoint/i);
  }
  assert.throws(()=>makeArguments({...request,resolution:'unknown',reference_inputs:references},current),/resolution/i);
});

test('the current Omni endpoint uses the actual account default mode instead of assuming Quality',()=>{
  const current={...config,capabilities:config.capabilities.map(c=>c.model==='flux-3-omni'?{...c,flux31VideoOptions:true}:c),experience:{generationDefaults:{}}};
  const args=makeArguments({...request,resolution:'qhd'},current);
  assert.equal(args.input.generation_mode,'fast');
  assert.equal(args.input.resolution,'qhd');
});

test('Omni refuses aliases the production composer would drop and unresolved required mentions',()=>{
  const source='asset:226b68a0-5549-4377-b4c7-7022165d809e';
  assert.throws(()=>makeArguments({...request,reference_inputs:[{type:'image',name:'a',source}]},config),/alias|handle|name/i);
  assert.throws(()=>makeArguments({...request,prompt:'@klaus aboard @cog.',reference_inputs:[{type:'image',name:'klaus',source}]},config),/cog|attached/i);
  const args=makeArguments({...request,prompt:'@klaus waits. Contact editor@example.com.',reference_inputs:[{type:'image',name:'klaus',source}]},config);
  assert.equal(args.input.references[0].source,source);
});

test('image mentions compile to positional selected-image syntax while Omni aliases remain named',()=>{
  const source='asset:226b68a0-5549-4377-b4c7-7022165d809e';
  const reference_inputs=[{type:'image',name:'young-klaus',source}];
  const image=makeArguments({...request,kind:'Image',model:'flux-3-1-image',resolution:'1MP',prompt:'The @young-klaus walks.',reference_inputs},config);
  assert.equal(image.input.prompt,'The young klaus from image 1 walks.');assert.deepEqual(image.input.images,[source]);
  const omni=makeArguments({...request,prompt:'@young-klaus walks.',reference_inputs},config);assert.equal(omni.input.prompt,'@young-klaus walks.');assert.deepEqual(omni.input.references,reference_inputs);
});

test('source-qualified Element lineage augments only the exact learned image envelope',async()=>{
  const refId='226b68a0-5549-4377-b4c7-7022165d809e';
  const use={bindingId:submission,elementId:refId,revisionNumber:2,handle:'young-klaus-12345678',inputs:[{imageOrdinal:0,role:'images.0',ordinal:0}]};
  const args=makeArguments({...request,kind:'Image',model:'flux-3-1-image',resolution:'2k',reference_inputs:[{type:'image',source:'asset:'+refId,name:'young-klaus'}],element_uses:[use]},config);
  const core={task:'image',model:'flux-3-1-image',input:args.input,pricingRevision:'current',submissionId:submission};
  const expected={...core,elementUses:[use]};assert.deepEqual(augmentLearnedEnvelope('image',args,core),expected);
  const cookie='studio=fake-account-A',authentication=createHash('sha256').update(cookie).digest('hex');
  let posts=0;const guarded=guardedGenerationFetch('image',args,async(url,init)=>{posts++;assert.deepEqual(JSON.parse(init.body),expected);return new Response('{}');},authentication);
  await guarded('https://bfl-studio.preview.bfl.ai/api/cloud/requests',{method:'POST',headers:{cookie},body:JSON.stringify(core)});
  await assert.rejects(guarded('https://bfl-studio.preview.bfl.ai/api/cloud/requests',{method:'POST',headers:{cookie},body:JSON.stringify(core)}),/second/i);assert.equal(posts,1);
  assert.throws(()=>augmentLearnedEnvelope('image',args,{...core,model:'flux-3-image'}),/differs|envelope/i);
});

test('generation authentication cannot change between validated references and the actual SDK POST',async()=>{
  const args=makeArguments(request,config),body=JSON.stringify({task:'video',model:request.model,input:args.input,pricingRevision:'current',submissionId:submission});
  const expected=createHash('sha256').update('studio=fake-account-A').digest('hex');let fetches=0;
  const guarded=guardedGenerationFetch('video',args,async()=>{fetches++;return new Response('{}');},expected);
  await assert.rejects(guarded('https://bfl-studio.preview.bfl.ai/api/cloud/requests',{method:'POST',headers:new Headers({Cookie:'studio=fake-account-B'}),body}),/authentication|session|account/i);
  assert.equal(fetches,0,'changed authentication must fail before the network fetch');
  await assert.rejects(guarded('https://bfl-studio.preview.bfl.ai/api/cloud/requests',{method:'POST',headers:{},body}),/authentication|session|account/i);
  assert.equal(fetches,0,'missing authentication must fail before the network fetch');
  await guarded('https://bfl-studio.preview.bfl.ai/api/cloud/requests',{method:'POST',headers:[['COOKIE','studio=fake-account-A']],body});
  assert.equal(fetches,1);
  const unpinned=guardedGenerationFetch('video',args,async()=>{fetches++;return new Response('{}');});
  await assert.rejects(unpinned('https://bfl-studio.preview.bfl.ai/api/cloud/requests',{method:'POST',headers:{cookie:'studio=fake-account-A'},body}),/authentication/i);
  assert.equal(fetches,1,'a forgotten validation fingerprint cannot disable the authentication guard');
  const malformed=guardedGenerationFetch('video',args,async()=>{fetches++;return new Response('{}');},expected);
  await assert.rejects(malformed('https://bfl-studio.preview.bfl.ai/api/cloud/requests',{method:'POST',headers:{cookie:'studio=fake-private\nvalue'},body}),error=>/authentication/i.test(error.message)&&!error.message.includes('fake-private'));
  assert.equal(fetches,1);
});
test('an explicit first frame uses i2v keyframes and never becomes an Omni appearance reference',()=> {
  const frame='data:image/png;base64,'+Buffer.from('synthetic-test').toString('base64');
  const result=makeArguments({...request,model:'flux-3-video',first_frame_data:frame},config);
  assert.equal(result.input.mode,'i2v');
  assert.deepEqual(result.input.keyframes,[frame]);
  assert.equal(result.input.generate_audio,true);
  assert.equal(result.input.references,undefined);
  assert.throws(()=>makeArguments({...request,first_frame_data:frame},config),/first frame/i);
  assert.throws(()=>makeArguments({...request,model:'flux-3-video',first_frame_data:'https://untrusted.example/frame.png'},config));
});
test('timed image inputs append exact positive timestamps to the pinned zero-time frame',()=>{
  const first='asset:226b68a0-5549-4377-b4c7-7022165d809e',girl='asset:336b68a0-5549-4377-b4c7-7022165d809e';
  const base={...request,model:'flux-3-video',seconds:5,first_frame_data:first,timed_keyframe_inputs:[{seconds:1.5,source:girl},{seconds:3,source:first}]};
  for(const model of ['flux-3-video','flux-3-max']) {
    const args=makeArguments({...base,model},config);assert.equal(args.input.mode,'i2v');assert.deepEqual(args.input.keyframes,[[0,first],[1.5,girl],[3,first]]);assert.equal(args.input.references,undefined);
  }
  assert.deepEqual(makeArguments({...base,timed_keyframe_inputs:[]},config).input.keyframes,[first]);
  assert.equal(makeArguments({...base,timed_keyframe_inputs:Array.from({length:9},(_,i)=>({seconds:(i+1)/2,source:girl}))},config).input.keyframes.length,10);
  const invalid=[{first_frame_data:undefined},{model:'flux-3-omni'},{kind:'Image',model:'flux-3-1-image',resolution:'2k'},{timed_keyframe_inputs:{}},...[-1,0,NaN,Infinity,'1.5',6].map(seconds=>({timed_keyframe_inputs:[{seconds,source:girl}]})),{timed_keyframe_inputs:[{seconds:2,source:girl},{seconds:1,source:first}]},{timed_keyframe_inputs:Array.from({length:10},(_,i)=>({seconds:(i+1)/2,source:girl}))},{timed_keyframe_inputs:[{seconds:1.5,source:'https://unreviewed.example/image'}]},{reference_inputs:[{type:'image',source:girl,name:'girl'}]},{timed_keyframes:[{seconds:1.5,image:{}}]}];
  for(const delta of invalid)assert.throws(()=>makeArguments({...base,...delta},config));
});
test('concept images reach the image or Omni fields in their original order',()=> {
  const refs=[{type:'image',name:'young-klaus',source:'data:image/png;base64,'+Buffer.from('synthetic-test').toString('base64')},{type:'image',name:'tavern',source:'data:image/jpeg;base64,'+Buffer.from('synthetic-test').toString('base64')}];
  const image=makeArguments({...request,kind:'Image',model:'flux-3-1-image',resolution:'2k',reference_inputs:refs},config);
  assert.deepEqual(image.input.images,refs.map(r=>r.source));
  const omni=makeArguments({...request,reference_inputs:refs},config);
  assert.deepEqual(omni.input.references,refs);
  assert.throws(()=>makeArguments({...request,reference_inputs:[...refs,{...refs[0]}]},config),/name/i);
  assert.throws(()=>makeArguments({...request,model:'flux-3-max',reference_inputs:refs},config),/reference/i);
});
test('ambiguous submission persists before POST and recovers without another POST',async()=> {
  const root=mkdtempSync(path.join(tmpdir(),'storycraft-studio-'));
  let posts=0;
  const args=makeArguments(request,config);
  const dependencies={
    dry:()=>({task:'video',model:request.model,input:args.input,pricingRevision:'current',submissionId:submission}),
    send:async()=>{posts++;assert.equal(JSON.parse(readFileSync(path.join(root,'attempt.json'))).submission_id,submission);throw Error('transport timeout');},
    lookup:async()=>({id:submission,state:'running',task:'video',model:request.model,request:{task:'video',model:request.model,submissionId:submission,input:args.input}}),
  };
  try {
    assert.equal((await submitOnce(root,request,config,dependencies)).status,'running');
    assert.equal((await submitOnce(root,request,config,dependencies)).status,'running');
    assert.equal(posts,1);
    assert.equal(JSON.parse(readFileSync(path.join(root,'request.json'))).input.prompt,request.prompt);
  } finally {rmSync(root,{recursive:true,force:true});}
});
test('an applied POST waits for indexed readback without another POST',async t=>{
  const root=mkdtempSync(path.join(tmpdir(),'storycraft-readback-'));t.after(()=>rmSync(root,{recursive:true,force:true}));
  const args=makeArguments(request,config);let posts=0;
  const dependencies={dry:()=>({task:'video',model:request.model,input:args.input,pricingRevision:'current',submissionId:submission}),send:async()=>{posts++;return {ok:true,class:'ok',write:'applied'};},lookup:async()=>null};
  const first=await submitOnce(root,request,config,dependencies);assert.equal(first.status,'queued');assert.equal(first.readback_pending,true);
  const second=await submitOnce(root,request,config,dependencies);assert.equal(second.status,'queued');assert.equal(second.readback_pending,true);assert.equal(posts,1);
  const attempt=JSON.parse(readFileSync(path.join(root,'attempt.json')));attempt.started_at=new Date(Date.now()-16*60*1000).toISOString();writeFileSync(path.join(root,'attempt.json'),JSON.stringify(attempt));
  assert.equal((await contract.recoverSavedOnce(root,submission,dependencies.lookup)).status,'submission_unknown');assert.equal(posts,1);
});
test('an ambiguous POST with no readback remains unknown rather than claimed queued',async t=>{
  const root=mkdtempSync(path.join(tmpdir(),'storycraft-readback-'));t.after(()=>rmSync(root,{recursive:true,force:true}));
  const args=makeArguments(request,config);let posts=0;
  const dependencies={dry:()=>({task:'video',model:request.model,input:args.input,pricingRevision:'current',submissionId:submission}),send:async()=>{posts++;throw Error('lost response');},lookup:async()=>null};
  assert.equal((await submitOnce(root,request,config,dependencies)).status,'submission_unknown');
  assert.equal((await submitOnce(root,request,config,dependencies)).status,'submission_unknown');assert.equal(posts,1);
});
function recoveryFixture(t) {
  const root=mkdtempSync(path.join(tmpdir(),'storycraft-readback-'));t.after(()=>rmSync(root,{recursive:true,force:true}));
  const uses=[{bindingId:'local-a',elementId:'226b68a0-5549-4377-b4c7-7022165d809e',revisionNumber:2,handle:'young-klaus',inputs:[{imageOrdinal:0,role:'images.0',ordinal:0}]},{bindingId:'local-b',elementId:'336b68a0-5549-4377-b4c7-7022165d809e',revisionNumber:3,handle:'old-klaus',inputs:[{imageOrdinal:0,role:'images.1',ordinal:1}]}];
  const saved={task:'image',model:'flux-3-1-image',submissionId:submission,pricingRevision:'current',input:{prompt:'Two captains.\n',images:uses.map(u=>'asset:'+u.elementId),aspect_ratio:'16:9',resolution:'1MP',quality:'fast'},elementUses:uses};
  writeFileSync(path.join(root,'request.json'),JSON.stringify(saved));writeFileSync(path.join(root,'attempt.json'),JSON.stringify({submission_id:submission,started_at:new Date().toISOString()}));writeFileSync(path.join(root,'receipt.json'),JSON.stringify({ok:true,class:'ok',write:'applied'}));
  const result={id:'446b68a0-5549-4377-b4c7-7022165d809e',task:saved.task,model:saved.model,state:'ready',request:{task:saved.task,model:saved.model,submissionId:submission,input:{...saved.input,prompt:saved.input.prompt.trim()}},elementUses:structuredClone(uses).reverse(),outputs:[{id:'556b68a0-5549-4377-b4c7-7022165d809e',kind:'image',url:'private-signed-output'}]};
  return {root,saved,result};
}
test('recovery accepts reordered exact Element bindings and returns only verified output IDs',async t=>{
  const f=recoveryFixture(t),result=await contract.recoverSavedOnce(f.root,submission,async()=>f.result);
  assert.equal(result.status,'completed');assert.equal(result.id,f.result.id);assert.equal(result.submission_id,submission);assert.deepEqual(result.outputs,[{id:f.result.outputs[0].id,kind:'image'}]);assert.equal(result.request,undefined);
});
test('saved request recovery reports moderated state without reducing it to a generic failure',async t=>{
  const f=recoveryFixture(t);Object.assign(f.result,{state:'moderated',providerStatus:'Request Moderated',error:'The provider could not complete this request.',outputs:[]});
  const result=await contract.recoverSavedOnce(f.root,submission,async()=>f.result);
  assert.equal(result.status,'failed');assert.equal(result.provider_state,'moderated');assert.equal(result.provider_status,'Request Moderated');
  assert.match(result.message,/moderated/i);assert.ok(result.message.includes(f.result.error));assert.equal(result.request,undefined);
});
test('unknown provider errors are terminal only with an explicit not-applied receipt',async t=>{
  const f=recoveryFixture(t);f.result.state='unknown';f.result.error='The provider could not complete this request.';f.result.outputs=[];
  assert.equal((await contract.recoverSavedOnce(f.root,submission,async()=>f.result)).status,'submission_unknown');
  writeFileSync(path.join(f.root,'receipt.json'),JSON.stringify({ok:false,class:'error',write:'may_have_applied'}));
  assert.equal((await contract.recoverSavedOnce(f.root,submission,async()=>f.result)).status,'submission_unknown');
  writeFileSync(path.join(f.root,'receipt.json'),JSON.stringify({ok:false,class:'error',write:'not_applied'}));
  assert.equal((await contract.recoverSavedOnce(f.root,submission,async()=>f.result)).status,'failed');
  delete f.result.error;
  assert.equal((await contract.recoverSavedOnce(f.root,submission,async()=>f.result)).status,'submission_unknown');
});
test('every recovery rejects changed IDs, model, input or exact Element lineage',async t=>{
  const f=recoveryFixture(t);
  const corruptions=[r=>{r.id='bad';},r=>{r.request.submissionId='226b68a0-5549-4377-b4c7-7022165d809e';},r=>{r.task='video';},r=>{r.model='flux-3-image';},r=>{r.request.model='flux-3-image';},r=>{r.request.input.prompt='Different prompt';},r=>{delete r.request.input;},r=>{delete r.elementUses;},r=>{r.elementUses[0].revisionNumber++;},r=>{r.elementUses[0].inputs[0].ordinal=9;},r=>{r.elementUses.push(structuredClone(r.elementUses[0]));}];
  for(const corrupt of corruptions){const result=structuredClone(f.result);corrupt(result);await assert.rejects(contract.recoverSavedOnce(f.root,submission,async()=>result),/provider|saved|lineage|request/i);}
  const saved={...f.saved,submissionId:'226b68a0-5549-4377-b4c7-7022165d809e'};writeFileSync(path.join(f.root,'request.json'),JSON.stringify(saved));let lookups=0;
  await assert.rejects(contract.recoverSavedOnce(f.root,submission,async()=>{lookups++;return f.result;}),/saved|submission|request/i);assert.equal(lookups,0);
});
test('dry envelope mismatch prevents writes',async()=> {
  const root=mkdtempSync(path.join(tmpdir(),'storycraft-studio-'));
  let posts=0;
  try {
    await assert.rejects(submitOnce(root,request,config,{dry:()=>({}),send:async()=>posts++,lookup:async()=>null}));
    assert.equal(posts,0);
  } finally {rmSync(root,{recursive:true,force:true});}
});
