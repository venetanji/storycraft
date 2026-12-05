// Request contracts adapted from BFL Studio's 2026-12-04 CloudUploads and Elements client.
// Evidence and source hashes: media/storycraft/bfl-concepts-20261204/README.md.
import {createHash,randomUUID} from 'node:crypto';
import {existsSync,mkdirSync,openSync,closeSync,fsyncSync,readFileSync,writeFileSync,renameSync,unlinkSync} from 'node:fs';
import path from 'node:path';
import {materializeMedia,validateTimedKeyframes} from './media-inputs.mjs';
import {normalizeCharacterSheetOptions} from './character-sheet-contract.mjs';
import {SITE,UUID} from './studio-contract.mjs';

export const CONTRACT_VERSION=1;
const ORIGIN='https://'+SITE;
const hash=value=>createHash('sha256').update(value).digest('hex');
const HANDLE=/^[a-z0-9][a-z0-9_-]{1,31}$/;
const LOCAL_HANDLE=/^[a-z0-9][a-z0-9_-]{0,31}$/;
const IMAGE_LIMIT=32*1024*1024;
const definiteRejection=error=>[400,401,403,404,409,413,415,422].includes(error?.status);

function providerConceptId(id) {
  if(typeof id!=='string')throw Error('A qualified local concept identity is required');
  if(UUID.test(id))return id;
  if(!/^saved-concept-[a-f0-9]{32}$/.test(id))throw Error('A qualified local concept identity is required');
  // UUIDv5/DNS keeps imported identities stable without using opaque IDs as paths.
  const bytes=createHash('sha1').update(Buffer.from('6ba7b8109dad11d180b400c04fd430c8','hex')).update('storycraft:bfl-library:concept:'+id).digest().subarray(0,16);
  bytes[6]=(bytes[6]&0x0f)|0x50;bytes[8]=(bytes[8]&0x3f)|0x80;
  const hex=bytes.toString('hex');return [hex.slice(0,8),hex.slice(8,12),hex.slice(12,16),hex.slice(16,20),hex.slice(20)].join('-');
}

export function libraryEnvelope(action,args={}) {
  const id=value=>{if(!UUID.test(value??''))throw Error('A valid remote asset or Element UUID is required');return encodeURIComponent(value);};
  switch(action) {
    case 'identity':return {method:'GET',path:'/api/cloud/session'};
    case 'asset':return {method:'GET',path:'/api/cloud/assets/'+id(args.id)};
    case 'assets': {
      const query=new URLSearchParams();
      if(args.ids)query.set('ids',args.ids.map(value=>decodeURIComponent(id(value))).join(','));
      else {query.set('limit',String(args.limit??100));if(args.before)query.set('before',JSON.stringify(args.before));}
      return {method:'GET',path:'/api/cloud/assets?'+query};
    }
    case 'elements':return {method:'GET',path:'/api/cloud/elements'+(args.archived?'?archived=1':'')};
    case 'revision': {
      if(!Number.isSafeInteger(args.number)||args.number<1||args.number>1e6)throw Error('Invalid Element revision number');
      return {method:'GET',path:'/api/cloud/elements/'+id(args.id)+'/revisions/'+args.number};
    }
    case 'handles':return {method:'GET',path:'/api/cloud/elements/handles'};
    case 'upload':return {method:'POST',path:'/api/cloud/uploads',body:args};
    case 'finalize': {
      if(typeof args.intentId!=='string'||!args.intentId)throw Error('An upload intent ID is required');
      return {method:'POST',path:'/api/cloud/uploads/'+encodeURIComponent(args.intentId)+'/finalize',body:{}};
    }
    case 'createElement':return {method:'POST',path:'/api/cloud/elements',body:args};
    case 'reviseElement':return {method:'POST',path:'/api/cloud/elements/'+id(args.id)+'/revisions',body:args.body};
    case 'renameAsset':return {method:'PATCH',path:'/api/cloud/assets/'+id(args.id),body:{title:args.title,onlyIfUnset:true}};
    default:throw Error('Unqualified BFL library action');
  }
}

export function createStudioLibraryTransport({session,cookieHeaderFor,fetchImpl=fetch}) {
  async function request(action,args) {
    const envelope=libraryEnvelope(action,args),url=ORIGIN+envelope.path;
    const response=await fetchImpl(url,{method:envelope.method,headers:{accept:'application/json',cookie:cookieHeaderFor(session.cookies,url),...(envelope.body===undefined?{}:{'content-type':'application/json',origin:ORIGIN})},...(envelope.body===undefined?{}:{body:JSON.stringify(envelope.body)}),redirect:'error',signal:AbortSignal.timeout(60000)});
    const data=await response.json().catch(()=>null);
    if(!response.ok) {
      const error=Error('BFL library HTTP '+response.status);error.status=response.status;
      error.code=typeof data?.code==='string'&&/^[a-z_]+$/.test(data.code)?data.code:undefined;throw error;
    }
    return data;
  }
  return {
    identity:()=>request('identity'),asset:id=>request('asset',{id}),assets:args=>request('assets',args),elements:args=>request('elements',args),handles:()=>request('handles'),
    revision:(id,number)=>request('revision',{id,number}),
    upload:args=>request('upload',args),finalize:intentId=>request('finalize',{intentId}),
    createElement:args=>request('createElement',args),reviseElement:(id,body)=>request('reviseElement',{id,body}),
    renameAsset:(id,title)=>request('renameAsset',{id,title}),
    async put(url,bytes,mime) {
      const target=new URL(url);if(target.protocol!=='https:'||target.username||target.password||target.hash)throw Error('Invalid upload authorization URL');
      const response=await fetchImpl(target.href,{method:'PUT',body:bytes,headers:{'Content-Type':mime},credentials:'omit',redirect:'error',signal:AbortSignal.timeout(120000)});
      if(!response.ok)throw Error('BFL image transfer HTTP '+response.status);
    },
    async hashAsset(assetId) {
      if(!UUID.test(assetId))throw Error('Invalid remote image UUID');
      let url=ORIGIN+'/api/cloud/assets/'+assetId+'/media?r=original';
      for(let redirects=0;redirects<6;redirects++) {
        const target=new URL(url);if(target.protocol!=='https:'||target.username||target.password||target.hash)throw Error('Invalid media redirect');
        const response=await fetchImpl(url,{headers:target.origin===ORIGIN?{cookie:cookieHeaderFor(session.cookies,url)}:{},credentials:'omit',redirect:'manual',signal:AbortSignal.timeout(120000)});
        if(response.status>=300&&response.status<400) {
          const location=response.headers.get('location');if(!location)throw Error('Missing media redirect');
          url=new URL(location,url).href;await response.body?.cancel();continue;
        }
        if(!response.ok)throw Error('BFL image readback HTTP '+response.status);
        const digest=createHash('sha256');let bytes=0;
        for await(const chunk of response.body) {bytes+=chunk.length;if(bytes>IMAGE_LIMIT)throw Error('BFL reference readback exceeds 32 MiB');digest.update(chunk);}
        return digest.digest('hex');
      }
      throw Error('Too many BFL media redirects');
    },
  };
}

function journal(root,identity,conceptId,providerId) {
  const directory=path.join(root,'bfl-library',hash(JSON.stringify([identity.userId,identity.workspaceId])));
  mkdirSync(directory,{recursive:true,mode:0o700});
  const file=path.join(directory,providerId+'.json'),lock=file+'.lock';
  try {const fd=openSync(lock,'wx',0o600);writeFileSync(fd,String(process.pid));closeSync(fd);}
  catch(error) {
    if(error.code!=='EEXIST')throw error;
    const owner=Number(readFileSync(lock,'utf8'));let active=true;
    if(Number.isSafeInteger(owner)&&owner>0)try {process.kill(owner,0);}catch(error){if(error.code==='ESRCH')active=false;}
    if(active)throw Error('This concept is already syncing. Wait for its current sync.');
    unlinkSync(lock);const fd=openSync(lock,'wx',0o600);writeFileSync(fd,String(process.pid));closeSync(fd);
  }
  let data;
  try {
    data=existsSync(file)?JSON.parse(readFileSync(file,'utf8')):{version:CONTRACT_VERSION,identity:{userId:identity.userId,workspaceId:identity.workspaceId},conceptId,...(providerId!==conceptId?{providerConceptId:providerId}:{}),variants:{}};
    if(data.version!==CONTRACT_VERSION||data.conceptId!==conceptId||(data.providerConceptId??conceptId)!==providerId||data.identity?.userId!==identity.userId||data.identity?.workspaceId!==identity.workspaceId)throw Error('BFL library mapping version or account changed. Review the mapping before syncing.');
  }catch(error){unlinkSync(lock);throw error;}
  return {data,save(){
    const temporary=file+'.'+randomUUID()+'.tmp',fd=openSync(temporary,'wx',0o600);
    try {writeFileSync(fd,JSON.stringify(data,null,2)+'\n');fsyncSync(fd);}finally{closeSync(fd);}
    renameSync(temporary,file);const directoryFd=openSync(directory,'r');try{fsyncSync(directoryFd);}finally{closeSync(directoryFd);}
  },close(){unlinkSync(lock);}};
}

const revisionPayload=element=>({name:element.currentRevision.name,description:element.currentRevision.description??null,assetIds:[...element.currentRevision.images].sort((a,b)=>a.ordinal-b.ordinal).map(image=>image.assetId)});
const samePayload=(element,body)=>JSON.stringify(revisionPayload(element))===JSON.stringify({name:body.name,description:body.description??null,assetIds:body.assetIds});

export async function syncConcept(input,transport) {
  const {root,reference,concept,publishElement=true}=input;
  if(input.allowWrites!==true)throw Error('Concept sync writes require explicit authorization');
  const providerId=providerConceptId(concept?.id);
  if(!UUID.test(reference?.asset_id??'')||reference.concept_id!==concept.id)throw Error('The selected concept and image identities do not match');
  if(!LOCAL_HANDLE.test(concept.handle??''))throw Error('Concept handles require 1-32 lowercase letters, numbers, - or _, starting with a letter or number');
  if(typeof concept.name!=='string'||!concept.name.trim()||concept.name.trim().length>80||(concept.description??'').length>400)throw Error('BFL Element names require 1-80 characters and descriptions at most 400');
  if(!['character','product','style'].includes(concept.kind))throw Error('Choose a qualified BFL Element kind: character, product or style');
  if(publishElement&&concept.kind==='character'&&concept.consent!==true)throw Error('Character sync requires confirmation of permission or an AI-generated character');
  if(!/^[a-f0-9]{64}$/.test(reference.sha256??''))throw Error('A reviewed image SHA-256 is required before library sync');
  // Reuse the generation adapter's canonical containment, signature, size and reviewed-byte checks.
  const media=materializeMedia({root,media_refs:[reference]},input.limits);
  const manifest=media.manifest.references[0],bytes=Buffer.from(media.request.reference_inputs[0].source.split(',')[1],'base64');
  const identity=await transport.identity();
  if(!identity?.userId||!identity.workspaceId||identity.mode!=='on'||!['owner','admin','editor'].includes(identity.role))throw Error('This BFL account does not permit library writes');
  const store=journal(root,identity,concept.id,providerId),state=store.data;
  const key=reference.asset_id+':'+manifest.sha256;
  const variant=state.variants[key]??={assetId:reference.asset_id,sha256:manifest.sha256,startedAt:new Date().toISOString()};
  const pending=message=>({status:'pending',concept_id:concept.id,variant_asset_id:reference.asset_id,sha256:manifest.sha256,message});
  const elementFailure=(error,message)=>{
    if(!definiteRejection(error))return pending(message);
    delete state.elementAttempt;store.save();
    return {status:'conflict',message:'BFL rejected the Element write (HTTP '+error.status+'). Correct its handle, metadata or permission before syncing again.'};
  };
  const assertIdentity=async()=>{const next=await transport.identity();if(next.userId!==identity.userId||next.workspaceId!==identity.workspaceId||next.mode!=='on'||!['owner','admin','editor'].includes(next.role))throw Error('The BFL account or write permission changed during sync');};
  async function checkedAsset(id) {
    const page=await transport.assets({ids:[id]});if(!Array.isArray(page?.items))throw Error('Unexpected BFL asset metadata');
    const asset=page.items.find(asset=>asset.id===id);if(!asset)return null;
    if(asset.kind!=='image'||await transport.hashAsset(id)!==manifest.sha256)throw Error('Remote image content does not match the reviewed reference');
    return asset;
  }
  async function recoverUpload() {
    const page=await transport.assets({limit:100});if(!Array.isArray(page?.items))throw Error('Unexpected BFL asset metadata');
    const since=Date.parse(variant.startedAt)-60000;
    const candidates=page.items.filter(asset=>asset.kind==='image'&&asset.origin==='upload'&&Date.parse(asset.createdAt)>=since);
    if(candidates.length>8)return null;
    for(const asset of candidates)if(await transport.hashAsset(asset.id)===manifest.sha256)return asset.id;
    return null;
  }
  try {
    store.save();
    if(variant.remoteAssetId) {
      if(!await checkedAsset(variant.remoteAssetId)) {delete variant.remoteAssetId;delete variant.upload;store.save();}
    }
    if(!variant.remoteAssetId&&input.knownAssetId) {
      if(await checkedAsset(input.knownAssetId)){variant.remoteAssetId=input.knownAssetId;store.save();}
    }
    if(!variant.remoteAssetId&&variant.upload) {
      const recovered=await recoverUpload();
      if(!recovered)return pending('Upload result is unconfirmed. Read the Studio library before any retry; no upload was repeated.');
      variant.remoteAssetId=recovered;variant.upload.stage='recovered';store.save();
    }
    if(!variant.remoteAssetId) {
      await assertIdentity();variant.upload={stage:'authorization_sent'};store.save();
      let authorization;
      try {authorization=await transport.upload({kind:'image',purpose:'input',sha256:manifest.sha256,bytes:bytes.length,mime:manifest.mime});}
      catch {variant.upload.stage='authorization_unknown';store.save();return pending('Upload authorization is unconfirmed. No POST will be retried automatically.');}
      if(authorization?.status==='existing') {
        const id=authorization.asset?.id;if(!UUID.test(id??'')||!await checkedAsset(id))throw Error('The deduplicated BFL image is unavailable');
        variant.remoteAssetId=id;variant.upload.stage='existing';store.save();
      }else {
        if(authorization?.status!=='upload'||!authorization.intentId||!Number.isFinite(Date.parse(authorization.expiresAt))||Date.parse(authorization.expiresAt)<=Date.now())throw Error('Unexpected or expired BFL upload authorization');
        variant.upload={stage:'put_sent',intentId:authorization.intentId};store.save();await assertIdentity();
        try {await transport.put(authorization.url,bytes,manifest.mime);}
        catch {variant.upload.stage='put_unknown';store.save();return pending('Image transfer is unconfirmed. No image bytes will be resent automatically.');}
        await assertIdentity();variant.upload.stage='finalize_sent';store.save();
        let final;
        try {final=await transport.finalize(authorization.intentId);}
        catch {variant.upload.stage='finalize_unknown';store.save();return pending('Upload finalization is unconfirmed. Recovery uses library readback without another POST.');}
        if(!['finalized','already_finalized','duplicate'].includes(final?.status)||!UUID.test(final.assetId??''))throw Error('BFL did not confirm a finalized image');
        variant.remoteAssetId=final.assetId;variant.upload.stage='finalized';store.save();
        if(!await checkedAsset(final.assetId))throw Error('The finalized image is not available for readback');
      }
    }
    const metadata=async()=>{
      const asset=transport.asset?await transport.asset(variant.remoteAssetId):(await transport.assets({ids:[variant.remoteAssetId]})).items?.find(asset=>asset.id===variant.remoteAssetId);
      if(!asset||asset.id!==variant.remoteAssetId||asset.kind!=='image')throw Error('The confirmed BFL image disappeared before library readback');
      return asset;
    };
    let assetMetadata=await metadata();
    if(input.nameAsset===true&&!assetMetadata.title?.trim()) {
      if(variant.naming&&variant.naming.stage!=='rejected')return pending('Media naming is unconfirmed. Read its title before any PATCH retry.');
      await assertIdentity();variant.naming={stage:'sent',title:concept.name.trim()};store.save();
      try {await transport.renameAsset(variant.remoteAssetId,variant.naming.title);}
      catch(error) {
        if(definiteRejection(error)){variant.naming.stage='rejected';store.save();return {status:'conflict',message:'BFL rejected the media title (HTTP '+error.status+'). Review permission before naming again.'};}
        variant.naming.stage='unknown';store.save();return pending('Media naming is unconfirmed. Recovery reads its title without another PATCH.');
      }
      assetMetadata=await metadata();
      if(!assetMetadata.title?.trim())return pending('The media title has not appeared in library readback. No PATCH was repeated.');
    }
    if(assetMetadata.title?.trim()&&variant.naming){variant.naming.stage='confirmed';variant.naming.actualTitle=assetMetadata.title;store.save();}
    const result={status:'synced',identity:{userId:identity.userId,workspaceId:identity.workspaceId},concept_id:concept.id,variant_asset_id:reference.asset_id,sha256:manifest.sha256,asset_id:variant.remoteAssetId,asset_title:assetMetadata.title??null};
    if(!publishElement)return result;
    const response=await transport.elements();if(!Array.isArray(response?.elements))throw Error('Unexpected BFL Element library');
    const elements=response.elements;
    let element=state.elementId?elements.find(element=>element.id===state.elementId&&!element.archivedAt):null;
    const body={name:concept.name.trim(),description:concept.description?.trim()||null,assetIds:[variant.remoteAssetId],...(concept.kind==='character'?{consent:true}:{})};
    if(element&&element.kind!==concept.kind)return {status:'conflict',message:'The remote Element type changed. Review its binding before sync.'};
    if(element&&(element.incomplete||element.handle!==state.elementHandle))return {status:'conflict',message:'The remote Element handle changed or its images are incomplete. Review its binding before sync.'};
    if(element&&samePayload(element,body)) {
      state.elementNumber=element.currentRevision.number;state.elementFingerprint=hash(JSON.stringify(revisionPayload(element)));delete state.elementAttempt;store.save();
    } else if(state.elementAttempt) {
      return pending('The Element write is unconfirmed or conflicted. Its saved UUID is checked before any new write.');
    } else if(element) {
      if(element.handle!==state.elementHandle||element.currentRevision.number!==state.elementNumber||hash(JSON.stringify(revisionPayload(element)))!==state.elementFingerprint)return {status:'conflict',message:'The remote Element was edited after sync. Review those changes before publishing a new revision.'};
      await assertIdentity();const request={baseNumber:element.currentRevision.number,clientSaveId:randomUUID(),...body};
      state.elementAttempt={kind:'revision',id:element.id,body:request};store.save();
      try {await transport.reviseElement(element.id,request);}catch(error){return elementFailure(error,'Element revision is unconfirmed. Its current revision will be read before any retry.');}
      const readback=await transport.elements();element=readback.elements?.find(e=>e.id===state.elementId);
      if(!element||!samePayload(element,body))return pending('Element revision has not appeared in library readback. No POST was repeated.');
      state.elementNumber=element.currentRevision.number;state.elementFingerprint=hash(JSON.stringify(revisionPayload(element)));delete state.elementAttempt;store.save();
    } else {
      const handles=transport.handles?(await transport.handles()).handles:elements.map(element=>element.handle);
      if(!Array.isArray(handles))throw Error('Unexpected BFL Element handles');
      let handle=concept.handle;
      if(!HANDLE.test(handle)||handles.includes(handle))handle=handle.slice(0,23)+'-'+providerId.slice(0,8);
      if(handles.includes(handle))throw Error('The BFL Element handle is already reserved. Choose another concept handle.');
      const request={id:randomUUID(),clientSaveId:randomUUID(),kind:concept.kind,handle,...body};
      await assertIdentity();state.elementId=request.id;state.elementHandle=handle;state.elementAttempt={kind:'create',id:request.id,body:request};store.save();
      try {await transport.createElement(request);}catch(error){return elementFailure(error,'Element creation is unconfirmed. Recovery checks its exact saved UUID without another POST.');}
      const readback=await transport.elements();element=readback.elements?.find(e=>e.id===request.id);
      if(!element||!samePayload(element,body))return pending('The saved Element is not visible in library readback. No POST was repeated.');
      state.elementNumber=element.currentRevision.number;state.elementFingerprint=hash(JSON.stringify(revisionPayload(element)));delete state.elementAttempt;store.save();
    }
    const publication={element_id:element.id,revision:element.currentRevision.number,handle:element.handle,name:element.currentRevision.name};
    variant.publications??=[];
    if(!variant.publications.some(previous=>previous.element_id===publication.element_id&&previous.revision===publication.revision))variant.publications.push(publication);
    store.save();return {...result,...publication};
  } finally {store.close();}
}

export async function syncFrozenInputs({root,inputs},transport,limits={}) {
  if((inputs.references??[]).length>10)throw Error('At most ten reference images can be synchronized for one generation');
  if(new Set((inputs.references??[]).filter(reference=>reference.concept_id).map(reference=>reference.concept_id)).size>8)throw Error('At most eight concepts can condition one generation');
  const timed=validateTimedKeyframes(inputs.timed_keyframes,{firstFrame:inputs.first_frame,references:inputs.references,limit:limits.keyframes});
  if(timed.some(frame=>!frame.image||typeof frame.image!=='object'))throw Error('Every timed keyframe requires a reviewed image');
  const selected=[...(inputs.references??[]).map(reference=>({reference,first:false})),...(inputs.first_frame?[{reference:inputs.first_frame,first:true}]:[]),...timed.map(frame=>({reference:frame.image,first:true}))];
  for(const {reference}of selected)if(!/^[a-f0-9]{64}$/.test(reference.sha256??''))throw Error('Freeze every selected image before BFL library sync');
  materializeMedia({root,media_refs:inputs.references??[],first_frame:inputs.first_frame,timed_keyframes:timed},limits);
  const bindings=[],remoteByImage=new Map(),seen=new Set();
  for(const {reference,first}of selected) {
    const concept=!first&&reference.concept_id?(inputs.concepts??[]).find(concept=>concept.id===reference.concept_id):null;
    if(!first&&reference.concept_id&&!concept)throw Error('The frozen concept description is missing');
    if(concept&&!concept.references?.includes(reference.asset_id))throw Error('The frozen concept variant does not match its selected image');
    const conceptId=concept?.id??reference.asset_id,key=conceptId+':'+reference.asset_id+':'+reference.sha256;
    if(seen.has(key))continue;seen.add(key);
    const imageKey=reference.asset_id+':'+reference.sha256;
    const kind=concept?.category==='Character'?'character':['Style','Moodboard','Mood'].includes(concept?.category)?'style':'product';
    try {
      const binding=await syncConcept({root,reference:{...reference,concept_id:conceptId},concept:{id:conceptId,handle:concept?.handle??reference.name??'reference-image',name:(concept?.title??reference.name??'Reference image').slice(0,80),description:(concept?.description??'').slice(0,400),kind,consent:concept?.reference_consent===true||reference.ai_generated===true},knownAssetId:reference.remote_asset_id??remoteByImage.get(imageKey),allowWrites:true,publishElement:!!concept,nameAsset:true,limits},transport);
      bindings.push({...binding,concept_id:conceptId,variant_asset_id:reference.asset_id,sha256:reference.sha256});
      if(binding.status!=='synced')break;
      remoteByImage.set(imageKey,binding.asset_id);
    }catch(error){bindings.push({status:'conflict',concept_id:conceptId,variant_asset_id:reference.asset_id,sha256:reference.sha256,message:error.message});break;}
  }
  return bindings;
}

export async function prepareCloudMedia(request,limits={},transport) {
  if(request.character_sheet_source!=null||request.character_sheet_identity!=null)throw Error('Character Sheet verification context must come from reviewed library validation');
  if(request.character_sheet!=null) {
    normalizeCharacterSheetOptions(request.character_sheet);
    if(request.kind!=='Image'||request.model!=='character-sheet-v1'||request.media_refs?.length!==1||request.first_frame||request.timed_keyframes?.length||request.reference||request.anchor_asset_id)throw Error('Character Sheet requires exactly one reviewed source image and no video inputs');
  }
  const media=materializeMedia(request,limits);
  const selected=[...(request.media_refs??[]).map((reference,index)=>({reference,index,first:false})),...(request.first_frame?[{reference:request.first_frame,index:0,first:true}]:[]),...(request.timed_keyframes??[]).map((frame,index)=>({reference:frame.image,index,first:true,timed:true,seconds:frame.seconds}))];
  if(!selected.length)return media;
  const identity=await transport.identity();
  if(!identity?.userId||!identity.workspaceId||identity.mode!=='on'||!['owner','admin','editor'].includes(identity.role))throw Error('The current BFL account does not permit this generation');
  const bindings=request.library_bindings??[],verified=[];
  for(const item of selected) {
    const {reference,first}=item,conceptId=!first&&reference.concept_id?reference.concept_id:reference.asset_id;
    if(!/^[a-f0-9]{64}$/.test(reference.sha256??''))throw Error('A reviewed SHA-256 is required for every BFL image');
    const matches=bindings.filter(binding=>binding.concept_id===conceptId&&binding.variant_asset_id===reference.asset_id&&binding.sha256===reference.sha256);
    if(matches.length!==1||matches[0].status!=='synced'||!UUID.test(matches[0].asset_id??''))throw Error('A selected image has no unambiguous confirmed library binding. Sync it before review.');
    const binding=matches[0];
    if(binding.identity?.userId!==identity.userId||binding.identity?.workspaceId!==identity.workspaceId)throw Error('A selected library binding belongs to another BFL account or workspace. Sync it again.');
    verified.push({...item,binding});
  }
  const ids=[...new Set(verified.map(item=>item.binding.asset_id))],page=await transport.assets({ids});
  if(!Array.isArray(page?.items))throw Error('Invalid remote image metadata');
  for(const id of ids) {
    if(!page.items.some(asset=>asset.id===id&&asset.kind==='image'))throw Error('A synced image was removed from the BFL library. Sync before reviewing again.');
    const digest=await transport.hashAsset(id);
    if(verified.some(item=>item.binding.asset_id===id&&item.reference.sha256!==digest))throw Error('The remote image content does not match the reviewed image');
  }
  const conceptInputs=verified.filter(item=>!item.first&&item.reference.concept_id);
  let elements=[];
  if(conceptInputs.length) {
    const result=await transport.elements();if(!Array.isArray(result?.elements))throw Error('Invalid Element library readback');elements=result.elements;
  }
  const uses=[];
  // CloudUploads converts composer media to asset IDs before the generation POST.
  for(const {reference,index,first,timed,seconds,binding}of verified) {
    if(timed)media.request.timed_keyframe_inputs[index]={seconds,source:'asset:'+binding.asset_id};
    else if(first)media.request.first_frame_data='asset:'+binding.asset_id;
    else media.request.reference_inputs[index]={type:'image',source:'asset:'+binding.asset_id,name:reference.name};
    if(first||!reference.concept_id)continue;
    if(!UUID.test(binding.element_id??'')||!Number.isSafeInteger(binding.revision)||binding.revision<1||!HANDLE.test(binding.handle??''))throw Error('A concept has no exact confirmed Element revision');
    const element=elements.find(element=>element.id===binding.element_id&&!element.archivedAt);
    if(!element||element.handle!==binding.handle)throw Error('A reviewed Element was removed or its handle changed. Sync it again.');
    const saved=await transport.revision(binding.element_id,binding.revision);
    if(saved?.incomplete||saved?.revision?.number!==binding.revision||saved.revision.images?.length!==1||saved.revision.images[0].assetId!==binding.asset_id)throw Error('The reviewed Element revision no longer contains its selected image');
    if(request.kind==='Image'&&request.character_sheet==null)uses.push({bindingId:reference.concept_id,elementId:binding.element_id,revisionNumber:binding.revision,handle:binding.handle,inputs:[{imageOrdinal:0,role:'images.'+index,ordinal:index}]});
  }
  if(uses.length)media.request.element_uses=uses;
  media.manifest.library_bindings=verified.map(item=>item.binding);
  const finalIdentity=await transport.identity();
  if(finalIdentity.userId!==identity.userId||finalIdentity.workspaceId!==identity.workspaceId||finalIdentity.mode!=='on'||!['owner','admin','editor'].includes(finalIdentity.role))throw Error('The BFL account changed while validating image references');
  if(request.character_sheet!=null) {
    media.request.character_sheet_source=request.media_refs[0];
    media.request.character_sheet_identity=finalIdentity;
  }
  return media;
}
