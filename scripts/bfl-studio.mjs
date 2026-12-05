import {apiAnythingDirectory} from './runtime-paths.mjs';
// Adapted from Klaus enqueue.mjs/render.mjs; uses the existing sealed API Anything session.
import { readFileSync, readdirSync, existsSync, mkdirSync } from 'node:fs';
import { open, rename, rm } from 'node:fs/promises';
import { homedir } from 'node:os';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import { SITE, UUID, makeArguments, recoverSavedOnce, submitOnce, augmentLearnedEnvelope, guardedGenerationFetch, generationCookieFingerprint } from './studio-contract.mjs';
import {syncFrozenInputs,prepareCloudMedia,createStudioLibraryTransport} from './bfl-library.mjs';
import {ensureFreshStudioSession,createApprovedChromeCookieReader} from './bfl-auth.mjs';

const installedPackage=apiAnythingDirectory;

let activeRequest;
async function main() {
  let raw=''; for await (const chunk of process.stdin) raw+=chunk;
  let request=JSON.parse(raw);
  activeRequest=request;
  const pkg=installedPackage();
  const {call}=await import(pathToFileURL(path.join(pkg,'dist/execute.js')));
  const {buildRequest}=await import(pathToFileURL(path.join(pkg,'dist/http.js')));
  const sessionApi=await import(pathToFileURL(path.join(pkg,'dist/session.js')));
  const {placeholders,cookieHeaderFor}=sessionApi;
  const {claim}=await import(pathToFileURL(path.join(pkg,'dist/lock.js')));
  const {chooseProfile}=await import(pathToFileURL(path.join(pkg,'dist/import.js')));
  const authOptions={sessionApi,claim,importCookies:createApprovedChromeCookieReader({chooseProfile})};
  const {session:validatedSession}=await ensureFreshStudioSession(authOptions);
  const libraryTransport=()=>createStudioLibraryTransport({session:validatedSession,cookieHeaderFor,fetchImpl:async(url,init)=>{
    const response=await fetch(url,init);
    if(response.status===401&&new URL(url).pathname==='/api/cloud/session'&&(init?.method??'GET')==='GET') {
      await response.body?.cancel();
      const fresh=await ensureFreshStudioSession(authOptions);Object.assign(validatedSession,fresh.session);
      return fetch(url,{...init,headers:{...init.headers,cookie:cookieHeaderFor(validatedSession.cookies,url)}});
    }
    return response;
  }});
  const options={maxTier:1,callOnly:true,timeoutMs:90000};
  const operations=JSON.parse(readFileSync(path.join(homedir(),'.api-anything/sites',SITE+'.json'))).operations;
  const operation=name=>{const op=operations.find(o=>o.name===name);if(!op)throw Error('Missing installed Studio operation '+name);return op;};
  const check=result=>{if(!result.ok)throw Error(`Studio ${result.class??'read'} failed. Check the authenticated BFL session in API Anything.`);return result.data;};
  const learnedArguments=args=>{const learned={...args};delete learned.elementUses;return learned;};
  async function lookup(submission) {
    // The SDK picker omits top-level Element lineage. Reuse its GET without picking.
    const get=buildRequest(operation('getRequestsBySubmissionIds'),{submissionIds:submission},validatedSession);
    const url=new URL(get.url);
    if((get.method??'GET')!=='GET'||url.origin!=='https://'+SITE||url.pathname!=='/api/cloud/requests'||url.hash||url.searchParams.get('submissionIds')!==submission||[...url.searchParams.keys()].length!==1)throw Error('Installed Studio readback GET differs from the qualified request');
    const response=await fetch(get.url,{method:'GET',headers:get.headers,redirect:'error',signal:AbortSignal.timeout(45000)});
    if(!response.ok)throw Error('Studio lookup HTTP '+response.status);
    const data=(await response.json()).requests;
    if(!Array.isArray(data))throw Error('Unexpected Studio lookup response');
    if(data.length>1||data.some(r=>r.request?.submissionId!==submission))throw Error('Studio returned an unexpected submission identity');
    return data[0]??null;
  }
  if(request.action==='models') {
    const config=check(await call(SITE,'getStudioConfig',{},options));
    return {data:config.capabilities.filter(c=>c.available&&['flux-3-1-image','flux-3-omni','flux-3-max','flux-3-video'].includes(c.model)).map(c=>({id:c.model,kind:c.task})),configured:config.configured};
  }
  if(request.action==='sync') {
    const config=check(await call(SITE,'getStudioConfig',{},options));
    const transport=libraryTransport();
    return {bindings:await syncFrozenInputs(request,transport,config.limits)};
  }
  if(!UUID.test(request.submission_id??''))throw Error('Invalid submission UUID');
  const folder=path.join(request.root,'bfl-jobs',request.submission_id);
  if(request.action==='poll')return recoverSavedOnce(folder,request.submission_id,lookup);
  if(request.action==='prepare') {
    if(request.character_sheet==null)throw Error('Only Character Sheet has a source-qualified frozen tool envelope');
    const config=check(await call(SITE,'getStudioConfig',{},options));
    const media=await prepareCloudMedia(request,config.limits,libraryTransport());
    const args=makeArguments(media.request,config),envelope=augmentLearnedEnvelope('character-sheet',args,{task:'character-sheet',...args});
    const {userId,workspaceId}=media.request.character_sheet_identity;
    return {envelope,pricing_revision:config.pricingRevision,identity:{userId,workspaceId}};
  }
  if(request.action==='submit') {
    if(existsSync(path.join(folder,'attempt.json')))return recoverSavedOnce(folder,request.submission_id,lookup);
    const config=check(await call(SITE,'getStudioConfig',{},options));
    const transport=libraryTransport();
    const media=await prepareCloudMedia(request,config.limits,transport);
    const expectedAuthentication=generationCookieFingerprint({cookie:cookieHeaderFor(validatedSession.cookies,'https://'+SITE+'/api/cloud/requests')});
    request=media.request;
    mkdirSync(folder,{recursive:true,mode:0o700});
    const {writeFileSync}=await import('node:fs');
    writeFileSync(path.join(folder,'media.json'),JSON.stringify(media.manifest,null,2)+'\n',{mode:0o600});
    return submitOnce(folder,request,config,{
      dry:(task,args)=>task==='character-sheet'?augmentLearnedEnvelope(task,args,{task,...args}):augmentLearnedEnvelope(task,args,JSON.parse(buildRequest(operation(task==='image'?'generateImage':'generateVideo'),learnedArguments(args),placeholders(validatedSession)).body)),
      send:async(task,args)=>{
        if(task!=='character-sheet')return call(SITE,task==='image'?'generateImage':'generateVideo',learnedArguments(args),{...options,allowWrites:true,idempotencyKey:'storycraft-'+request.submission_id,fetchImpl:guardedGenerationFetch(task,args,fetch,expectedAuthentication)});
        // Reuse the qualified generation route/headers and the same one-POST guard.
        const template=buildRequest(operation('generateImage'),{input:args.input,pricingRevision:args.pricingRevision,submissionId:args.submissionId},validatedSession);
        if(template.method!=='POST')throw Error('Installed generation route is not POST');
        const send=guardedGenerationFetch(task,args,fetch,expectedAuthentication);
        const response=await send(template.url,{method:'POST',headers:{...template.headers,'content-type':'application/json'},body:JSON.stringify({task,...args}),redirect:'error',signal:AbortSignal.timeout(90000)});
        await response.body?.cancel();
        return {ok:response.ok,class:response.ok?'ok':'provider',write:response.ok?'applied':response.status>=400&&response.status<500?'not_applied':'may_have_applied'};
      },
      lookup,
    });
  }
  if(request.action==='download') {
    const result=await recoverSavedOnce(folder,request.submission_id,lookup);
    if(result.status!=='completed')throw Error('Generation is not ready');
    const kind=request.kind==='Image'?'image':'video';
    const asset=result.outputs?.find(a=>a.kind===kind&&UUID.test(a.id));
    if(!asset)throw Error('Ready request has no matching output');
    let url=`https://${SITE}/api/cloud/assets/${asset.id}/media?r=original`;
    let response;
    for(let redirects=0;redirects<6;redirects++) {
      const parsed=new URL(url);if(parsed.protocol!=='https:')throw Error('Unexpected media redirect protocol');
      const headers=parsed.origin===`https://${SITE}`?{cookie:cookieHeaderFor(validatedSession.cookies,url)}:{};
      response=await fetch(url,{headers,redirect:'manual',signal:AbortSignal.timeout(120000)});
      if(response.status<300||response.status>=400)break;
      url=new URL(response.headers.get('location'),url).href;
    }
    if(!response.ok)throw Error('Media download HTTP '+response.status);
    const mime=response.headers.get('content-type')?.split(';')[0];
    const ext={'image/png':'png','image/jpeg':'jpg','image/webp':'webp','video/mp4':'mp4'}[mime];
    if(!ext||!mime.startsWith(kind+'/'))throw Error('Unexpected output content type');
    const dir=path.join(request.root,'assets');mkdirSync(dir,{recursive:true,mode:0o700});
    const destination=path.join(dir,request.submission_id+'.'+ext),temporary=destination+'.part';
    const file=await open(temporary,'w',0o600);
    try {
      let total=0;
      for await(const chunk of response.body) {
        total+=chunk.length;if(total>512*1024*1024)throw Error('Output exceeds 512 MiB');
        await file.writeFile(chunk);
      }
      await file.sync();await file.close();await rename(temporary,destination);
    } catch(error) {await file.close().catch(()=>{});await rm(temporary,{force:true});throw error;}
    return {path:destination};
  }
  throw Error('Unknown Studio bridge action');
}
try { console.log(JSON.stringify({ok:true,...await main()})); }
catch(error) {
  const r=activeRequest;
  if(r?.action==='submit'&&UUID.test(r.submission_id??'')&&!existsSync(path.join(r.root,'bfl-jobs',r.submission_id,'attempt.json'))) {
    console.log(JSON.stringify({ok:true,id:r.submission_id,submission_id:r.submission_id,status:'failed',write:'not_sent',message:'Nothing submitted: '+error.message}));
  } else {console.log(JSON.stringify({ok:false,error:error.message}));process.exitCode=1;}
}
