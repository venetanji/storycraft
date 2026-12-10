import {concurrent} from './studio-batch.mjs';
import {loadStudio} from './load-studio-board.mjs';
import {operate} from './studio-node.mjs';
import {exactBindings} from './desktop-generation.mjs';

const check=(ok,message)=>{if(!ok)throw Error(message);};
const nonempty=s=>typeof s==='string'&&s.length>0;
const studioUuid=/^[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}$/i;
const studioEditMethods=['canvas.preview_edits','canvas.apply_edits','canvas.select_outputs','canvas.add_concept_reference'];
export function requireStudioOperationId(id) {
  check(typeof id==='string'&&studioUuid.test(id),'A stable UUID operation_id is required for Studio Canvas.');
}
const selected=c=>Object.values(c.selections??{}).find(s=>s?.assetId)?.assetId??c.selected??null;
const pair=v=>Array.isArray(v)&&v.length===2&&v.every(Number.isFinite);
async function parallel(values,work,onError) {
  let failed=false;
  const results=await concurrent(values,4,async value=>{
    if(failed)throw Error('Stopped after an earlier read failure.');
    try{return await work(value);}catch(error){failed=true;onError?.(error);throw error;}
  });
  const errors=results.filter(r=>!r.ok);
  check(!errors.length,errors[0]?.error);
  return results.map(r=>r.value);
}
function sharedReadPool(call) {
  let active=0,failure;
  const waiting=[];
  const stop=error=>{
    failure??=error instanceof Error?error:Error(String(error??'Studio read failed.'));
    for(const job of waiting.splice(0))job.reject(failure);
  };
  const pump=()=>{
    while(!failure&&active<4&&waiting.length) {
      const job=waiting.shift();active++;
      Promise.resolve().then(()=>call(...job.args)).then(job.resolve,error=>{
        stop(error);job.reject(failure);
      }).finally(()=>{active--;pump();});
    }
  };
  return {stop,call:(...args)=>new Promise((resolve,reject)=>{
    if(failure)return reject(failure);
    waiting.push({args,resolve,reject});pump();
  })};
}
function bounded(values,max,label) {
  check(Array.isArray(values)&&values.length>0&&values.length<=max,`Choose 1-${max} ${label}.`);
}

// Merge only the exact full records accepted by Studio, preserving native links/history.
export function mergeBoardEdits(board,edits,revision,links=[]) {
  const next=structuredClone(board),original=new Map(next.groups.map(g=>[g.id,[...g.xy]]));
  for(const e of edits)if(e.type==='put_scene') {
    const s=e.scene;
    check(s&&nonempty(s.id)&&Number.isFinite(s.position?.x)&&Number.isFinite(s.position?.y)&&
      Number.isFinite(s.size?.width)&&Number.isFinite(s.size?.height)&&
      s.size.width>0&&s.size.height>0,'Full scene geometry is required.');
    const group={id:s.id,name:s.name,xy:[s.position.x,s.position.y],size:[s.size.width,s.size.height],inputs:s.inputs??[]};
    const i=next.groups.findIndex(g=>g.id===s.id);
    if(i<0)next.groups.push(group);else next.groups[i]=group;
  }
  const origins=new Map(next.groups.map(g=>[g.id,g.xy]));
  for(const c of next.cards)if(c.scene&&original.has(c.scene)&&origins.has(c.scene))
    c.xy=c.xy.map((x,i)=>x+origins.get(c.scene)[i]-original.get(c.scene)[i]);
  for(const e of edits) {
    if(e.type==='put_card') {
      const c=e.card;
      check(c&&nonempty(c.id)&&['text','image','sheet','video','audio','tool'].includes(c.kind)&&
        Number.isFinite(c.position?.x)&&Number.isFinite(c.position?.y),'Full card identity and geometry are required.');
      const origin=c.scene?origins.get(c.scene):[0,0];check(origin,'Card scene is missing.');
      const old=next.cards.find(n=>n.id===c.id),asset=selected(c);
      const card={...old,id:c.id,name:c.name,kind:c.kind,alias:c.alias,scene:c.scene??null,
        xy:[origin[0]+c.position.x,origin[1]+c.position.y],inputs:c.inputs??[],text:c.text??c.prompt??'',selected_asset:asset};
      if(asset!==old?.selected_asset||c.kind!==old?.kind)delete card.local_asset;
      const i=next.cards.findIndex(n=>n.id===c.id);if(i<0)next.cards.push(card);else next.cards[i]=card;
    } else if(e.type==='select') {
      const c=next.cards.find(c=>c.id===e.id);check(c,'Selection target is missing.');
      const asset=e.selection?.assetId??null;if(asset!==c.selected_asset)delete c.local_asset;c.selected_asset=asset;
    } else check(e.type==='put_scene','Use full put_card/put_scene records or select edits.');
  }
  for(const c of next.cards) {
    check(pair(c.xy),'Invalid card position.');
    check(Array.isArray(c.inputs)&&c.inputs.every(id=>next.cards.some(n=>n.id===id)),'A card input is missing from this canvas.');
  }
  for(const g of next.groups)check(g.inputs.every(id=>next.cards.some(n=>n.id===id)),'A scene input is missing from this canvas.');
  const ids=[...next.groups,...next.cards].map(x=>x.id);
  check(new Set(ids).size===ids.length,'Duplicate canvas identity.');
  for(const link of links) {
    const c=next.cards.find(c=>c.id===link.node_id);check(c,'Native link target is missing.');
    if(link.shot_id)c.local_shot=link.shot_id;
    if(link.concept_id)c.local_concept=link.concept_id;
  }
  next.revision=revision;next.source='Studio MCP revision '+revision;return next;
}

function editsFor(params,project,board) {
  const edits=params.edits;bounded(edits,30,'canvas edits');
  check(Number.isInteger(params.base_revision)&&board.revision===params.base_revision,'Sync this canvas before editing its new revision.');
  check(Buffer.byteLength(JSON.stringify(params))<240*1024,'Canvas edit request exceeds limit.');
  for(const e of edits) {
    check(['put_card','put_scene','select'].includes(e.type),'Use full put_card/put_scene records or select edits.');
    const before=board.cards.find(c=>c.id===(e.card?.id??e.id));
    const after=e.type==='put_card'?selected(e.card):e.type==='select'?e.selection?.assetId:before?.selected_asset;
    check(!(before?.selected_asset&&!after)||params.confirm_removal===true,'Clearing a selected take requires explicit confirm_removal.');
  }
  const links=params.links??[];check(Array.isArray(links)&&links.length<=64,'Too many native links.');
  check(new Set(links.map(l=>l.node_id)).size===links.length,'Duplicate native link target.');
  for(const l of links) {
    check(l.shot_id||l.concept_id,'A native link needs a shot or concept.');
    if(l.shot_id)check(project.shots.some(s=>s.id===l.shot_id),'Native shot belongs to another project.');
    if(l.concept_id)check(project.nodes.some(n=>n.id===l.concept_id&&n.concept_kind),'Native concept belongs to another project.');
  }
  const proposed=mergeBoardEdits(board,edits,params.base_revision+1,links);
  check(proposed.cards.length<=100,"Canvas exceeds Studio's 100-card limit. Use another loaded canvas for additional studies.");
  check(Buffer.byteLength(JSON.stringify(proposed))<240*1024,'Updated canvas exceeds native cache limit.');
  return proposed;
}

async function cache(local,params,board,result) {
  try {
    await local('canvas.import_board',{project_id:params.project_id,operation_id:params.operation_id+':cache',board,
      ...(params.concept===true?{concept:true}:{}),
      ...(params.episode?{episode:params.episode}:{})});
    return {...result,cached:true};
  } catch(error) {
    return {...result,cached:false,cache_error:error.message,
      recovery:result.loaded===true
        ?'Studio was read without changes. Load the same canvas ID again to recover its native cache.'
        :'Studio edit is applied. Use canvas.sync to refresh the cache; do not submit the edit again.'};
  }
}
function editArgs(p) {
  return {projectId:p.canvas_id,baseNumber:p.base_revision,operationId:p.operation_id,edits:p.edits,
    ...(p.confirm_removal===true?{confirmRemoval:true}:{})};
}

export async function workflowCommand(method,p,{local,withStudio,onReadError}) {
  if(method==='canvas.create') {
    check(typeof p.operation_id==='string'&&/^[0-9a-f]{8}-[0-9a-f]{4}-[1-8][0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/i.test(p.operation_id),'Canvas creation requires a stable UUID operation_id.');
  } else if(studioEditMethods.includes(method)) requireStudioOperationId(p.operation_id);
  const {project}=await local('projects.get',{project_id:p.project_id});
  check(project.id===p.project_id,'Native project identity mismatch.');
  if(method==='studio.inspect') {
    bounded(p.requests,8,'Studio metadata requests');
    check(new Set(p.requests.map(r=>r.id)).size===p.requests.length&&p.requests.every(r=>nonempty(r.id)),'Choose distinct metadata request IDs.');
    const requests=p.requests.map(r=>{
      const limit=r.limit??20;check(Number.isInteger(limit)&&limit>=1&&limit<=25,'Metadata limit must be 1-25.');
      check(r.media_kind==null||['image','video','audio'].includes(r.media_kind),'Invalid media kind.');
      check(!['active','recent'].includes(r.kind)||r.media_kind!=='audio','Generation history supports image or video; use a Library search for audio.');
      const page={limit,...(r.cursor?{cursor:r.cursor}:{}),...(r.media_kind?{kind:r.media_kind}:{})};
      if(r.kind==='canvases')return {...r,tool:'list_canvases',args:{limit,...(r.cursor?{before:r.cursor}:{})}};
      if(r.kind==='models')return {...r,tool:'list_models',args:{}};
      if(r.kind==='active')return {...r,tool:'list_generations',args:{...page,state:'running'}};
      if(r.kind==='recent')return {...r,tool:'list_generations',args:page};
      if(r.kind==='asset'){check(nonempty(r.asset_id),'An exact Library asset ID is required.');return {...r,tool:'get_asset',args:{assetId:r.asset_id}};}
      if(r.kind==='generation'){
        check(nonempty(r.request_id),'An exact generation request ID is required.');
        const waitSeconds=r.wait_seconds??0;
        check(Number.isInteger(waitSeconds)&&waitSeconds>=0&&waitSeconds<=60,'Generation wait must be 0-60 seconds.');
        return {...r,tool:'get_generation',args:{requestId:r.request_id,waitSeconds}};
      }
      check(r.kind==='search'&&typeof r.query==='string'&&r.query.trim()&&r.query.length<=120,'A focused project-reference search is required.');
      return {...r,tool:'search_library',args:{...page,query:r.query,...(r.folder_id?{folderId:r.folder_id}:{})}};
    });
    return withStudio(async call=>{
      const results=await concurrent(requests,4,async r=>({id:r.id,kind:r.kind,result:await call(r.tool,r.args)}));
      return {project_id:p.project_id,results:results.map((r,i)=>r.ok?r.value:{id:requests[i].id,kind:requests[i].kind,error:r.error})};
    },[...new Set(requests.map(r=>r.tool))]);
  }
  if(method==='canvas.inspect_batch') {
    bounded(p.targets,8,'inspection targets');
    const groups=new Map(),seen=new Set();
    for(const t of p.targets) {
      check(nonempty(t.canvas_id)&&nonempty(t.node_id)&&!seen.has(t.canvas_id+':'+t.node_id),'Choose distinct explicit inspection targets.');
      seen.add(t.canvas_id+':'+t.node_id);
      if(!groups.has(t.canvas_id))groups.set(t.canvas_id,[]);groups.get(t.canvas_id).push(t.node_id);
      check(project.board_library?.boards.some(b=>b.id===t.canvas_id&&b.cards.some(c=>c.id===t.node_id)),'Inspection target is not on a loaded project canvas.');
    }
    return withStudio(async call=>{
      // Canvas groups overlap, while their nested node/reference reads share one four-RPC bound.
      const reader=sharedReadPool(call);
      const snapshots=await parallel([...groups],async([canvas_id,node_ids])=>{
        try {
          return await workflowCommand('canvas.inspect',{project_id:p.project_id,canvas_id,node_ids,latest_run:p.latest_run},
            {local:async name=>{check(name==='projects.get','Batch inspection is read-only.');return {project};},
              withStudio:work=>work(reader.call),onReadError:reader.stop});
        } catch(error){reader.stop(error);throw error;}
      },reader.stop);
      return {project_id:p.project_id,snapshots};
    },['read_canvas',...(p.latest_run?['get_canvas_run']:[])]);
  }
  if(method==='canvas.load') {
    check(studioUuid.test(p.canvas_id??''),'Choose an exact Studio canvas UUID.');
    check(nonempty(p.operation_id),'A stable operation_id is required.');
    const prior=project.board_library?.boards.find(b=>b.id===p.canvas_id);
    return withStudio(async call=>{
      const loaded=await loadStudio(call,p.canvas_id,prior);
      return cache(local,p,loaded,{project_id:p.project_id,canvas_id:p.canvas_id,revision:loaded.revision,cards:loaded.cards.length,loaded:true});
    },['read_canvas']);
  }
  if(method==='canvas.create') {
    check(typeof p.title==='string'&&p.title.trim()&&p.title.length<=120,'Choose a canvas title of 1-120 characters.');
    return withStudio(async call=>{
      let created;
      try {created=await call('create_canvas',{operationId:p.operation_id,title:p.title});}
      catch(error){throw Error(`Canvas creation reply unavailable for ${p.operation_id}; preserve this identity and inspect before recovery. ${error.message}`);}
      check(nonempty(created.projectId),'Incomplete creation receipt; preserve the operation identity.');
      const result={project_id:p.project_id,canvas_id:created.projectId,operation_id:p.operation_id,created};
      let loaded;
      try {loaded=await loadStudio(call,created.projectId);}
      catch(error){return {...result,cached:false,cache_error:error.message,recovery:'Canvas was created. Import or sync its existing ID; do not create a replacement.'};}
      return cache(local,{...p,canvas_id:created.projectId},loaded,result);
    },['create_canvas','read_canvas']);
  }
  const board=project.board_library?.boards.find(b=>b.id===p.canvas_id);
  check(board,'Load this Studio canvas into the native project first.');
  if(method==='canvas.sync') {
    check(nonempty(p.operation_id),'A stable operation_id is required.');
    return withStudio(async call=>{
      const loaded=await loadStudio(call,p.canvas_id,board);
      const summary={project_id:p.project_id,canvas_id:p.canvas_id,revision:loaded.revision,cards:loaded.cards.length};
      return loaded===board&&!p.episode?{...summary,cached:true}:cache(local,p,loaded,summary);
    },['read_canvas']);
  }
  if(method==='canvas.add_concept_reference') {
    const concept=project.nodes.find(n=>n.id===p.concept_id&&n.concept_kind);
    const assetId=concept?.selected_variant||concept?.asset||concept?.reference_assets?.[0];
    const asset=project.assets.find(a=>a.id===assetId&&a.kind==='Image');
    const alias=concept?.reference_name?.trim()?concept.reference_name:
      (concept?.title??'').replace(/[^a-zA-Z0-9]/gu,'-').toLowerCase().replace(/^-+|-+$/g,'').slice(0,32);
    check(asset?.sha256&&/^[a-z0-9][a-z0-9_-]{0,31}$/.test(alias??''),'Choose a concept with a selected, Studio-bound image and a valid reference handle.');
    return withStudio(async call=>{
      const outline=await call('read_canvas',{projectId:p.canvas_id});
      check(outline.projectId===p.canvas_id&&Number.isInteger(outline.revision)&&Array.isArray(outline.nodes),'Incomplete Studio canvas revision.');
      check(p.expected_revision==null||outline.revision===p.expected_revision,'This canvas changed. Refresh the node before adding a reference.');
      const [{remote_asset_id:remote}]=await exactBindings(project,{media_refs:[{asset_id:asset.id,path:asset.path,sha256:asset.sha256,kind:'Image'}]},call);
      const current=await loadStudio(call,p.canvas_id,board,outline);
      check(current.revision===outline.revision,'Canvas changed during reference review. Refresh before editing.');
      const existing=current.cards.find(c=>c.alias===alias);
      check(!existing||(existing.selected_asset===remote&&['image','sheet'].includes(existing.kind)),'That canvas alias already points to different media.');
      const id=existing?.id??p.operation_id;
      check(existing||!outline.nodes.some(n=>n.id===id),'The reference operation ID is already in use.');
      const x=Math.max(0,...current.groups.map(g=>g.xy[0]+g.size[0]))+48;
      const y=Math.max(0,...current.cards.filter(c=>Math.abs(c.xy[0]-x)<320).map(c=>c.xy[1]+280));
      const position={x,y};
      const edits=existing?[]:[{type:'put_card',card:{id,kind:'image',name:concept.title,alias,position,supplied:true,selections:{image:{assetId:remote}}}}];
      const next=mergeBoardEdits(current,edits,outline.revision+edits.length,[{node_id:id,concept_id:concept.id}]);
      next.cards.find(c=>c.id===id).local_asset=asset.id;
      check(Buffer.byteLength(JSON.stringify(next))<240*1024,'Updated canvas exceeds native cache limit.');
      if(edits.length) {
        const args={projectId:p.canvas_id,baseNumber:outline.revision,operationId:p.operation_id,edits};
        const proposal=await call('preview_canvas_edits',args);
        check(nonempty(proposal.proposalHash),'Studio returned no edit preview.');
        const result=await call('update_canvas',{...args,proposalHash:proposal.proposalHash});
        check(result.projectId===p.canvas_id&&result.revision===next.revision,'Inspect the canvas before continuing this reference operation.');
      }
      return cache(local,p,next,{projectId:p.canvas_id,reference_id:id,alias,revision:next.revision});
    },['read_canvas','get_asset','preview_canvas_edits','update_canvas']);
  }
  if(method==='canvas.inspect') {
    bounded(p.node_ids,8,'target nodes');check(new Set(p.node_ids).size===p.node_ids.length,'Duplicate target node.');
    const requested=p.previews??[];
    check(Array.isArray(requested)&&requested.length<=8,'Choose at most eight exact asset previews.');
    return withStudio(async call=>{
      try {
      const outline=await call('read_canvas',{projectId:p.canvas_id});
      check(outline.projectId===p.canvas_id&&Number.isInteger(outline.revision),'Incomplete canvas identity/revision.');
      const revision=outline.revision,memo=new Map();
      const node=id=>{
        if(!memo.has(id))memo.set(id,(async()=>{
          // Stop the shared pool here, before its permit can start another queued RPC.
          try {
          const brief=outline.nodes.find(n=>n.id===id);check(brief,'Node is not on this canvas.');
          const r=await call('read_canvas',{projectId:p.canvas_id,section:'node',nodeId:id,limit:10000});
          check(r.projectId===p.canvas_id&&r.revision===revision&&r.node?.id===id,'Canvas revision changed during inspection.');
          const n={...r.node};
          while(n.kind==='text'&&(n.text??'').length<(brief.textLength??0)) {
            const more=await call('read_canvas',{projectId:p.canvas_id,section:'node',nodeId:id,offset:n.text.length,limit:10000});
            check(more.revision===revision&&more.node?.id===id&&more.node.text,'Incomplete or changed text.');n.text+=more.node.text;
          }
          return n;
          } catch(error){onReadError?.(error);throw error;}
        })());
        return memo.get(id);
      };
      const nodes=await parallel(p.node_ids,node,onReadError);
      const ids=p.include_references===false?[]:[...new Set(nodes.flatMap(n=>[...(n.inputs??[]),...(outline.scenes.find(s=>s.id===n.scene)?.inputs??[])]))].filter(id=>!p.node_ids.includes(id));
      check(ids.length<=96,'Narrow the inspection to fewer reference inputs.');
      const references=await parallel(ids,node,onReadError);
      const previews=[],preview_content=[],assets=new Map();
      for(const item of requested) {
        const n=[...nodes,...references].find(n=>n.id===item.node_id);
        const saved=board.cards.find(c=>c.id===item.node_id);
        check(n&&nonempty(item.asset_id)&&
          (selected(n)===item.asset_id||saved?.runs?.some(r=>r.outputs?.some(o=>o.assetId===item.asset_id))),
        'Preview asset must be selected on this inspected node or recorded in its native run history.');
        if(!assets.has(item.asset_id))assets.set(item.asset_id,item);
      }
      const pictures=await parallel([...assets.values()],async item=>{
        const reply=await call('get_asset',{assetId:item.asset_id,preview:true},{raw:true});
        const asset=reply.structuredContent??JSON.parse(reply.content.find(c=>c.type==='text').text);
        const images=(reply.content??[]).filter(c=>c.type==='image');
        check(asset.id===item.asset_id&&(asset.state==='ready'||(asset.state==null&&images.length>0)),'Preview asset identity/readiness mismatch.');
        const kind=[...nodes,...references].find(n=>n.id===item.node_id).kind;
        if(['image','sheet','video','audio'].includes(kind))check(asset.kind===(kind==='sheet'?'image':kind),'Preview media role does not match its node.');
        return {item,asset,images};
      });
      for(const {item,asset,images} of pictures) {
        previews.push({node_id:item.node_id,asset_id:item.asset_id,asset,inline_images:images.length});
        preview_content.push({type:'text',text:'Preview: '+item.node_id+' / asset:'+item.asset_id},...images);
      }
      let latest;
      if(p.latest_run===true) {
        latest=await call('get_canvas_run',{projectId:p.canvas_id});
        check(latest.projectId===p.canvas_id,'Latest run belongs to another canvas.');
      }
      const end=await call('read_canvas',{projectId:p.canvas_id});check(end.revision===revision,'Canvas revision changed during inspection.');
      return {project_id:p.project_id,canvas_id:p.canvas_id,revision,nodes,references,previews,
        ...(preview_content.length?{preview_content}:{}),
        ...(latest?{latest_run_candidate:latest,recovery_note:'A latest run is evidence to inspect, not proof of a batch operation. No receipt was rebound or generation retried.'}:{})};
      } catch(error){onReadError?.(error);throw error;}
    },['read_canvas',...(p.latest_run?['get_canvas_run']:[]),...(p.previews?.length?['get_asset']:[])]);
  }
  if(method==='canvas.preview_edits'||method==='canvas.apply_edits') {
    const proposed=editsFor(p,project,board);
    if(method==='canvas.apply_edits')check(nonempty(p.proposal_hash),'Use the exact proposal_hash returned by canvas.preview_edits.');
    return withStudio(async call=>{
      if(method==='canvas.preview_edits') {
        const preview=await call('preview_canvas_edits',editArgs(p));
        check(preview.projectId===p.canvas_id&&preview.baseNumber===p.base_revision&&nonempty(preview.proposalHash),'Incomplete or mismatched edit preview.');
        return {project_id:p.project_id,canvas_id:p.canvas_id,base_revision:p.base_revision,operation_id:p.operation_id,proposal_hash:preview.proposalHash,preview};
      }
      let result;
      try {result=await call('update_canvas',{...editArgs(p),proposalHash:p.proposal_hash});}
      catch(error){throw Error(`Canvas edit response unavailable for operation ${p.operation_id}. Inspect its revision before recovery; no retry was made. ${error.message}`);}
      check(result.projectId===p.canvas_id&&Number.isInteger(result.revision)&&result.revision>p.base_revision,'Incomplete edit receipt; inspect the saved operation before recovery.');
      proposed.revision=result.revision;proposed.source='Studio MCP revision '+result.revision;
      return cache(local,p,proposed,{project_id:p.project_id,canvas_id:p.canvas_id,revision:result.revision,operation_id:p.operation_id});
    },method==='canvas.preview_edits'?['preview_canvas_edits']:['update_canvas']);
  }
  if(method==='canvas.select_outputs') {
    bounded(p.selections,8,'output selections');
    check(new Set(p.selections.map(s=>s.node_id)).size===p.selections.length,'Duplicate selection target.');
    return withStudio(async call=>{
      const memo=new Map(),cachedCall=(name,args)=>{
        const key=JSON.stringify([name,args]);if(!memo.has(key))memo.set(key,call(name,args));return memo.get(key);
      };
      const reads=await parallel(p.selections,async s=>{
        check(nonempty(s.node_id)&&nonempty(s.run_id)&&nonempty(s.asset_id),'A node, verified run and output asset are required.');
        const r={projectId:p.canvas_id,nodeId:s.node_id,runId:s.run_id};
        const run=await operate(cachedCall,{...r,action:'status'});
        check(['ready','completed'].includes(run.status),'Selected run has not completed.');
        const output=run.outputs.find(o=>o.assetId===s.asset_id);check(output,'Asset is not an output of this node/run.');
        const state=await operate(cachedCall,{...r,action:'read'});
        return {state,edit:{type:'select',id:s.node_id,selection:{assetId:s.asset_id,...(output.requestId?{requestId:output.requestId}:{})}}};
      });
      const revision=reads[0].state.revision;check(reads.every(r=>r.state.revision===revision),'Canvas revision changed during output selection.');
      const params={...p,base_revision:revision,edits:reads.map(r=>r.edit)};
      const proposed=editsFor(params,project,board),args=editArgs(params);
      const preview=await call('preview_canvas_edits',args);
      check(preview.projectId===p.canvas_id&&preview.baseNumber===revision&&nonempty(preview.proposalHash),'Incomplete or mismatched output-selection preview.');
      let result;
      try {result=await call('update_canvas',{...args,proposalHash:preview.proposalHash});}
      catch(error){throw Error(`Output selection response unavailable for ${p.operation_id}; inspect before recovery. No generation was submitted. ${error.message}`);}
      check(result.projectId===p.canvas_id&&Number.isInteger(result.revision)&&result.revision>revision,'Incomplete output-selection receipt.');
      proposed.revision=result.revision;proposed.source='Studio MCP revision '+result.revision;
      return cache(local,p,proposed,{project_id:p.project_id,canvas_id:p.canvas_id,revision:result.revision,selected:p.selections});
    },['read_canvas','get_canvas_run','preview_canvas_edits','update_canvas']);
  }
  throw Error('Unknown Studio authoring method.');
}
