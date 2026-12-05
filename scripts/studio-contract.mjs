import { existsSync, mkdirSync, writeFileSync, readFileSync } from 'node:fs';
import path from 'node:path';
import { isDeepStrictEqual } from 'node:util';
import {createHash} from 'node:crypto';
import {validateTimedKeyframes} from './media-inputs.mjs';
import {buildCharacterSheetEnvelope,normalizeCharacterSheetOptions} from './character-sheet-contract.mjs';

export const SITE='bfl-studio.preview.bfl.ai';
export const UUID=/^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
const IMAGE_DATA=/^data:image\/(?:png|jpeg|webp);base64,[A-Za-z0-9+/]+={0,2}$/;
function imageSource(value,limit=32*1024*1024) {
  if(typeof value==='string'&&value.startsWith('asset:')&&UUID.test(value.slice(6)))return value;
  if(typeof value!=='string'||!IMAGE_DATA.test(value)||Buffer.byteLength(value)>Math.ceil(limit*4/3)+100)throw Error('Reference must be a verified asset UUID or inline PNG, JPEG or WebP within the image limit');
  return value;
}

export function imagePrompt(prompt,references,offset=0) {
  const names=new Map(references.map((reference,index)=>[reference.name.toLowerCase(),{name:reference.name,number:offset+index+1}]));
  return prompt.replace(/(^|[^a-z0-9_-])@([a-z0-9][a-z0-9_-]*)/gi,(whole,prefix,name,at,text)=>{
    const selected=names.get(name.toLowerCase());if(!selected)return whole;
    const article=/\b(?:the|a|an|this|that|these|those|my|your|its|their)\s+$/i.test(text.slice(0,at)+prefix)?'':'the ';
    return prefix+article+selected.name.replace(/[-_]+/g,' ').trim()+' from image '+selected.number;
  });
}

export function augmentLearnedEnvelope(task,args,learned) {
  // Preserve every learned core field; only the source-qualified lineage extends the envelope.
  const core=task==='character-sheet'?{task,input:args.input,tool:args.tool,pricingRevision:args.pricingRevision,submissionId:args.submissionId}:{task,model:task==='image'?'flux-3-1-image':args.model,input:args.input,pricingRevision:args.pricingRevision,submissionId:args.submissionId};
  const expected={...core,...(args.elementUses?.length?{elementUses:args.elementUses}:{})};
  if(!isDeepStrictEqual(learned,core)&&!isDeepStrictEqual(learned,expected))throw Error('Installed Studio envelope differs from the reviewed source-qualified request');
  return expected;
}

function generationHeaders(headers) {
  try{return new Headers(headers);}catch{throw Error('BFL generation authentication headers are invalid. Review the session again.');}
}

export function generationCookieFingerprint(headers) {
  const cookie=generationHeaders(headers).get('cookie');
  if(!cookie)throw Error('BFL generation authentication is missing. Review the authenticated session again.');
  return createHash('sha256').update(cookie).digest('hex');
}

export function guardedGenerationFetch(task,args,fetchImpl=fetch,expectedAuthentication) {
  let posts=0;
  return async(url,init)=>{
    if((init?.method??'GET').toUpperCase()!=='POST')return fetchImpl(url,init);
    const target=new URL(url);
    if(target.origin!=='https://'+SITE||target.pathname!=='/api/cloud/requests'||target.search||target.hash)throw Error('Unexpected generation POST refused');
    if(posts)throw Error('Second generation POST refused');
    const headers=generationHeaders(init.headers);
    if(!/^[a-f0-9]{64}$/.test(expectedAuthentication??'')||generationCookieFingerprint(headers)!==expectedAuthentication)throw Error('BFL generation authentication changed after reference validation. Review the session again.');
    const envelope=augmentLearnedEnvelope(task,args,JSON.parse(init.body));posts++;
    return fetchImpl(url,{...init,headers,body:JSON.stringify(envelope)});
  };
}

export function makeArguments(request,config) {
  if (!UUID.test(request.submission_id??'')) throw Error('A saved submission UUID is required');
  if (!config.configured || !config.pricingRevision) throw Error('BFL Studio is not configured');
  if(request.character_sheet!=null) {
    if(request.kind!=='Image'||request.model!=='character-sheet-v1'||request.element_uses?.length||request.first_frame_data||request.timed_keyframe_inputs?.length||request.reference_inputs?.length!==1)throw Error('Character Sheet requires one verified image source without video inputs or Element mappings');
    const reference=request.character_sheet_source,identity=request.character_sheet_identity;
    const matches=(request.library_bindings??[]).filter(binding=>binding.variant_asset_id===reference?.asset_id&&binding.concept_id===(reference?.concept_id??reference?.asset_id)&&binding.sha256===reference?.sha256);
    if(matches.length!==1||request.reference_inputs[0].source!=='asset:'+matches[0].asset_id)throw Error('Character Sheet source has no exact verified library binding');
    if(request.studio_identity&&(request.studio_identity.userId!==identity?.userId||request.studio_identity.workspaceId!==identity?.workspaceId))throw Error('The Character Sheet account or workspace changed after review');
    const {task,...args}=buildCharacterSheetEnvelope({reference,binding:matches[0],identity,options:request.character_sheet,submissionId:request.submission_id,pricingRevision:request.pricing_revision??config.pricingRevision},config);
    return args;
  }
  if (!request.prompt?.trim()) throw Error('Prompt is required');
  if(request.anchor_asset_id)throw Error('Legacy remote-only anchors must be selected, reviewed and synced as image references');
  if (request.reference || request.references?.length || request.images?.length) throw Error('Use reviewed local media_refs or first_frame instead of raw image fields');
  const task={Image:'image',Video:'video'}[request.kind];
  const first=request.first_frame_data;
  if(request.timed_keyframes!=null)throw Error('Timed keyframes must use reviewed local image preparation before submission');
  const timed=validateTimedKeyframes(request.timed_keyframe_inputs,{firstFrame:first,kind:request.kind,model:request.model,seconds:request.seconds,references:request.reference_inputs,limit:config.limits?.keyframes}).map(frame=>({seconds:frame.seconds,source:imageSource(frame.source,config.limits?.imageBytes)}));
  if(first!=null) {
    if(task!=='video'||!['flux-3-video','flux-3-max'].includes(request.model))throw Error('An explicit first frame requires FLUX 3 keyframe video');
    imageSource(first,config.limits?.imageBytes);
  }
  if(request.reference_inputs!=null&&!Array.isArray(request.reference_inputs))throw Error('Invalid reference inputs');
  const names=new Set();
  const refs=(request.reference_inputs??[]).map((ref,index)=>{
    const name=ref.name??'reference-'+(index+1);
    if(ref.type!=='image'||!/^[a-z0-9][a-z0-9_-]{0,31}$/.test(name)||names.has(name))throw Error('Reference names must be unique image handles');
    names.add(name);return {type:'image',source:imageSource(ref.source,config.limits?.imageBytes),name};
  });
  if(refs.length>(task==='image'?10:8))throw Error('Too many image references for this model');
  if(task==='video'&&request.model==='flux-3-omni') {
    if(refs.some(ref=>ref.name.length<2))throw Error('Video reference aliases require 2-32 lowercase letters, digits, underscores or hyphens');
    for(const match of request.prompt.matchAll(/(^|[^a-z0-9_-])@([a-z0-9][a-z0-9_-]*)/gi)) {
      if(!names.has(match[2].toLowerCase()))throw Error('Video reference @'+match[2]+' has no attached image. Bind the required image before generation.');
    }
  }
  if(task==='video'&&request.model!=='flux-3-omni'&&refs.length)throw Error('This video mode uses pinned keyframes, not named references; apply concepts to its anchor image');
  if(request.anchor_asset_id && (!UUID.test(request.anchor_asset_id)||task!=='video'||request.model!=='flux-3-omni')) throw Error('Anchor conditioning requires a Studio image asset and FLUX 3.1 Video');
  const allowed={image:['flux-3-1-image'],video:['flux-3-omni','flux-3-max','flux-3-video']}[task]??[];
  if (!allowed.includes(request.model) || !config.capabilities?.some(c=>c.task===task&&c.model===request.model&&c.available)) throw Error('Selected BFL model is unavailable or unverified');
  if (!['16:9','9:16','1:1','4:3','3:4','3:2','2:3'].includes(request.aspect_ratio)) throw Error('Select a supported aspect ratio');
  let input;
  if (task==='image') {
    if (!['auto','1MP','2MP','4MP','8MP','12MP','16MP','1k','2k','4k'].includes(request.resolution)) throw Error('Select an image resolution');
    input={prompt:imagePrompt(request.prompt,refs),aspect_ratio:request.aspect_ratio,resolution:request.resolution,quality:'fast'};
    if(refs.length)input.images=refs.map(ref=>ref.source);
  } else {
    if (!Number.isInteger(request.seconds)||request.seconds<5||request.seconds>20) throw Error('BFL video duration must be 5 to 20 whole seconds');
    input={prompt:request.prompt,duration:request.seconds,aspect_ratio:request.aspect_ratio};
    if (request.model==='flux-3-omni') {
      if(!['hd','fhd','qhd','uhd'].includes(request.resolution))throw Error('Select a supported video resolution');
      const currentEndpoint=config.capabilities.some(c=>c.task==='video'&&c.model===request.model&&c.available&&c.flux31VideoOptions===true);
      if(request.resolution!=='hd') {
        if(!currentEndpoint)throw Error('Higher resolution requires the current FLUX 3.1 Video endpoint capability');
        input.resolution=request.resolution;
      }
      if(currentEndpoint&&config.experience?.generationDefaults?.[request.model]?.['video-text']?.quality!=='quality')input.generation_mode='fast';
      if(request.anchor_asset_id&&names.has('anchor-frame'))throw Error('The anchor reference name is already in use');
      const references=[...(request.anchor_asset_id?[{type:'image',source:'asset:'+request.anchor_asset_id,name:'anchor-frame'}]:[]),...refs];
      if(references.length>8)throw Error('FLUX 3.1 accepts at most eight references');
      Object.assign(input,{references,prompt_upsampling:'argon'});
    }
    else {
      if (!['hd','fhd','qhd','uhd'].includes(request.resolution)) throw Error('Select a video resolution');
      if(request.model==='flux-3-max'&&!['hd','fhd'].includes(request.resolution))throw Error('FLUX 3 Max text/first-frame video supports HD or Full HD');
      if(request.prompt.length>4096)throw Error('FLUX 3 keyframe/text video prompts must fit4096 characters');
      Object.assign(input,{mode:first!=null?'i2v':'t2v',resolution:request.resolution,generate_audio:true});
      if(first!=null)input.keyframes=timed.length?[[0,first],...timed.map(frame=>[frame.seconds,frame.source])]:[first];
    }
  }
  const elementUses=request.element_uses??[];
  if(!Array.isArray(elementUses)||elementUses.length>8||task!=='image'&&elementUses.length)throw Error('Element lineage is supported only for image generation');
  const bindingIds=new Set();
  for(const use of elementUses) {
    if(typeof use.bindingId!=='string'||!use.bindingId.trim()||use.bindingId.length>64||bindingIds.has(use.bindingId)||!UUID.test(use.elementId??'')||!Number.isSafeInteger(use.revisionNumber)||use.revisionNumber<1||use.revisionNumber>1e6||!/^[a-z0-9][a-z0-9_-]{1,31}$/.test(use.handle??'')||use.inputs?.length!==1)throw Error('Invalid exact Element lineage');
    bindingIds.add(use.bindingId);const item=use.inputs[0];
    if(item.imageOrdinal!==0||!Number.isSafeInteger(item.ordinal)||item.ordinal<0||item.ordinal>=refs.length||item.role!=='images.'+item.ordinal||!refs[item.ordinal].source.startsWith('asset:'))throw Error('Element lineage must refer to its verified image position');
  }
  return {...(task==='video'?{model:request.model}:{}),input,pricingRevision:config.pricingRevision,submissionId:request.submission_id,...(elementUses.length?{elementUses}:{})};
}

export function normalizeJob(result,submission) {
  if (!result) return {id:submission,submission_id:submission,status:'submission_unknown',message:'No request found yet. Use Recover submission; no POST is repeated.'};
  const status={ready:'completed',error:'failed',cancelled:'cancelled',canceled:'cancelled',failed:'failed',rejected:'failed',moderated:'failed',unknown:'submission_unknown',pending:'queued',queued:'queued',processing:'running',running:'running'}[result.state]??'queued';
  const errorMessage=result.error?(typeof result.error==='string'?result.error:'Provider reported a generation error'):null;
  const moderated=result.state==='moderated';
  const providerStatus=typeof result.providerStatus==='string'&&result.providerStatus.trim()?result.providerStatus:null;
  return {id:result.id,submission_id:submission,status,model:result.model,
    outputs:(result.outputs??[]).filter(o=>UUID.test(o.id)).map(o=>({id:o.id,kind:o.kind})),
    ...(moderated?{provider_state:result.state,...(providerStatus?{provider_status:providerStatus}:{}),message:'Provider marked this request as moderated'+(providerStatus?' ('+providerStatus+')':'')+'.'+(errorMessage?' '+errorMessage:'')}:errorMessage?{message:errorMessage}:{})};
}

export async function recoverSavedOnce(folder,submission,lookup) {
  const read=name=>{try{return JSON.parse(readFileSync(path.join(folder,name),'utf8'));}catch{throw Error('Saved Studio '+name+' is unavailable or invalid; inspect this submission before continuing');}};
  const saved=read('request.json'),attempt=read('attempt.json');
  const sheet=saved.task==='character-sheet';
  if(!UUID.test(submission??'')||saved.submissionId!==submission||attempt.submission_id!==submission||!['image','video','character-sheet'].includes(saved.task)||!saved.input||(sheet?saved.model!==undefined||saved.tool!=='character-sheet'||!UUID.test(saved.input.source?.slice(6)??'')||!saved.input.source.startsWith('asset:'):typeof saved.model!=='string'||!saved.model||typeof saved.input.prompt!=='string'))throw Error('Saved Studio request identity is invalid; no submission was repeated');
  if(sheet) {const {source,...options}=saved.input;normalizeCharacterSheetOptions({...options,mode:options.mode??'quality'});}
  const receipt=existsSync(path.join(folder,'receipt.json'))?read('receipt.json'):{};
  const result=await lookup(submission);
  if(!result) {
    const started=Date.parse(attempt.started_at),age=Date.now()-started;
    if(receipt.ok===true&&receipt.write==='applied'&&Number.isFinite(started)&&age>=0&&age<15*60*1000)return {id:submission,submission_id:submission,status:'queued',readback_pending:true,message:'Provider accepted the request; waiting for indexed readback. No POST is repeated.'};
    return normalizeJob(null,submission);
  }
  const expectedModel=sheet?'character-sheet-v1':saved.model;
  if(!UUID.test(result.id??'')||result.task!==saved.task||result.model!==expectedModel||result.request?.submissionId!==submission||(result.request.task!==undefined&&result.request.task!==saved.task)||(result.request.model!==undefined&&result.request.model!==expectedModel)||(sheet&&result.request.tool!==saved.tool))throw Error('Provider request identity or model differs from the saved request; inspect this submission before continuing');
  const input=result.request.input;
  if(!input||(sheet?!isDeepStrictEqual(input,saved.input):typeof input.prompt!=='string'||!isDeepStrictEqual({...input,prompt:input.prompt.trim()},{...saved.input,prompt:saved.input.prompt.trim()})))throw Error('Provider input differs from the saved request; inspect this submission before continuing');
  const canonical=uses=>{
    if(!Array.isArray(uses)||uses.length>8||uses.some(use=>typeof use?.bindingId!=='string')||new Set(uses.map(use=>use.bindingId)).size!==uses.length)throw Error('Provider or saved Element lineage is invalid; inspect this submission before continuing');
    // Readback reorders bindings; positional image mappings within each binding stay exact.
    return [...uses].sort((a,b)=>a.bindingId<b.bindingId?-1:a.bindingId>b.bindingId?1:0);
  };
  if(!isDeepStrictEqual(canonical(result.elementUses??result.request.elementUses??[]),canonical(saved.elementUses??[])))throw Error('Provider Element lineage differs from the saved request; inspect this submission before continuing');
  if(result.state==='unknown'&&result.error&&!(result.outputs??[]).length&&receipt.ok===false&&receipt.write==='not_applied')return {...normalizeJob({...result,state:'failed'},submission),provider_state:'unknown',write:'not_applied'};
  return normalizeJob(result,submission);
}

export async function submitOnce(folder,request,config,{dry,send,lookup}) {
  mkdirSync(folder,{recursive:true,mode:0o700});
  const attempt=path.join(folder,'attempt.json');
  const submission=request.submission_id;
  if (existsSync(attempt)) return recoverSavedOnce(folder,submission,lookup);
  const args=makeArguments(request,config);
  const task=request.character_sheet!=null?'character-sheet':request.kind==='Image'?'image':'video';
  const envelope=dry(task,args);
  const expected=task==='character-sheet'?{task,input:args.input,tool:args.tool,pricingRevision:args.pricingRevision,submissionId:submission}:{task,model:request.model,input:args.input,pricingRevision:args.pricingRevision,submissionId:submission,...(args.elementUses?.length?{elementUses:args.elementUses}:{})};
  if(task==='character-sheet'&&(!request.pricing_revision||!request.studio_identity||!isDeepStrictEqual(request.studio_envelope,expected)))throw Error('Character Sheet frozen request changed or is missing; prepare and review it again');
  if (Buffer.byteLength(JSON.stringify(expected),'utf8')>(config.limits?.requestBytes??75497472)) throw Error('Generation exceeds the provider request byte limit. Nothing submitted.');
  if (!isDeepStrictEqual(envelope,expected)) throw Error('Installed Studio operation differs from the reviewed request. Nothing submitted.');
  writeFileSync(path.join(folder,'request.json'),JSON.stringify(expected,null,2)+'\n',{mode:0o600});
  try {
    writeFileSync(attempt,JSON.stringify({submission_id:submission,started_at:new Date().toISOString(),policy:'one POST; recover by submission ID'}),{flag:'wx',mode:0o600});
  } catch(error) {
    if (error.code==='EEXIST') return recoverSavedOnce(folder,submission,lookup);
    throw error;
  }
  let receipt;
  try { receipt=await send(task,args); }
  catch { receipt={ok:false,class:'transport',write:'may_have_applied'}; }
  // Store only the receipt classification; sessions and signed output URLs stay private.
  writeFileSync(path.join(folder,'receipt.json'),JSON.stringify({ok:receipt.ok,class:receipt.class,write:receipt.write},null,2)+'\n',{mode:0o600});
  return recoverSavedOnce(folder,submission,lookup);
}
