import test from 'node:test';
import assert from 'node:assert/strict';
import {mkdtemp,mkdir,writeFile,rm} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {createHash,randomUUID} from 'node:crypto';
import {execute,exactBindings} from './desktop-generation.mjs';

const prep='c3cf3562-155b-459a-8af2-1e948c849473',rid='aedb2570-fe69-4efe-903b-725f0d861e31',output='a355bbb7-5c8f-41be-a57b-231050aa5098';
async function fixture(t){
  const root=await mkdtemp(join(tmpdir(),'storycraft-gui-gen-'));t.after(()=>rm(root,{recursive:true,force:true}));
  const job={kind:'Video',submission_id:prep,mcp:{desktop:true,request:{},call:null,receipt:null,imports:[]}};
  const project={id:'local',assets:[],nodes:[],jobs:[job]}, calls=[];
  const digest=createHash('sha256').update('video fixture').digest('hex');
  const native=async(method,a)=>{
    calls.push(method);
    switch(method){
      case 'projects.get':return {project:structuredClone(project)};
      case 'generation.mcp_bind':job.mcp.call={operationId:prep,task:'video',model:'flux-3-omni',input:{prompt:'approved'}};return {call:structuredClone(job.mcp.call)};
      case 'generation.mcp_receipt':job.mcp.receipt={request_id:a.request_id,state:a.state,output_ids:a.output_ids};return {};
      case 'generation.mcp_import':assert.equal(a.sha256,digest);assert.equal(a.remote_asset_id,output);return {status:'importing'};
      case 'generation.mcp_import_status':job.downloaded=true;return {status:'completed'};
      default:throw Error('Unexpected native '+method);
    }
  };
  // A previously acknowledged download exercises native import without requesting an actual transferable URL.
  const dir=join(root,'assets','.studio-downloads',prep,output);await mkdir(dir,{recursive:true});
  await writeFile(join(dir,'output.mp4'),'video fixture');
  await writeFile(join(dir,'original.json'),JSON.stringify({assetId:output,kind:'video',file:'output.mp4',bytes:13}));
  const ready={results:[{requestId:rid,state:'ready',outputIds:[output]}]};
  const call=async(name,args)=>{
    calls.push(name);
    if(name==='generate'){
      assert.deepEqual(args,job.mcp.call);
      assert.equal(job.mcp.receipt.state,'submission_unknown');
      return {operationId:prep,results:[{requestId:rid,accepted:true,state:'accepted',outputIds:[]}]};
    }
    if(name==='get_generation'){assert.equal(args.requestId,rid);return ready;}
    if(name==='recover_generation'){assert.equal(args.operationId,prep);return ready;}
    throw Error('Unexpected Studio '+name);
  };
  const options={root,projectId:'local',prep,mode:'confirm',native,studio:async(_s,fn)=>fn(call),pause:async()=>{}};
  return {options,job,calls,call};
}
test('GUI confirmation uses the exact frozen call once and imports its accepted, then ready, original',async t=>{
  const {job,options,calls}=await fixture(t);await execute(options);await execute(options);
  assert.ok(job.downloaded);assert.deepEqual(calls.filter(c=>c==='generate'),['generate']);
  assert.ok(calls.includes('get_generation'));assert.ok(calls.includes('generation.mcp_import_status'));
});
test('lost acceptance is recovered by operation and never purchased again',async t=>{
  const {options,job,calls}=await fixture(t);
  options.studio=async(s,fn)=>fn(async name=>{assert.equal(name,'generate');throw Error('transport closed');});
  await assert.rejects(execute(options),/unconfirmed/);assert.equal(job.mcp.receipt.state,'submission_unknown');
  options.studio=async(s,fn)=>fn(async(name,args)=>{calls.push(name);assert.equal(name,'recover_generation');return {results:[{requestId:rid,state:'ready',outputIds:[output]}]};});
  await execute({...options,mode:'recover'});assert.ok(job.downloaded);assert.equal(calls.filter(x=>x==='recover_generation').length,1);
});
test('a saved desktop job reconnects before submitting once after explicit sign-in',async t=>{
  const {options,job,calls,call}=await fixture(t);
  let connections=0, consents=0;
  const authorize=()=>consents++;
  const connect=async (_server,work,settings)=>{
    connections++;
    if(consents)return work(call);
    if(!settings.authorize)throw Error('Studio sign-in required.');
    assert.equal(settings.authorize,authorize);
    assert.equal(job.mcp.receipt,null);
    assert.equal(job.mcp.call,null);
    settings.authorize();
    return work(call);
  };
  await assert.rejects(execute({...options,studio:undefined,connect}),/Studio sign-in required/);
  assert.deepEqual(calls,['projects.get']);
  await execute({...options,studio:undefined,connect,authorize});
  assert.equal(connections,4);
  assert.equal(consents,1);
  assert.equal(calls.filter(name=>name==='generate').length,1);
  assert.ok(job.downloaded);
});
test('a failure after Studio work begins does not open sign-in or replay the job',async t=>{
  const {options,job}=await fixture(t);
  let connections=0;
  const authorize=()=>assert.fail('Authorization must precede work');
  const connect=async (_server,work)=>{
    connections++;
    return work(async name=>{
      assert.equal(name,'generate');
      throw Error('Studio sign-in required.');
    });
  };
  await assert.rejects(execute({...options,studio:undefined,connect,authorize}),/unconfirmed/);
  assert.equal(connections,1);
  assert.equal(job.mcp.receipt.state,'submission_unknown');
});
test('a running externally owned receipt can be imported without submission',async t=>{
  const {options,job,calls}=await fixture(t);job.mcp.desktop=false;job.mcp.call={operationId:prep};
  job.mcp.receipt={state:'running',request_id:rid,output_ids:[]};await execute({...options,mode:'recover'});
  assert.ok(job.downloaded);assert.equal(calls.includes('generate'),false);assert.equal(calls.includes('generation.mcp_bind'),false);
});
test('exact board references validate the frozen bytes, Library ID and kind',async t=>{
  const {options}=await fixture(t);const id=randomUUID(),remote=randomUUID(),path=join(options.root,'input');
  await writeFile(path,'frozen');const sha256=createHash('sha256').update('frozen').digest('hex');
  const p={assets:[{id,path}],nodes:[],board_library:{boards:[{cards:[{local_asset:id,selected_asset:remote}]}]}};
  const reference={asset_id:id,path,sha256};
  const call=async(n,a)=>{assert.equal(n,'get_asset');assert.equal(a.assetId,remote);return {kind:'image',id:remote};};
  assert.deepEqual(await exactBindings(p,{first_frame:reference},call),[{asset_id:id,sha256,remote_asset_id:remote}]);
  p.board_library.boards[0].cards.push({local_asset:id,selected_asset:randomUUID()});
  await assert.rejects(exactBindings(p,{first_frame:reference},call),/one exact/);
  await writeFile(path,'changed');await assert.rejects(exactBindings(p,{first_frame:reference},call),/changed/);
});
