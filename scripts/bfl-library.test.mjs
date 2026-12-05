import test from 'node:test';
import assert from 'node:assert/strict';
import {mkdtempSync,mkdirSync,writeFileSync,readFileSync,readdirSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import path from 'node:path';
import {createHash,randomUUID} from 'node:crypto';
import {syncConcept,syncFrozenInputs,prepareCloudMedia,libraryEnvelope,createStudioLibraryTransport,CONTRACT_VERSION} from './bfl-library.mjs';
import {makeArguments,submitOnce,recoverSavedOnce,augmentLearnedEnvelope,guardedGenerationFetch} from './studio-contract.mjs';

const png=Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+jD1sAAAAASUVORK5CYII=','base64');
const digest=bytes=>createHash('sha256').update(bytes).digest('hex');
test('excess concept Elements fail before any library write',async t=>{
  const f=setup(t),concepts=[],references=[];
  for(let i=0;i<9;i++) {
    const id=randomUUID();
    concepts.push({id,title:'Prop '+i,handle:'prop'+i,category:'Prop',description:'',references:[f.input.reference.asset_id]});
    references.push({...f.input.reference,concept_id:id,name:'prop'+i});
  }
  await assert.rejects(syncFrozenInputs({root:f.input.root,inputs:{concepts,references}},f.transport),/eight concepts/i);
  assert.equal(f.calls.length,0);
});
function setup(t) {
  const root=mkdtempSync(path.join(tmpdir(),'storycraft-library-'));mkdirSync(path.join(root,'assets'));
  t.after(()=>rmSync(root,{recursive:true,force:true}));
  const conceptId=randomUUID(),assetId=randomUUID(),file=path.join(root,'assets',assetId+'.png');writeFileSync(file,png);
  const input={root,allowWrites:true,reference:{asset_id:assetId,concept_id:conceptId,path:file,sha256:digest(png),name:'young-klaus'},concept:{id:conceptId,handle:'young-klaus',name:'Young Klaus',description:'An AI-generated character.',kind:'character',consent:true}};
  const identity={userId:randomUUID(),workspaceId:randomUUID(),role:'owner',mode:'on'};
  const assets=new Map(),elements=new Map(),calls=[],intents=new Map(),revisions=new Map();
  const transport={
    identity:async()=>({...identity}),
    assets:async({ids}={})=>({items:[...assets.values()].filter(a=>!ids||ids.includes(a.id)),next:null}),
    asset:async id=>assets.get(id),
    renameAsset:async(id,title)=>{calls.push(['renameAsset',{id,title,onlyIfUnset:true}]);const asset=assets.get(id);if(!asset.title?.trim())asset.title=title;},
    hashAsset:async id=>assets.get(id)?.sha256??null,
    elements:async()=>({elements:[...elements.values()].filter(e=>!e.archivedAt)}),
    revision:async(id,number)=>({revision:revisions.get(id+':'+number),incomplete:false}),
    upload:async meta=>{calls.push(['upload',meta]);const existing=[...assets.values()].find(a=>a.sha256===meta.sha256);if(existing)return {status:'existing',asset:existing};const id=randomUUID();intents.set(id,{meta});return {status:'upload',intentId:id,url:'https://upload.example.invalid/'+id,expiresAt:new Date(Date.now()+60000).toISOString()};},
    put:async(url,bytes,mime)=>{calls.push(['put',bytes.length,mime]);intents.get(url.split('/').pop()).bytes=bytes;},
    finalize:async id=>{calls.push(['finalize',id]);const intent=intents.get(id);assert.ok(intent.bytes);const asset={id:randomUUID(),kind:'image',origin:'upload',sha256:digest(intent.bytes),createdAt:new Date().toISOString(),title:null};assets.set(asset.id,asset);return {status:'finalized',assetId:asset.id};},
    createElement:async body=>{calls.push(['createElement',body]);const element={id:body.id,kind:body.kind,handle:body.handle,archivedAt:null,incomplete:false,currentRevision:{number:1,name:body.name,description:body.description,images:body.assetIds.map((assetId,ordinal)=>({assetId,ordinal}))}};elements.set(element.id,element);revisions.set(element.id+':1',structuredClone(element.currentRevision));return {element};},
    reviseElement:async(id,body)=>{calls.push(['reviseElement',body]);const element=elements.get(id);assert.equal(body.baseNumber,element.currentRevision.number);element.currentRevision={number:body.baseNumber+1,name:body.name,description:body.description,images:body.assetIds.map((assetId,ordinal)=>({assetId,ordinal}))};revisions.set(id+':'+element.currentRevision.number,structuredClone(element.currentRevision));return {element};},
  };
  return {input,identity,assets,elements,calls,transport};
}

test('missing image uploads exactly once, publishes one selected image, and reuses known identity/hash',async t=>{
  const f=setup(t);const first=await syncConcept(f.input,f.transport);
  assert.equal(first.status,'synced');assert.equal(first.sha256,digest(png));assert.equal(first.variant_asset_id,f.input.reference.asset_id);
  const second=await syncConcept(f.input,f.transport);assert.equal(second.asset_id,first.asset_id);assert.equal(second.element_id,first.element_id);
  assert.equal(f.calls.filter(c=>c[0]==='put').length,1);assert.equal(f.calls.filter(c=>c[0]==='createElement').length,1);
  assert.deepEqual(f.elements.get(first.element_id).currentRevision.images,[{assetId:first.asset_id,ordinal:0}]);
});

test('a server hash match is reused without an image PUT or unrelated rename',async t=>{
  const f=setup(t),id=randomUUID();f.assets.set(id,{id,kind:'image',origin:'generation',title:'Existing royal costume',sha256:digest(png)});
  const result=await syncConcept({...f.input,nameAsset:true},f.transport);assert.equal(result.asset_id,id);assert.equal(f.calls.filter(c=>c[0]==='put').length,0);assert.equal(f.assets.get(id).title,'Existing royal costume');assert.equal(result.asset_title,'Existing royal costume');assert.equal(f.calls.filter(c=>c[0]==='renameAsset').length,0);
});

test('optional media naming fills an unset title once and returns its readback',async t=>{
  const f=setup(t),input={...f.input,nameAsset:true};const first=await syncConcept(input,f.transport);assert.equal(first.asset_title,'Young Klaus');
  await syncConcept(input,f.transport);assert.equal(f.calls.filter(c=>c[0]==='renameAsset').length,1);assert.equal(f.calls.find(c=>c[0]==='renameAsset')[1].onlyIfUnset,true);
});

test('ambiguous media naming recovers by title readback without repeating the PATCH',async t=>{
  const f=setup(t),rename=f.transport.renameAsset;f.transport.renameAsset=async(id,title)=>{await rename(id,title);throw Error('reply lost');};
  assert.equal((await syncConcept({...f.input,nameAsset:true},f.transport)).status,'pending');
  const result=await syncConcept({...f.input,nameAsset:true},f.transport);assert.equal(result.status,'synced');assert.equal(result.asset_title,'Young Klaus');assert.equal(f.calls.filter(c=>c[0]==='renameAsset').length,1);
});

test('a known remote image is read and hashed before any upload authorization',async t=>{
  const f=setup(t),id=randomUUID();f.assets.set(id,{id,kind:'image',origin:'generation',sha256:digest(png)});f.input.knownAssetId=id;
  assert.equal((await syncConcept(f.input,f.transport)).asset_id,id);assert.equal(f.calls.filter(c=>c[0]==='upload').length,0);
});

test('ambiguous finalization recovers by readback and never repeats the upload or finalize POST',async t=>{
  const f=setup(t),finalize=f.transport.finalize;f.transport.finalize=async id=>{await finalize(id);throw Error('response lost');};
  const first=await syncConcept(f.input,f.transport);assert.equal(first.status,'pending');
  const second=await syncConcept(f.input,f.transport);assert.equal(second.status,'synced');
  assert.equal(f.calls.filter(c=>c[0]==='upload').length,1);assert.equal(f.calls.filter(c=>c[0]==='put').length,1);assert.equal(f.calls.filter(c=>c[0]==='finalize').length,1);
});

test('unresolved authorization is not retried blindly',async t=>{
  const f=setup(t);let attempts=0;f.transport.upload=async()=>{attempts++;throw Error('unknown response');};
  assert.equal((await syncConcept(f.input,f.transport)).status,'pending');assert.equal((await syncConcept(f.input,f.transport)).status,'pending');assert.equal(attempts,1);assert.equal(f.calls.length,0);
});

test('ambiguous Element create recovers its exact saved UUID without another write',async t=>{
  const f=setup(t),create=f.transport.createElement;f.transport.createElement=async body=>{await create(body);throw Error('response lost');};
  assert.equal((await syncConcept(f.input,f.transport)).status,'pending');assert.equal((await syncConcept(f.input,f.transport)).status,'synced');
  assert.equal(f.calls.filter(c=>c[0]==='createElement').length,1);
});

test('a definite rejected Element write can be corrected without being stuck as ambiguous',async t=>{
  const f=setup(t),create=f.transport.createElement;f.transport.createElement=async()=>{const error=Error('handle taken');error.status=409;error.code='element_handle_taken';throw error;};
  assert.equal((await syncConcept(f.input,f.transport)).status,'conflict');
  f.input.concept.handle='corrected-klaus';f.transport.createElement=create;
  assert.equal((await syncConcept(f.input,f.transport)).status,'synced');assert.equal(f.calls.filter(c=>c[0]==='put').length,1);
});

test('an ambiguous revision recovers the applied head without publishing another version',async t=>{
  const f=setup(t);await syncConcept(f.input,f.transport);f.input.concept.name='Klaus in costume';const revise=f.transport.reviseElement;
  f.transport.reviseElement=async(id,body)=>{await revise(id,body);throw Error('reply lost');};
  assert.equal((await syncConcept(f.input,f.transport)).status,'pending');const result=await syncConcept(f.input,f.transport);assert.equal(result.status,'synced');assert.equal(result.revision,2);assert.equal(f.calls.filter(c=>c[0]==='reviseElement').length,1);
});

test('a changed selected variant creates a new revision while retaining old ID/hash mapping',async t=>{
  const f=setup(t);const first=await syncConcept(f.input,f.transport);
  const changed=Buffer.concat([png,Buffer.from('new-version')]);writeFileSync(f.input.reference.path,changed);f.input.reference.sha256=digest(changed);f.input.reference.asset_id=randomUUID();
  const next=await syncConcept(f.input,f.transport);assert.equal(next.element_id,first.element_id);assert.equal(next.revision,2);assert.notEqual(next.asset_id,first.asset_id);assert.equal(first.sha256,digest(png));
  assert.equal(f.calls.filter(c=>c[0]==='reviseElement').length,1);
});

test('a remote content mismatch and local post-review mutation cannot trigger writes',async t=>{
  const f=setup(t);const first=await syncConcept(f.input,f.transport),before=f.calls.length;f.assets.get(first.asset_id).sha256='0'.repeat(64);
  await assert.rejects(syncConcept(f.input,f.transport),/content.*match/i);assert.equal(f.calls.length,before);
  writeFileSync(f.input.reference.path,Buffer.concat([png,Buffer.from('changed')]));await assert.rejects(syncConcept(f.input,f.transport),/changed/i);assert.equal(f.calls.length,before);
});

test('external Element revisions are reported without overwriting the remote head',async t=>{
  const f=setup(t),first=await syncConcept(f.input,f.transport);const element=f.elements.get(first.element_id);element.currentRevision.number++;element.currentRevision.name='Remote editorial change';
  const before=f.calls.length,result=await syncConcept(f.input,f.transport);assert.equal(result.status,'conflict');assert.equal(f.calls.length,before);
});

test('a removed Element is recreated without deleting retained variants or other library items',async t=>{
  const f=setup(t),first=await syncConcept(f.input,f.transport);f.elements.delete(first.element_id);
  const next=await syncConcept(f.input,f.transport);assert.equal(next.status,'synced');assert.notEqual(next.element_id,first.element_id);assert.equal(next.asset_id,first.asset_id);
  assert.equal(f.calls.filter(c=>c[0]==='put').length,1);
});

test('a colliding handle gets a stable concept suffix and never adopts the unrelated Element',async t=>{
  const f=setup(t);const unrelated=randomUUID();f.elements.set(unrelated,{id:unrelated,handle:'young-klaus',kind:'character',archivedAt:null,currentRevision:{number:1,name:'Another project',images:[]}});
  const result=await syncConcept(f.input,f.transport);assert.notEqual(result.element_id,unrelated);assert.equal(result.handle,'young-klaus-'+f.input.concept.id.slice(0,8));assert.equal(f.elements.get(unrelated).currentRevision.name,'Another project');
});

test('a one-character local alias gets a qualified stable remote Element handle',async t=>{
  const f=setup(t);f.input.concept.handle='k';f.input.reference.name='k';
  const result=await syncConcept(f.input,f.transport);assert.equal(result.handle,'k-'+f.input.concept.id.slice(0,8));assert.equal(f.input.reference.name,'k');
});

test('mapping schema changes fail before sending new writes',async t=>{
  const f=setup(t);await syncConcept(f.input,f.transport);const folder=path.join(f.input.root,'bfl-library',readdirSync(path.join(f.input.root,'bfl-library'))[0]);const file=path.join(folder,f.input.concept.id+'.json');const state=JSON.parse(readFileSync(file));state.version=CONTRACT_VERSION+1;writeFileSync(file,JSON.stringify(state));
  const count=f.calls.length;await assert.rejects(syncConcept(f.input,f.transport),/mapping version/i);assert.equal(f.calls.length,count);
});

test('a renamed Element handle is a conflict even when its images and name match',async t=>{
  const f=setup(t),first=await syncConcept(f.input,f.transport);f.elements.get(first.element_id).handle='remote-renamed';
  const count=f.calls.length,result=await syncConcept(f.input,f.transport);assert.equal(result.status,'conflict');assert.equal(f.calls.length,count);
});

test('matching another account never reuses the first account mapping',async t=>{
  const f=setup(t),first=await syncConcept(f.input,f.transport);f.identity.userId=randomUUID();f.identity.workspaceId=randomUUID();f.assets.clear();f.elements.clear();
  const second=await syncConcept(f.input,f.transport);assert.notEqual(second.asset_id,first.asset_id);assert.notEqual(second.element_id,first.element_id);
});

test('explicit permission and character consent are checked before network writes',async t=>{
  const f=setup(t);await assert.rejects(syncConcept({...f.input,allowWrites:false},f.transport),/write|sync.*authoriz/i);
  f.input.concept.consent=false;await assert.rejects(syncConcept(f.input,f.transport),/consent|permission/i);assert.equal(f.calls.length,0);
});

test('qualified dry envelopes preserve source request fields and identity remains off signed PUT',async()=>{
  const id='11111111-1111-4111-8111-111111111111';
  assert.deepEqual(libraryEnvelope('upload',{kind:'image',purpose:'input',sha256:'a'.repeat(64),bytes:10,mime:'image/png'}),{method:'POST',path:'/api/cloud/uploads',body:{kind:'image',purpose:'input',sha256:'a'.repeat(64),bytes:10,mime:'image/png'}});
  assert.deepEqual(libraryEnvelope('finalize',{intentId:id}),{method:'POST',path:'/api/cloud/uploads/'+id+'/finalize',body:{}});
  assert.deepEqual(libraryEnvelope('renameAsset',{id,title:'Young Klaus'}),{method:'PATCH',path:'/api/cloud/assets/'+id,body:{title:'Young Klaus',onlyIfUnset:true}});
  let sent;const transport=createStudioLibraryTransport({session:{cookies:[]},cookieHeaderFor:()=> 'private-cookie',fetchImpl:async(url,init)=>{sent={url,init};return new Response('',{status:200});}});
  await transport.put('https://upload.example.invalid/file',png,'image/png');assert.equal(sent.init.credentials,'omit');assert.equal(sent.init.headers.cookie,undefined);assert.equal(sent.init.redirect,'error');assert.equal(CONTRACT_VERSION,1);
});

test('all frozen concept, graph and first-frame images sync while only concepts become Elements',async t=>{
  const f=setup(t),genericId=randomUUID(),frameId=randomUUID();
  const graph={...f.input.reference,asset_id:genericId,concept_id:null,name:'graph-image-1'};
  const first={...f.input.reference,asset_id:frameId,concept_id:null,name:'start-frame'};
  const inputs={concepts:[{id:f.input.concept.id,title:'Young Klaus',handle:'young-klaus',category:'Character',description:'A portrait',reference_consent:true,references:[f.input.reference.asset_id]}],references:[f.input.reference,graph],first_frame:first};
  const bindings=await syncFrozenInputs({root:f.input.root,inputs},f.transport);
  assert.equal(bindings.length,3);assert.ok(bindings.every(b=>b.status==='synced'));
  assert.equal(bindings[0].concept_id,f.input.concept.id);assert.equal(bindings[1].concept_id,genericId);assert.equal(bindings[2].concept_id,frameId);
  assert.equal(f.elements.size,1);assert.equal(f.calls.filter(c=>c[0]==='put').length,1);
});

test('generation resolves only reviewed local bytes to current-account image IDs and exact Element lineage',async t=>{
  const f=setup(t),binding=await syncConcept(f.input,f.transport);
  const request={root:f.input.root,kind:'Image',model:'flux-3-1-image',prompt:'@young-klaus waits.',media_refs:[f.input.reference],library_bindings:[binding]};
  const prepared=await prepareCloudMedia(request,{},f.transport);
  assert.deepEqual(prepared.request.reference_inputs,[{type:'image',source:'asset:'+binding.asset_id,name:'young-klaus'}]);
  assert.deepEqual(prepared.request.element_uses,[{bindingId:f.input.concept.id,elementId:binding.element_id,revisionNumber:binding.revision,handle:binding.handle,inputs:[{imageOrdinal:0,role:'images.0',ordinal:0}]}]);
  assert.equal(prepared.manifest.references[0].sha256,f.input.reference.sha256);
  await assert.rejects(prepareCloudMedia({...request,library_bindings:[]},{},f.transport),/binding|sync/i);
  f.identity.workspaceId=randomUUID();await assert.rejects(prepareCloudMedia(request,{},f.transport),/account|workspace/i);
});

test('imported saved concepts sync, reuse a deterministic safe journal, and preserve exact image lineage',async t=>{
  const f=setup(t),id='saved-concept-0123456789abcdef0123456789abcdef';
  f.input.reference={...f.input.reference,concept_id:id,name:'k'};
  const inputs={concepts:[{id,title:'Young Klaus',handle:'k',category:'Character',description:'AI-generated portrait',reference_consent:true,references:[f.input.reference.asset_id]}],references:[f.input.reference]};
  const bindings=await syncFrozenInputs({root:f.input.root,inputs},f.transport);
  assert.equal(bindings.length,1);assert.equal(bindings[0].status,'synced');assert.equal(bindings[0].concept_id,id);
  const folder=path.join(f.input.root,'bfl-library',readdirSync(path.join(f.input.root,'bfl-library'))[0]);
  const files=readdirSync(folder);assert.deepEqual(files,['05528169-194e-545a-9cdf-222c8fcb749a.json']);
  const state=JSON.parse(readFileSync(path.join(folder,files[0])));assert.equal(state.conceptId,id);assert.equal(state.providerConceptId,'05528169-194e-545a-9cdf-222c8fcb749a');
  assert.equal(bindings[0].handle,'k-05528169');
  const second=await syncFrozenInputs({root:f.input.root,inputs},f.transport);assert.equal(second[0].element_id,bindings[0].element_id);
  assert.equal(f.calls.filter(c=>c[0]==='put').length,1);assert.equal(f.calls.filter(c=>c[0]==='createElement').length,1);
  const prepared=await prepareCloudMedia({root:f.input.root,kind:'Image',model:'flux-3-1-image',prompt:'@k waits.',aspect_ratio:'16:9',resolution:'2k',submission_id:randomUUID(),media_refs:inputs.references,library_bindings:bindings},{},f.transport);
  const args=makeArguments(prepared.request,{configured:true,pricingRevision:'current',capabilities:[{task:'image',model:'flux-3-1-image',available:true}]});
  assert.equal(args.input.images[0],'asset:'+bindings[0].asset_id);assert.equal(args.elementUses[0].bindingId,id);
  assert.equal(args.elementUses[0].elementId,bindings[0].element_id);assert.equal(args.elementUses[0].revisionNumber,1);
  assert.equal(prepared.manifest.library_bindings[0].concept_id,id);
});

test('imported concepts with a shared prefix get distinct fallback handles and journals',async t=>{
  const f=setup(t),results=[];
  for(const id of ['saved-concept-0123456789abcdef0123456789abcdef','saved-concept-1123456789abcdef0123456789abcdef']) {
    results.push(await syncConcept({...f.input,reference:{...f.input.reference,concept_id:id},concept:{...f.input.concept,id,handle:'k'}},f.transport));
  }
  assert.equal(results[0].status,'synced');assert.equal(results[1].status,'synced');assert.notEqual(results[0].handle,results[1].handle);assert.notEqual(results[0].element_id,results[1].element_id);
  const folder=path.join(f.input.root,'bfl-library',readdirSync(path.join(f.input.root,'bfl-library'))[0]);assert.equal(readdirSync(folder).length,2);
});

test('unqualified local IDs and non-UUID remote IDs remain rejected before writes',async t=>{
  const f=setup(t);
  for(const id of ['../escape','saved-concept-../../escape','saved-concept-'+'a'.repeat(31),'saved-concept-'+'g'.repeat(32),'arbitrary-concept']) {
    await assert.rejects(syncConcept({...f.input,reference:{...f.input.reference,concept_id:id},concept:{...f.input.concept,id}},f.transport),/identit|concept/i);
  }
  assert.throws(()=>libraryEnvelope('revision',{id:'saved-concept-'+'a'.repeat(32),number:1}),/UUID/);
  assert.throws(()=>libraryEnvelope('asset',{id:'../escape'}),/UUID/);
  assert.equal(f.calls.length,0);
});

test('generation first frames remain asset keyframes and local post-review changes fail before remote submission',async t=>{
  const f=setup(t);const reference={...f.input.reference,concept_id:null,name:'start-frame'};
  const bindings=await syncFrozenInputs({root:f.input.root,inputs:{references:[],concepts:[],first_frame:reference}},f.transport);
  const request={root:f.input.root,kind:'Video',model:'flux-3-max',media_refs:[],first_frame:reference,library_bindings:bindings};
  const prepared=await prepareCloudMedia(request,{},f.transport);assert.equal(prepared.request.first_frame_data,'asset:'+bindings[0].asset_id);assert.equal(prepared.request.element_uses,undefined);
  writeFileSync(reference.path,Buffer.concat([png,Buffer.from('changed')]));await assert.rejects(prepareCloudMedia(request,{},f.transport),/changed/i);
});

test('timed video uses verified asset keyframes through one compact guarded POST and recovery',async t=>{
  const f=setup(t),first={...f.input.reference,concept_id:null,name:'outgoing-frame'},id=randomUUID(),file=path.join(f.input.root,'assets',id+'.png'),bytes=Buffer.concat([png,Buffer.from('girl coverage')]);writeFileSync(file,bytes);
  const girl={...first,asset_id:id,path:file,sha256:digest(bytes),name:'girl-coverage',role:'timed-keyframe'};
  const inputs={concepts:[],references:[],first_frame:first,timed_keyframes:[{seconds:1.5,image:girl},{seconds:3,image:first}]};
  const bindings=await syncFrozenInputs({root:f.input.root,inputs},f.transport);assert.equal(bindings.length,2);assert.ok(bindings.every(b=>b.status==='synced'));assert.equal(f.elements.size,0);assert.equal(f.calls.filter(c=>c[0]==='put').length,2);
  const config={configured:true,pricingRevision:'current',capabilities:[{task:'video',model:'flux-3-video',available:true},{task:'video',model:'flux-3-max',available:true}]},submission=randomUUID();
  const request={root:f.input.root,kind:'Video',model:'flux-3-max',seconds:5,resolution:'fhd',aspect_ratio:'16:9',prompt:'The camera reveals the girl and returns.',submission_id:submission,first_frame:first,timed_keyframes:inputs.timed_keyframes,library_bindings:bindings};
  const media=await prepareCloudMedia(request,{},f.transport),args=makeArguments(media.request,config);
  const firstSource='asset:'+bindings[0].asset_id,girlSource='asset:'+bindings[1].asset_id;
  const expectedFrames=[[0,firstSource],[1.5,girlSource],[3,firstSource]];assert.deepEqual(args.input.keyframes,expectedFrames);assert.equal(media.request.first_frame_data,firstSource);assert.deepEqual(media.request.timed_keyframe_inputs,[{seconds:1.5,source:girlSource},{seconds:3,source:firstSource}]);
  assert.deepEqual(makeArguments({...media.request,model:'flux-3-video'},config).input.keyframes,expectedFrames);
  assert.deepEqual(media.manifest.timed_keyframes.map(frame=>frame.seconds),[1.5,3]);assert.equal(media.manifest.timed_keyframes[0].image.sha256,girl.sha256);assert.deepEqual(media.manifest.library_bindings.map(binding=>binding.asset_id),[bindings[0].asset_id,bindings[1].asset_id,bindings[0].asset_id]);
  const core={task:'video',model:request.model,input:args.input,pricingRevision:'current',submissionId:submission},cookie='studio=fake-account-A';let posts=0,body;
  const guarded=guardedGenerationFetch('video',args,async(_url,init)=>{posts++;body=JSON.parse(init.body);return new Response('{}');},digest(cookie));
  const remote={id:submission,task:'video',model:request.model,state:'running',request:{task:'video',model:request.model,submissionId:submission,input:args.input}};
  const dependencies={dry:()=>augmentLearnedEnvelope('video',args,core),send:async()=>{await guarded('https://bfl-studio.preview.bfl.ai/api/cloud/requests',{method:'POST',headers:{cookie},body:JSON.stringify(core)});return {ok:true,class:'ok',write:'applied'};},lookup:async()=>remote},folder=path.join(f.input.root,'bfl-jobs',submission);
  await submitOnce(folder,media.request,config,dependencies);await submitOnce(folder,media.request,config,dependencies);assert.equal(posts,1);assert.deepEqual(body.input.keyframes,expectedFrames);assert.deepEqual(JSON.parse(readFileSync(path.join(folder,'request.json'))),body);
  const changed=structuredClone(remote);changed.request.input.keyframes[1][0]=1.6;await assert.rejects(recoverSavedOnce(folder,submission,async()=>changed),/input differs/i);assert.equal(posts,1);
  const changedImage=structuredClone(remote);changedImage.request.input.keyframes[1][1]='asset:'+randomUUID();await assert.rejects(recoverSavedOnce(folder,submission,async()=>changedImage),/input differs/i);assert.equal(posts,1);
  await assert.rejects(prepareCloudMedia({...request,library_bindings:[bindings[0]]},{},f.transport),/binding|sync/i);
  await assert.rejects(prepareCloudMedia({...request,library_bindings:[...bindings,bindings[1]]},{},f.transport),/unambiguous.*binding/i);
  const otherAccount=structuredClone(bindings);otherAccount[1].identity.workspaceId=randomUUID();await assert.rejects(prepareCloudMedia({...request,library_bindings:otherAccount},{},f.transport),/account|workspace/i);
  const identity=f.transport.identity;let identityReads=0;f.transport.identity=async()=>({...await identity(),...(++identityReads>1?{workspaceId:randomUUID()}:{})});
  await assert.rejects(prepareCloudMedia(request,{},f.transport),/account changed/i);f.transport.identity=identity;
  const before=f.calls.length;f.assets.get(bindings[1].asset_id).sha256='0'.repeat(64);await assert.rejects(prepareCloudMedia(request,{},f.transport),/content.*match/i);assert.equal(f.calls.length,before);
  writeFileSync(girl.path,Buffer.concat([bytes,Buffer.from('changed')]));await assert.rejects(prepareCloudMedia(request,{},f.transport),/changed/i);assert.equal(f.calls.length,before);
});

test('Max and full timed request bodies match the captured browser asset conversion digest',async t=>{
  const f=setup(t),first={...f.input.reference,concept_id:null,name:'outgoing-frame'},id=randomUUID(),file=path.join(f.input.root,'assets',id+'.png'),bytes=Buffer.concat([png,Buffer.from('girl coverage')]);writeFileSync(file,bytes);
  const girl={...first,asset_id:id,path:file,sha256:digest(bytes),name:'girl-coverage'};
  const remoteIds=['c8f0b9a3-a64b-4546-b874-60f4612fb55a','a743fc8a-e2e6-42af-b5b6-ca4aab9f643a'];
  const bindings=[first,girl].map((reference,index)=>({status:'synced',identity:{userId:f.identity.userId,workspaceId:f.identity.workspaceId},concept_id:reference.asset_id,variant_asset_id:reference.asset_id,sha256:reference.sha256,asset_id:remoteIds[index]}));
  bindings.forEach(binding=>f.assets.set(binding.asset_id,{id:binding.asset_id,kind:'image',sha256:binding.sha256}));
  const config={configured:true,pricingRevision:'current',capabilities:[{task:'video',model:'flux-3-video',available:true},{task:'video',model:'flux-3-max',available:true}]};
  // SHA-256 of the tuple list emitted by captured modules 22801/45427 in the offline diagnostic.
  const browserConversionDigest='afa185926a5158ec7187edfc24f979f947501c9d6f387fb63ce7345a32220d1b';
  for(const model of ['flux-3-max','flux-3-video']) {
    const request={root:f.input.root,kind:'Video',model,seconds:5,resolution:'fhd',aspect_ratio:'16:9',prompt:'The camera reveals the girl and returns.',submission_id:randomUUID(),first_frame:first,timed_keyframes:[{seconds:1.5,image:girl},{seconds:3,image:first}],library_bindings:bindings};
    const media=await prepareCloudMedia(request,{},f.transport),args=makeArguments(media.request,config);
    const body=augmentLearnedEnvelope('video',args,{task:'video',model,input:args.input,pricingRevision:'current',submissionId:request.submission_id});
    assert.equal(digest(JSON.stringify(body.input.keyframes)),browserConversionDigest);
    assert.equal(body.model,model);assert.equal(body.input.mode,'i2v');assert.equal(body.input.duration,5);
    assert.ok(Buffer.byteLength(JSON.stringify(body))<1024);assert.equal(JSON.stringify(body).includes('data:image/'),false);
  }
  assert.equal(f.calls.length,0);
});

test('invalid timed frame sets cannot reach a library write',async t=>{
  const f=setup(t),image={...f.input.reference,concept_id:null};
  await assert.rejects(syncFrozenInputs({root:f.input.root,inputs:{references:[],concepts:[],first_frame:image,timed_keyframes:[{seconds:0,image}]}},f.transport),/timed|keyframe/i);assert.equal(f.calls.length,0);
  await assert.rejects(syncFrozenInputs({root:f.input.root,inputs:{references:[],concepts:[],first_frame:image,timed_keyframes:[{seconds:1.5,image:{...image,sha256:undefined}}]}},f.transport),/freeze/i);assert.equal(f.calls.length,0);
});

test('a reviewed older Element revision keeps its original image after a new variant is published',async t=>{
  const f=setup(t),original={...f.input.reference},binding=await syncConcept(f.input,f.transport);
  const changed=Buffer.concat([png,Buffer.from('new variant')]),id=randomUUID(),file=path.join(f.input.root,'assets',id+'.png');writeFileSync(file,changed);
  f.input.reference={...original,asset_id:id,path:file,sha256:digest(changed)};const newer=await syncConcept(f.input,f.transport);assert.equal(newer.revision,2);
  const prepared=await prepareCloudMedia({root:f.input.root,kind:'Image',media_refs:[original],library_bindings:[binding]},{},f.transport);
  assert.equal(prepared.request.reference_inputs[0].source,'asset:'+binding.asset_id);assert.equal(prepared.request.element_uses[0].revisionNumber,1);
});

test('synced selected bytes reach one exact guarded generation body and duplicate submit recovers',async t=>{
  const f=setup(t),binding=await syncConcept(f.input,f.transport),submission=randomUUID();
  const config={configured:true,pricingRevision:'current',capabilities:[{task:'image',model:'flux-3-1-image',available:true}]};
  const request={root:f.input.root,kind:'Image',model:'flux-3-1-image',prompt:'@young-klaus waits.',aspect_ratio:'16:9',resolution:'2k',submission_id:submission,media_refs:[f.input.reference],library_bindings:[binding]};
  const media=await prepareCloudMedia(request,{},f.transport),args=makeArguments(media.request,config);
  const core={task:'image',model:request.model,input:args.input,pricingRevision:'current',submissionId:submission};let posts=0,body;
  const cookie='studio=fake-account-A';
  const guarded=guardedGenerationFetch('image',args,async(url,init)=>{posts++;body=JSON.parse(init.body);return new Response('{}');},digest(cookie));
  const dependencies={dry:()=>augmentLearnedEnvelope('image',args,core),send:async()=>{await guarded('https://bfl-studio.preview.bfl.ai/api/cloud/requests',{method:'POST',headers:{cookie},body:JSON.stringify(core)});return {ok:true,write:'applied'};},lookup:async()=>({id:submission,task:'image',model:request.model,state:'running',request:{submissionId:submission,input:args.input},elementUses:args.elementUses})};
  const folder=path.join(f.input.root,'bfl-jobs',submission);await submitOnce(folder,media.request,config,dependencies);await submitOnce(folder,media.request,config,dependencies);
  assert.equal(posts,1);assert.equal(body.input.prompt,'the young klaus from image 1 waits.');assert.equal(body.input.images[0],'asset:'+binding.asset_id);assert.equal(body.elementUses[0].revisionNumber,binding.revision);
  assert.deepEqual(JSON.parse(readFileSync(path.join(folder,'request.json'))),body);assert.equal(request.prompt,'@young-klaus waits.');
});
