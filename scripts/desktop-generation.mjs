import {createHash,randomUUID} from 'node:crypto';
import {createReadStream} from 'node:fs';
import {copyFile,mkdir,stat,writeFile} from 'node:fs/promises';
import {join,resolve} from 'node:path';
import {pathToFileURL} from 'node:url';
import {command} from './storycraft-mcp.mjs';
import {withStudioCanvas} from './studio-canvas-client.mjs';
import {saveOriginal,savedOriginal} from './canvas-output-media.mjs';

const uuid=/^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
const sleep=ms=>new Promise(done=>setTimeout(done,ms));
async function liveStudio(tools,work,authorize,connect) {
  const server=process.env.STORYCRAFT_CANVAS_SERVER || 'bfl-studio';
  let entered=false;
  try {
    return await connect(server,call=>{
      entered=true;
      return work(call);
    },{tools});
  } catch(error) {
    // Only retry a failed connection before any generation work has begun.
    if (!authorize || entered || error.message!=='Studio sign-in required.') throw error;
    return connect(server,work,{tools,authorize});
  }
}
async function hash(path) {
  const digest=createHash('sha256');
  for await(const chunk of createReadStream(path))digest.update(chunk);
  return digest.digest('hex');
}
function jobFrom(project,prep) {
  const job=project.jobs.find(j=>j.submission_id===prep);
  if(!job?.mcp)throw Error('The saved Studio preparation is unavailable.');
  return job;
}
export async function exactBindings(project,request,call) {
  const refs=[...(request.media_refs??[]),request.first_frame,...(request.timed_keyframes??[]).map(f=>f.image)].filter(Boolean);
  const bindings=new Map();
  for(const ref of refs) {
    if(!ref.sha256 || await hash(ref.path)!==ref.sha256)throw Error('A reviewed reference changed. Review the original media again.');
    const asset=project.assets.find(a=>a.id===ref.asset_id);
    if(!asset || (asset.path!==ref.path && await hash(asset.path)!==ref.sha256))throw Error('The original local reference no longer matches its frozen media.');
    const candidates=new Set([ref.remote_asset_id,asset.remote_asset_id]);
    for(const n of project.nodes)for(const b of n.bfl_library??[]){
      if(b.status==='mcp_bound' && b.variant_asset_id===ref.asset_id && b.sha256===ref.sha256)candidates.add(b.asset_id);
    }
    for(const board of project.board_library?.boards??[])for(const card of board.cards){
      if(card.local_asset===ref.asset_id && card.selected_asset)candidates.add(card.selected_asset);
    }
    const ids=[...candidates].filter(Boolean);
    if(ids.length!==1 || !uuid.test(ids[0]))throw Error('A frozen reference needs one exact Studio Library binding. Link its matching Library asset and retry.');
    if(bindings.has(ref.asset_id))continue;
    const remote=await call('get_asset',{assetId:ids[0]});
    if(remote.id!==ids[0] || remote.kind!==(ref.kind??'Image').toLowerCase())throw Error('A Studio reference has a different identity or media type.');
    bindings.set(ref.asset_id,{asset_id:ref.asset_id,sha256:ref.sha256,remote_asset_id:ids[0]});
  }
  return [...bindings.values()];
}
function parseResult(reply,prep,expected) {
  if(reply?.operationId && reply.operationId!==prep)throw Error('Studio returned a different operation. Recover the original request.');
  const rows=reply?.results;
  if(!Array.isArray(rows) || rows.length!==1)throw Error('Studio acceptance is unconfirmed. Recover this operation before starting another take.');
  const r=rows[0];
  if(!uuid.test(r.requestId) || (expected && r.requestId!==expected))throw Error('Studio returned a different request identity. Recover the saved operation.');
  const states={accepted:'queued',queued:'queued',pending:'queued',running:'running',processing:'running',ready:'completed',completed:'completed',error:'failed',failed:'failed',rejected:'failed',moderated:'failed',cancelled:'cancelled',canceled:'cancelled'};
  const state=states[r.state], output_ids=r.outputIds??[];
  if(!state || !Array.isArray(output_ids) || output_ids.some(id=>!uuid.test(id)) || (state==='completed' && !output_ids.length))throw Error('Studio returned an incomplete receipt. Recover the saved operation.');
  return {request_id:r.requestId,state,output_ids};
}
async function claimOnce(dir) {
  await mkdir(dir,{recursive:true,mode:0o700});
  try{await writeFile(join(dir,'submission-attempt'),'attempted\n',{flag:'wx',mode:0o600});return true;}
  catch(e){if(e.code==='EEXIST')return false;throw e;}
}
async function importOutput({native,studio,root,projectId,prep,job,pause}) {
  const remote=job.mcp.receipt.output_ids[0];
  const active=(job.mcp.imports??[]).find(r=>r.status!=='failed');
  let status=active, operation=active?.operation_id;
  if(active?.status==='importing')status=await native('generation.mcp_import',active.params);
  if(!active) {
    const server=process.env.STORYCRAFT_CANVAS_SERVER || 'bfl-studio';
    if(!/^[a-zA-Z0-9_-]+$/.test(server))throw Error('Invalid Studio connection name.');
    const cacheDir=join(root,'canvas-media',server,remote);
    const dir=join(root,'assets','.studio-downloads',prep,remote);
    await mkdir(dir,{recursive:true,mode:0o700});
    const cached=await savedOriginal(cacheDir,remote);
    const saved=cached ?? await studio(['get_asset','confirm_download'],call=>saveOriginal(call,remote,dir));
    if(saved.assetId!==remote || saved.kind!==job.kind.toLowerCase() || !/^output\.(jpg|jpeg|png|webp|mp4|mov)$/.test(saved.file))throw Error('The downloaded output does not match the frozen request.');
    if(cached)await copyFile(join(cacheDir,saved.file),join(dir,saved.file));
    const path=join(dir,saved.file), bytes=(await stat(path)).size;
    if(bytes!==saved.bytes || bytes===0)throw Error('The downloaded output size differs from the Studio record.');
    operation=randomUUID();
    status=await native('generation.mcp_import',{operation_id:operation,project_id:projectId,preparation_id:prep,remote_asset_id:remote,path,bytes,sha256:await hash(path)});
  }
  for(let i=0;status.status==='importing' && i<240;i++){
    await pause(1000);status=await native('generation.mcp_import_status',{operation_id:operation});
  }
  if(status.status!=='completed' && status.status!=='imported')throw Error('The native output import is incomplete. Use Recover / import to check the saved receipt.');
}

export async function execute({root,projectId,prep,mode,native,authorize,connect=withStudioCanvas,
  studio=(tools,work)=>liveStudio(tools,work,authorize,connect),pause=sleep}) {
  if(!uuid.test(prep) || !['confirm','recover'].includes(mode))throw Error('Invalid desktop generation request.');
  const getProject=async()=>(await native('projects.get',{project_id:projectId})).project;
  const project=await getProject();
  if(project.id!==projectId)throw Error('The original project is unavailable.');
  let job=jobFrom(project,prep);
  if(job.downloaded)return;
  const m=job.mcp;
  const fresh=mode==='confirm' && m.desktop===true && !m.receipt && !m.legacy_import_only;
  const mark=async(r)=>native('generation.mcp_receipt',{operation_id:randomUUID(),provider_operation_id:prep,project_id:projectId,preparation_id:prep,...r});
  if(!['completed','failed','cancelled'].includes(m.receipt?.state)){
    const scope=fresh?['get_asset','generate','recover_generation','get_generation']:['recover_generation','get_generation'];
    await studio(scope,async call=>{
      let args=m.call;
      if(!args && fresh){
        const bindings=await exactBindings(project,m.request,call);
        args=(await native('generation.mcp_bind',{operation_id:randomUUID(),project_id:projectId,preparation_id:prep,bindings})).call;
      }
      if((args && args.operationId!==prep) || (!args && !m.receipt?.request_id))throw Error('The saved provider call is missing or belongs to a different operation.');
      let receipt=m.receipt;
      if(fresh && await claimOnce(join(root,'assets','.studio-operations',prep))){
        // An interrupted request can incur a charge. Persist uncertainty before touching generate.
        await mark({state:'submission_unknown',request_id:null,output_ids:[]});
        let reply;
        try {reply=await call('generate',args);}
        catch{throw Error('Studio submission is unconfirmed. Use Recover / import to check this operation without submitting again.');}
        receipt=parseResult(reply,prep);
        await mark(receipt);
      }
      for(let i=0;i<180 && !['completed','failed','cancelled'].includes(receipt?.state);i++){
        const reply=receipt?.request_id
          ? await call('get_generation',{requestId:receipt.request_id,waitSeconds:20})
          : await call('recover_generation',{operationId:prep});
        const next=parseResult(reply,prep,receipt?.request_id);
        if(JSON.stringify(next)!==JSON.stringify(receipt))await mark(next);
        receipt=next;
        if(!['completed','failed','cancelled'].includes(receipt.state))await pause(3000);
      }
      if(receipt.state==='failed' || receipt.state==='cancelled')throw Error('Studio recorded a terminal failure or cancellation. Review this take before preparing a new one.');
      if(receipt.state!=='completed')throw Error('Studio is still processing the take. Use Recover / import to continue checking.');
    });
    job=jobFrom(await getProject(),prep);
  }
  if(job.mcp.receipt?.state==='completed' && !job.downloaded)await importOutput({native,studio,root,projectId,prep,job,pause});
}
function diagnostic(e) {
  const message=String(e?.message??'');
  if(message==='Studio sign-in required.')return 'The production Studio connection needs sign-in. Continue the saved request to open Studio authorization.';
  if(message==='Studio sign-in did not complete.')return message+' Continue the saved request to try again.';
  if(/insufficient scope|unauthorized|forbidden/i.test(message))return 'Studio permission is missing for this step. Check the connected account and use Recover / import for the same take.';
  if(/configured BFL Studio MCP|sign.in|authentication/i.test(message))return 'The Studio connection is unavailable. Check the configured MCP connection, then retry the saved take.';
  if(/^[^\n\r]{1,260}$/.test(message) && !/https?:|token|eyJ|receipt["']?\s*:/i.test(message))return message;
  return 'Studio execution was interrupted. Check the saved job and recover its existing operation.';
}
if(process.argv[1] && pathToFileURL(resolve(process.argv[1])).href===import.meta.url){
  const [root,projectId,prep,mode,auth]=process.argv.slice(2);
  const authorize=auth==='--authorize' ? url=>process.stdout.write(url+'\n') : undefined;
  try{await execute({root,projectId,prep,mode,authorize,native:(method,args)=>command(method,args,join(root,'storycraft.sock'))});}
  catch(e){console.error(diagnostic(e));process.exitCode=1;}
}
