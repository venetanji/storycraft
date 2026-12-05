import test from 'node:test';
import assert from 'node:assert/strict';
import {mkdtempSync,mkdirSync,writeFileSync,readFileSync,existsSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import path from 'node:path';
import {createHash,randomUUID} from 'node:crypto';
import {prepareCloudMedia} from './bfl-library.mjs';
import {makeArguments,submitOnce,guardedGenerationFetch} from './studio-contract.mjs';
const png=Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+jD1sAAAAASUVORK5CYII=','base64');
function fixture(t) {
  const root=mkdtempSync(path.join(tmpdir(),'storycraft-sheet-'));mkdirSync(path.join(root,'assets'));t.after(()=>rmSync(root,{recursive:true,force:true}));
  const identity={userId:randomUUID(),workspaceId:randomUUID(),role:'owner',mode:'on'},assetId=randomUUID(),remote=randomUUID(),file=path.join(root,'assets',assetId+'.png'),sha256=createHash('sha256').update(png).digest('hex');writeFileSync(file,png);
  const reference={asset_id:assetId,concept_id:null,path:file,sha256,name:'character-sheet-source'};
  const binding={status:'synced',identity:{userId:identity.userId,workspaceId:identity.workspaceId},concept_id:assetId,variant_asset_id:assetId,sha256,asset_id:remote};
  const config={configured:true,pricingRevision:'reviewed-revision',capabilities:[{task:'character-sheet',model:'character-sheet-v1',available:true}],limits:{}};
  const request={root,kind:'Image',model:'character-sheet-v1',prompt:'',submission_id:randomUUID(),character_sheet:{preset:'front-back',mode:'fast'},media_refs:[reference],library_bindings:[binding]};
  let identityReads=0;
  const transport={identity:async()=>{identityReads++;return structuredClone(identity);},assets:async()=>({items:[{id:remote,kind:'image'}]}),hashAsset:async()=>sha256};
  return {root,identity,remote,reference,binding,config,request,transport,get identityReads(){return identityReads;}};
}
async function freeze(f) {
  const media=await prepareCloudMedia(f.request,{},f.transport),args=makeArguments(media.request,f.config),envelope={task:'character-sheet',...args};
  return {...media.request,pricing_revision:f.config.pricingRevision,studio_envelope:envelope,studio_identity:{userId:f.identity.userId,workspaceId:f.identity.workspaceId}};
}
test('sheet source becomes exact task/tool envelope through existing media validation',async t=>{
  const f=fixture(t),media=await prepareCloudMedia(f.request,{},f.transport),args=makeArguments(media.request,f.config);
  assert.deepEqual({task:'character-sheet',...args},{task:'character-sheet',input:{source:'asset:'+f.remote,preset:'front-back',mode:'fast'},tool:'character-sheet',pricingRevision:'reviewed-revision',submissionId:f.request.submission_id});
  assert.equal(media.request.element_uses,undefined);assert.equal(media.manifest.library_bindings[0].sha256,f.reference.sha256);
});
test('sheet submission uses one guarded POST and exact saved recovery without model on wire',async t=>{
  const f=fixture(t),request=await freeze(f),folder=path.join(f.root,'bfl-jobs',request.submission_id),cookie='test-only-session',fingerprint=createHash('sha256').update(cookie).digest('hex');let posts=0,record;
  const adapters={dry:(task,args)=>({task,...args}),send:async(task,args)=>{
    const guarded=guardedGenerationFetch(task,args,async(_url,init)=>{posts++;const body=JSON.parse(init.body);assert.equal(body.model,undefined);record={id:randomUUID(),task,model:'character-sheet-v1',state:'ready',request:body,outputs:[{id:f.remote,kind:'image'}]};return new Response('{}',{status:200});},fingerprint);
    await guarded('https://bfl-studio.preview.bfl.ai/api/cloud/requests',{method:'POST',headers:{cookie},body:JSON.stringify({task,...args})});return {ok:true,write:'applied'};
  },lookup:async()=>record};
  const first=await submitOnce(folder,request,f.config,adapters);assert.equal(first.status,'completed');assert.equal(first.outputs[0].kind,'image');
  assert.deepEqual(JSON.parse(readFileSync(path.join(folder,'request.json'))),request.studio_envelope);
  await submitOnce(folder,request,f.config,adapters);assert.equal(posts,1);
});
test('missing, multiple and invalid sheet sources fail before provider reads',async t=>{
  const f=fixture(t);
  for(const patch of [{media_refs:[]},{media_refs:[f.reference,f.reference]},{character_sheet:{preset:'ref4',headless:true}},{first_frame:f.reference},{character_sheet_source:f.reference}])await assert.rejects(prepareCloudMedia({...f.request,...patch},{},f.transport));
  assert.equal(f.identityReads,0);
});
test('stale revision, changed options and another account fail before attempt allocation',async t=>{
  const f=fixture(t),request=await freeze(f),folder=path.join(f.root,'bfl-jobs',request.submission_id),never=()=>{throw Error('No submission permitted');};
  for(const [candidate,config]of [[request,{...f.config,pricingRevision:'changed'}],[{...request,character_sheet:{preset:'hero',mode:'fast'}},f.config],[{...request,studio_identity:{userId:'other',workspaceId:f.identity.workspaceId}},f.config]])await assert.rejects(submitOnce(folder,candidate,config,{dry:(task,args)=>({task,...args}),send:never,lookup:never}));
  assert.equal(existsSync(path.join(folder,'attempt.json')),false);
});
