import {createHash} from 'node:crypto';
import {isDeepStrictEqual as equal} from 'node:util';

function stableId(canvasId, projectId, key) {
  const bytes = createHash('sha256').update(JSON.stringify([canvasId, projectId, 'story-graph', key])).digest().subarray(0, 16);
  bytes[6] = (bytes[6] & 15) | 128;
  bytes[8] = (bytes[8] & 63) | 128;
  return bytes.toString('hex').replace(/^(........)(....)(....)(....)(.*)$/, '$1-$2-$3-$4-$5');
}

function position(x, y) {
  if (![x,y].every(Number.isFinite)) throw Error('Invalid story graph position');
  return {x,y};
}

function limited(value, max, label) {
  if (value.length > max) throw Error(label+' exceeds the Studio field limit of '+max);
  return value;
}

// story_canvas coordinates use the same units as the native board. Only the
// containing Studio scene needs a canvas-specific origin.
export function planStoryGraph(project, canvasId, bindings = {}, options = {}) {
  const id = key => stableId(canvasId, project.id, key);
  const origin = options.origin || {x:0,y:0};
  const assets = new Map(project.assets.map(a => [a.id,a]));
  const concepts = project.nodes.filter(n => n.concept_kind);
  const byId = new Map(concepts.map(c => [c.id,c]));
  const allLinks = project.story_links || [];
  const partition = options.partition || 'all';
  if (!['all','connected','unconnected','index'].includes(partition)) throw Error('Unknown canvas partition');
  const links = partition==='unconnected' || partition==='index' ? [] : allLinks;
  const linked = new Set(allLinks.flatMap(l => [l.from,l.to]));
  const ordered = [...concepts.filter(n => linked.has(n.id)),...concepts.filter(n => !linked.has(n.id))];
  const board = project.story_canvas || {};
  const records = [], coverage = {concepts:{}, notes:{}, relationships:[]}, warnings = [];
  const graph = id('concepts'), children = [];
  const nativeNotes = board.notes || [];
  function textCard(key,name,text,scene,pos) {
    return {id:id(key),kind:'text',name:limited(name,120,'Card name'),text:limited(text,50000,'Note'),scene,position:pos};
  }
  function addScene(key, name, at, size, inputs) {
    if (size.width>20000 || size.height>20000) throw Error(name+' exceeds the Studio scene size limit');
    const scene={id:id(key),name:limited(name,120,'Scene name'),position:at,size};
    if (inputs?.length) scene.inputs=inputs;
    records.push({type:'put_scene',scene});
  }
  if (partition === 'index') {
    if (!options.boards?.length) throw Error('An index needs a destination board');
    const lines = options.boards.map(b => b.title+'\nhttps://bfl-studio.preview.bfl.ai/canvas?project='+b.canvasId);
    const card = {id:id('index'),kind:'text',name:'Story graph and concept library',position:origin,text:lines.join('\n\n')};
    return {projectId:project.id,canvasId,records:[{type:'put_card',card}],coverage,warnings};
  }
  let bottom=64;
  for (const [i,c] of ordered.entries()) {
    if (partition==='connected' && !linked.has(c.id) || partition==='unconnected' && linked.has(c.id)) continue;
    bottom=Math.max(bottom,64+280*(1+Math.floor(i/4)));
    const local = c.selected_variant || c.asset || c.reference_assets?.[0];
    const asset = assets.get(local);
    const resolved = bindings.assets?.[local]?.assetId || asset?.remote_asset_id;
    const saved = board.positions?.[c.id];
    const pos = saved ? position(...saved) : position(24+320*(i%4),64+280*Math.floor(i/4));
    const key='concept/'+c.id, name=limited(c.title,120,'Concept title');
    const cardId=id(key);
    if (resolved) {
      const card={id:cardId,kind:'image',scene:graph,name,position:pos,supplied:true,selections:{image:{assetId:resolved}}};
      if (c.prompt) card.prompt=limited(c.prompt,16000,'Concept description');
      children.push(card);
    } else {
      const body=[c.concept_kind,c.prompt].filter(Boolean).join('\n\n');
      children.push(textCard(key,name,body,graph,pos));
      if (local) warnings.push({concept:c.id,asset:local,message:'Selected image needs a Studio Library binding.'});
    }
    coverage.concepts[c.id]={cardId,localAssetId:local || null,studioAssetId:resolved || null};
  }
  let index=0;
  function addNote(key,title,text,x,y,conceptId) {
    if (conceptId && !byId.has(conceptId)) throw Error('Unknown concept linked to note '+title);
    const details=conceptId ? text+'\n\n'+byId.get(conceptId).title : text;
    const card=textCard(key,title,details,graph,position(x,y));
    children.push(card);
    coverage.notes[key]={cardId:card.id,conceptId:conceptId || null};
  }
  for (const note of nativeNotes) {
    if (partition==='connected' && note.concept_id && !linked.has(note.concept_id)) continue;
    if (partition==='unconnected' && (!note.concept_id || linked.has(note.concept_id))) continue;
    addNote('note/'+note.id,note.title || 'Note',note.text || '',note.x,note.y,note.concept_id);
  }
  function editorialNote(key,title,text) {
    if (!text?.trim()) return;
    addNote(key,title,text,24+320*(index%4),bottom+280*Math.floor(index/4));
    index++;
  }
  if (partition!=='unconnected') {
    editorialNote('project-notes',project.name,project.notes);
    for (const scene of project.scenes) editorialNote('scene-notes/'+scene.id,scene.title,scene.description);
  }
  const minX=Math.min(0,...children.map(c=>c.position.x-12));
  const minY=children.length && partition==='unconnected' ? Math.min(...children.map(c=>c.position.y-64)) : Math.min(0,...children.map(c=>c.position.y-50));
  for (const c of children) c.position=position(c.position.x-minX,c.position.y-minY);
  const width=Math.max(340,...children.map(c=>c.position.x+324));
  const height=Math.max(260,...children.map(c=>c.position.y+510));
  addScene('concepts','Concepts and notes',position(origin.x,origin.y),{width,height});
  records.push(...children.map(card=>({type:'put_card',card})));

  // A relation is editorial metadata. A notes-only scene displays real endpoint
  // wires without introducing a media dependency into either character or shot.
  let rowY=origin.y;
  const groups=[];
  for (const l of links) {
    if (!byId.has(l.from) || !byId.has(l.to)) throw Error('Story link has an unknown endpoint');
    let group=groups.at(-1);
    if (!group || new Set([...group.endpoints,l.from,l.to]).size>14 || group.links.length===8) {
      group={endpoints:new Set(),links:[]};groups.push(group);
    }
    group.endpoints.add(l.from);group.endpoints.add(l.to);group.links.push(l);
  }
  const occurrences=new Map();
  for (const [i,group] of groups.entries()) {
    const gkey='relations/'+i, cols=Math.min(group.links.length,3);
    const gheight=56+320*(Math.ceil(group.links.length/cols)-1)+510;
    addScene(gkey,'Story relationships '+(i+1),position(origin.x+minX+width+36,rowY),
      {width:320*cols+34,height:gheight},[...group.endpoints].map(cid=>coverage.concepts[cid].cardId));
    rowY+=gheight+36;
    for (const [j,l] of group.links.entries()) {
      const base='link/'+JSON.stringify([l.from,l.relation,l.to]);
      const count=occurrences.get(base) || 0;
      occurrences.set(base,count+1);
      const key=count ? base+'/'+count : base;
      const body=[byId.get(l.from).title+' → '+byId.get(l.to).title,l.note,l.source?'Source: '+l.source:''].filter(Boolean).join('\n\n');
      const note=textCard(key,l.relation,body,id(gkey),position(18+320*(j%cols),56+320*Math.floor(j/cols)));
      records.push({type:'put_card',card:note});coverage.relationships.push({...l,cardId:note.id,groupId:id(gkey)});
    }
  }
  return {projectId:project.id,canvasId,records,coverage,warnings};
}

function entity(row) { return row.card || row.scene; }
function identity(row) { return entity(row).id; }

// Pass full, hydrated Studio records in the same put_card/put_scene shape.
// The previous plan is the last applied native baseline. An omitted source
// record remains in Studio until a person explicitly chooses to remove it.
export function diffStoryGraph(previous, desired, live) {
  for (const manifest of [previous,live].filter(Boolean)) {
    if (manifest.canvasId!==desired.canvasId || (manifest.projectId && manifest.projectId!==desired.projectId)) throw Error('Story graph destination mismatch');
  }
  const old=new Map((previous?.records || []).map(r=>[identity(r),r]));
  const current=new Map(live.records.map(r=>[identity(r),r]));
  const edits=[], conflicts=[], retained=[];
  for (const wanted of desired.records) {
    const id=identity(wanted), prior=old.get(id), actual=current.get(id);
    if (!prior && !actual) {edits.push(structuredClone(wanted));continue;}
    if (!actual) {
      if (equal(wanted,prior)) retained.push(id);
      else conflicts.push({id,field:'record',reason:'Removed in Studio and changed in Storycraft'});
      continue;
    }
    const goal=entity(wanted), seen=entity(actual), before=prior && entity(prior);
    const merged=structuredClone(seen);
    if (!prior) {
      if (!Object.keys(goal).every(k=>equal(goal[k],seen[k]))) conflicts.push({id,field:'record',reason:'Untracked Studio record already uses this ID'});
      continue;
    }
    if (before.kind && before.kind!==goal.kind) {
      if (before.kind==='text' && goal.kind==='image' && Object.keys(before).every(k=>equal(before[k],seen[k]))) edits.push(structuredClone(wanted));
      else conflicts.push({id,field:'kind',reason:'Card type or contents changed; preserve the Studio record'});
      continue;
    }
    for (const field of new Set([...Object.keys(goal),...Object.keys(before)])) {
      if (equal(goal[field],before[field]) || equal(goal[field],seen[field])) continue;
      if (!equal(before[field],seen[field])) {conflicts.push({id,field,reason:'Changed in Storycraft and Studio'});continue;}
      if (field in goal) merged[field]=structuredClone(goal[field]);
      else delete merged[field];
    }
    if (!equal(merged,seen)) edits.push(wanted.card?{type:'put_card',card:merged}:{type:'put_scene',scene:merged});
  }
  for (const id of old.keys()) if (!desired.records.some(r=>identity(r)===id) && current.has(id)) retained.push(id);
  return {edits:conflicts.length?[]:edits,conflicts,retained};
}
