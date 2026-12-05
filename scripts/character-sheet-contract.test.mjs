import test from 'node:test';
import assert from 'node:assert/strict';
import {buildCharacterSheetEnvelope,buildCharacterSheetInput,normalizeCharacterSheetOptions,verifiedCharacterSheetSource} from './character-sheet-contract.mjs';

// Frozen actual page-emitter bodies, qualified 2026-12-05. Page SHA-256:
// 9d2fd6a072a7e0b41bfca5730981040f416b0838778e2fe5eccd76f75b649b6d.
const qualifiedCases=[
  {"preset":"front-back","mode":"fast","body":{"task":"character-sheet","input":{"source":"asset:11111111-1111-4111-8111-111111111111","preset":"front-back","faceBox":[0.2,0.1,0.6,0.4],"instruction":"Keep the same costume.","headless":true,"mode":"fast"},"tool":"character-sheet","pricingRevision":"settings-pricing-v1:ab1457c3a77e7243","submissionId":"22222222-2222-4222-8222-000000000001"}},
  {"preset":"front-back","mode":"quality","body":{"task":"character-sheet","input":{"source":"asset:11111111-1111-4111-8111-111111111111","preset":"front-back","faceBox":[0.2,0.1,0.6,0.4],"instruction":"Keep the same costume.","headless":true},"tool":"character-sheet","pricingRevision":"settings-pricing-v1:ab1457c3a77e7243","submissionId":"22222222-2222-4222-8222-000000000002"}},
  {"preset":"ref4","mode":"fast","body":{"task":"character-sheet","input":{"source":"asset:11111111-1111-4111-8111-111111111111","preset":"ref4","faceBox":[0.2,0.1,0.6,0.4],"instruction":"Keep the same costume.","mode":"fast"},"tool":"character-sheet","pricingRevision":"settings-pricing-v1:ab1457c3a77e7243","submissionId":"22222222-2222-4222-8222-000000000003"}},
  {"preset":"ref4","mode":"quality","body":{"task":"character-sheet","input":{"source":"asset:11111111-1111-4111-8111-111111111111","preset":"ref4","faceBox":[0.2,0.1,0.6,0.4],"instruction":"Keep the same costume."},"tool":"character-sheet","pricingRevision":"settings-pricing-v1:ab1457c3a77e7243","submissionId":"22222222-2222-4222-8222-000000000004"}},
  {"preset":"turnaround5","mode":"fast","body":{"task":"character-sheet","input":{"source":"asset:11111111-1111-4111-8111-111111111111","preset":"turnaround5","faceBox":[0.2,0.1,0.6,0.4],"instruction":"Keep the same costume.","mode":"fast"},"tool":"character-sheet","pricingRevision":"settings-pricing-v1:ab1457c3a77e7243","submissionId":"22222222-2222-4222-8222-000000000005"}},
  {"preset":"turnaround5","mode":"quality","body":{"task":"character-sheet","input":{"source":"asset:11111111-1111-4111-8111-111111111111","preset":"turnaround5","faceBox":[0.2,0.1,0.6,0.4],"instruction":"Keep the same costume."},"tool":"character-sheet","pricingRevision":"settings-pricing-v1:ab1457c3a77e7243","submissionId":"22222222-2222-4222-8222-000000000006"}},
  {"preset":"face-sheet","mode":"fast","body":{"task":"character-sheet","input":{"source":"asset:11111111-1111-4111-8111-111111111111","preset":"face-sheet","faceBox":[0.2,0.1,0.6,0.4],"instruction":"Keep the same costume.","mode":"fast"},"tool":"character-sheet","pricingRevision":"settings-pricing-v1:ab1457c3a77e7243","submissionId":"22222222-2222-4222-8222-000000000007"}},
  {"preset":"face-sheet","mode":"quality","body":{"task":"character-sheet","input":{"source":"asset:11111111-1111-4111-8111-111111111111","preset":"face-sheet","faceBox":[0.2,0.1,0.6,0.4],"instruction":"Keep the same costume."},"tool":"character-sheet","pricingRevision":"settings-pricing-v1:ab1457c3a77e7243","submissionId":"22222222-2222-4222-8222-000000000008"}},
  {"preset":"expressions","mode":"fast","body":{"task":"character-sheet","input":{"source":"asset:11111111-1111-4111-8111-111111111111","preset":"expressions","faceBox":[0.2,0.1,0.6,0.4],"instruction":"Keep the same costume.","mode":"fast"},"tool":"character-sheet","pricingRevision":"settings-pricing-v1:ab1457c3a77e7243","submissionId":"22222222-2222-4222-8222-000000000009"}},
  {"preset":"expressions","mode":"quality","body":{"task":"character-sheet","input":{"source":"asset:11111111-1111-4111-8111-111111111111","preset":"expressions","faceBox":[0.2,0.1,0.6,0.4],"instruction":"Keep the same costume."},"tool":"character-sheet","pricingRevision":"settings-pricing-v1:ab1457c3a77e7243","submissionId":"22222222-2222-4222-8222-000000000010"}},
  {"preset":"hero","mode":"fast","body":{"task":"character-sheet","input":{"source":"asset:11111111-1111-4111-8111-111111111111","preset":"hero","faceBox":[0.2,0.1,0.6,0.4],"instruction":"Keep the same costume.","mode":"fast"},"tool":"character-sheet","pricingRevision":"settings-pricing-v1:ab1457c3a77e7243","submissionId":"22222222-2222-4222-8222-000000000011"}},
  {"preset":"hero","mode":"quality","body":{"task":"character-sheet","input":{"source":"asset:11111111-1111-4111-8111-111111111111","preset":"hero","faceBox":[0.2,0.1,0.6,0.4],"instruction":"Keep the same costume."},"tool":"character-sheet","pricingRevision":"settings-pricing-v1:ab1457c3a77e7243","submissionId":"22222222-2222-4222-8222-000000000012"}},
  {"preset":"video-pack","mode":"fast","body":{"task":"character-sheet","input":{"source":"asset:11111111-1111-4111-8111-111111111111","preset":"video-pack","faceBox":[0.2,0.1,0.6,0.4],"instruction":"Keep the same costume.","mode":"fast"},"tool":"character-sheet","pricingRevision":"settings-pricing-v1:ab1457c3a77e7243","submissionId":"22222222-2222-4222-8222-000000000013"}},
  {"preset":"video-pack","mode":"quality","body":{"task":"character-sheet","input":{"source":"asset:11111111-1111-4111-8111-111111111111","preset":"video-pack","faceBox":[0.2,0.1,0.6,0.4],"instruction":"Keep the same costume."},"tool":"character-sheet","pricingRevision":"settings-pricing-v1:ab1457c3a77e7243","submissionId":"22222222-2222-4222-8222-000000000014"}},
  {"preset":"two-row","mode":"fast","body":{"task":"character-sheet","input":{"source":"asset:11111111-1111-4111-8111-111111111111","preset":"two-row","faceBox":[0.2,0.1,0.6,0.4],"instruction":"Keep the same costume.","mode":"fast"},"tool":"character-sheet","pricingRevision":"settings-pricing-v1:ab1457c3a77e7243","submissionId":"22222222-2222-4222-8222-000000000015"}},
  {"preset":"two-row","mode":"quality","body":{"task":"character-sheet","input":{"source":"asset:11111111-1111-4111-8111-111111111111","preset":"two-row","faceBox":[0.2,0.1,0.6,0.4],"instruction":"Keep the same costume."},"tool":"character-sheet","pricingRevision":"settings-pricing-v1:ab1457c3a77e7243","submissionId":"22222222-2222-4222-8222-000000000016"}},
];
const localId='33333333-3333-4333-8333-333333333333',conceptId='44444444-4444-4444-8444-444444444444';
const remoteId='11111111-1111-4111-8111-111111111111';
function fixture() {
  const identity={userId:'user-one',workspaceId:'workspace-one',mode:'on',role:'owner'};
  const reference={asset_id:localId,concept_id:conceptId,path:'/reviewed/assets/character.png',sha256:'a'.repeat(64),name:'character'};
  const binding={status:'synced',concept_id:conceptId,variant_asset_id:localId,sha256:reference.sha256,asset_id:remoteId,identity:{userId:identity.userId,workspaceId:identity.workspaceId}};
  const config={configured:true,pricingRevision:'settings-pricing-v1:ab1457c3a77e7243',capabilities:[{task:'character-sheet',model:'character-sheet-v1',available:true}]};
  return {reference,binding,identity,config,submissionId:'22222222-2222-4222-8222-000000000001',pricingRevision:config.pricingRevision};
}
for(const captured of qualifiedCases)test('exact current page-emitter body: '+captured.preset+'/'+captured.mode,()=>{
  const f=fixture(),request={...f,submissionId:captured.body.submissionId,options:{preset:captured.preset,mode:captured.mode,faceBox:[.2,.1,.6,.4],instruction:'Keep the same costume.',headless:captured.preset==='front-back'}};
  delete request.config;
  const envelope=buildCharacterSheetEnvelope(request,f.config);
  assert.deepEqual(envelope,captured.body);
  assert.equal(JSON.stringify(envelope),JSON.stringify(captured.body));
  assert.equal(Object.hasOwn(envelope,'model'),false);
  assert.equal(Object.hasOwn(envelope,'pricing'),false);
});

test('default options match the current front-back Fast input and trim optional instruction',()=>{
  const {config,...f}=fixture();
  assert.deepEqual(normalizeCharacterSheetOptions(),{preset:'front-back',mode:'fast'});
  assert.deepEqual(buildCharacterSheetInput(f),{source:'asset:'+remoteId,preset:'front-back',mode:'fast'});
  assert.deepEqual(buildCharacterSheetInput({...f,options:{mode:'quality',instruction:'  Keep the costume.  ',headless:false}}),{source:'asset:'+remoteId,preset:'front-back',instruction:'Keep the costume.'});
  assert.equal(buildCharacterSheetInput({...f,options:{instruction:' '.repeat(600)}}).instruction,undefined);
  assert.equal(buildCharacterSheetInput({...f,options:{instruction:'a'.repeat(500)}}).instruction.length,500);
});

test('invalid or unknown options fail instead of dropping caller choices',()=>{
  const {config,...f}=fixture();
  for(const options of [null,[],{preset:'other'},{preset:1},{mode:'Fast'},{mode:null},{quality:'fast'},{source:'asset:'+remoteId},{images:[remoteId]},{headless:'true'},{headless:true,preset:'ref4'},{instruction:5},{instruction:'a'.repeat(501)},{faceBox:null},{faceBox:[0,0,1]},{faceBox:[0,0,1,1,1]},{faceBox:[-.1,0,1,1]},{faceBox:[0,0,1.1,1]},{faceBox:[0,0,0,1]},{faceBox:[.8,0,.2,1]},{faceBox:[0,.8,1,.2]},{faceBox:[0,0,NaN,1]},{faceBox:[0,0,1,Infinity]},{faceBox:['0',0,1,1]}]) {
    assert.throws(()=>buildCharacterSheetInput({...f,options}),/option|preset|mode|headless|instruction|face.?box/i,JSON.stringify(options));
  }
});

test('source is the exact reviewed image binding, including standalone references',()=>{
  const f=fixture();assert.equal(verifiedCharacterSheetSource(f),'asset:'+remoteId);
  const standalone={...f,reference:{...f.reference,concept_id:null},binding:{...f.binding,concept_id:localId}};
  assert.equal(verifiedCharacterSheetSource(standalone),'asset:'+remoteId);
  const upperRemote='AAAAAAAA-AAAA-4AAA-8AAA-AAAAAAAAAAAA';
  assert.equal(verifiedCharacterSheetSource({...f,binding:{...f.binding,asset_id:upperRemote}}),'asset:'+upperRemote.toLowerCase());
});

test('reviewed asset IDs and hashes must be strings rather than coercible arrays',()=>{
  const f=fixture(),asset=[localId],sha256=[f.reference.sha256];
  assert.throws(()=>verifiedCharacterSheetSource({...f,reference:{...f.reference,asset_id:asset},binding:{...f.binding,variant_asset_id:asset}}),/review|asset|UUID/i);
  assert.throws(()=>verifiedCharacterSheetSource({...f,reference:{...f.reference,sha256},binding:{...f.binding,sha256}}),/review|SHA|hash/i);
});

test('unknown raw URLs, unreviewed references and mismatched bindings are rejected',()=>{
  const f=fixture();
  const invalid=[
    {...f,reference:undefined},{...f,reference:[f.reference]},
    {...f,reference:{...f.reference,asset_id:'https://unreviewed.example/image.png'}},
    {...f,reference:{...f.reference,path:''}},{...f,reference:{...f.reference,sha256:undefined}},
    {...f,binding:undefined},{...f,binding:[f.binding]},
    {...f,binding:{...f.binding,status:'pending'}},{...f,binding:{...f.binding,asset_id:'https://provider.example/image.png'}},
    {...f,binding:{...f.binding,asset_id:'asset:'+remoteId}},
    {...f,binding:{...f.binding,variant_asset_id:conceptId}},{...f,binding:{...f.binding,concept_id:localId}},
    {...f,binding:{...f.binding,sha256:'b'.repeat(64)}},{...f,binding:{...f.binding,identity:{...f.binding.identity,userId:'other-user'}}},
    {...f,binding:{...f.binding,identity:{...f.binding.identity,workspaceId:'other-workspace'}}},
    {...f,identity:{...f.identity,mode:'off'}},{...f,identity:{...f.identity,role:'viewer'}},
  ];
  for(const input of invalid)assert.throws(()=>verifiedCharacterSheetSource(input),/review|reference|binding|image|asset|account|workspace|permission|identity/i);
  const {config,...request}=f;
  assert.throws(()=>buildCharacterSheetInput({...request,source:'asset:'+remoteId}),/unknown|source/i);
});

test('envelope requires current configured capability and exact reviewed pricing revision',()=>{
  const f=fixture(),{config,...request}=f;
  for(const current of [null,{}, {...config,configured:false},{...config,pricingRevision:undefined},{...config,pricingRevision:'changed'}, {...config,capabilities:[]},{...config,capabilities:[{task:'character-sheet',model:'wrong',available:true}]},{...config,capabilities:[{task:'character-sheet',model:'character-sheet-v1',available:false}]}])assert.throws(()=>buildCharacterSheetEnvelope(request,current),/config|capability|available|pricing|revision/i);
  assert.throws(()=>buildCharacterSheetEnvelope({...request,submissionId:'not-a-uuid'},config),/submission/i);
  assert.throws(()=>buildCharacterSheetEnvelope({...request,pricingRevision:undefined},config),/pricing|revision/i);
  assert.throws(()=>buildCharacterSheetEnvelope({...request,model:'character-sheet-v1'},config),/unknown|model/i);
});

test('request construction does not mutate reviewed inputs or share face-box arrays',()=>{
  const f=fixture(),{config,...request}=f;request.options={faceBox:[0,0,1,1],headless:true};
  const original=structuredClone({request,config});
  const envelope=buildCharacterSheetEnvelope(request,config);
  assert.deepEqual({request,config},original);
  envelope.input.faceBox[0]=.2;
  assert.deepEqual(request.options.faceBox,[0,0,1,1]);
});
