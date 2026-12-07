import {randomUUID} from 'node:crypto';
import {isDeepStrictEqual as equal} from 'node:util';
import {planStoryGraph,diffStoryGraph} from './story-graph-canvas.mjs';

const body = row => row.card || row.scene;
const key = row => body(row).id;

// Hydrate only cards that might be written. Studio's scene outline omits
// geometry, so a later scene edit can safely change connections, not its bounds.
async function readChanged(call, canvasId, desired, previous, outline) {
  const known = new Map((previous?.records || []).map(r=>[key(r),r]));
  const scenes = new Map(outline.scenes.map(s=>[s.id,s]));
  const cards = new Map(outline.nodes.map(n=>[n.id,n]));
  const records=[];
  for (const row of desired.records) {
    const id=key(row), prior=known.get(id);
    if (row.scene) {
      const actual=scenes.get(id);
      if (actual) records.push({type:'put_scene',scene:{...prior?.scene,...actual,inputs:actual.inputs?.length?actual.inputs:undefined}});
      continue;
    }
    if (!cards.has(id)) continue;
    if (prior && equal(row,prior)) {records.push(prior);continue;}
    const full=await call('read_canvas',{projectId:canvasId,section:'node',nodeId:id,limit:10000});
    const card=full.node;
    if (!card || card.id!==id) throw Error('Studio did not return card '+id);
    // Text from read_canvas is sliced by offset, even when the card was accepted whole.
    if (card.kind==='text') {
      const length=cards.get(id).textLength;
      while (card.text.length<length) {
        const page=await call('read_canvas',{projectId:canvasId,section:'node',nodeId:id,offset:card.text.length,limit:10000});
        if (!page.node?.text) throw Error('Incomplete Studio text for '+id);
        card.text+=page.node.text;
      }
    }
    records.push({type:'put_card',card});
  }
  const wanted = new Set(desired.records.map(key));
  for (const prior of known.values()) {
    const id=key(prior);
    if (!wanted.has(id) && (cards.has(id) || scenes.has(id))) records.push(prior);
  }
  return {projectId:desired.projectId,canvasId,records};
}

export async function syncStoryGraph({call,project,canvasId,bindings={},options={},previous=null,checkpoint,previewOnly=false}) {
  const desired=planStoryGraph(project,canvasId,bindings,options);
  const outline=await call('read_canvas',{projectId:canvasId});
  const live=await readChanged(call,canvasId,desired,previous,outline);
  const changes=diffStoryGraph(previous,desired,live);
  if (changes.conflicts.length) return {...changes,applied:0,revision:outline.revision,warnings:desired.warnings};
  const known=new Map((previous?.records || []).map(r=>[key(r),r]));
  const planned=new Map(desired.records.map(r=>[key(r),r]));
  const liveScene=new Map(outline.scenes.map(s=>[s.id,s]));
  const edits=[], owners=[];
  function add(row,owner){edits.push(row);owners.push(owner);}
  const warnings=[...desired.warnings];
  for (const row of changes.edits) {
    const id=key(row), prior=known.get(id);
    if (prior && row.scene && liveScene.has(id)) {
      const want=planned.get(id).scene;
      // Studio grows scene frames to contain their children. Leave its live
      // frame geometry in place when a new or dragged card expands the board.
      if (prior.scene.name!==want.name) {
        changes.conflicts.push({id,field:'name',reason:'Cannot replace a Studio group without its live geometry'});
        continue;
      }
      const old=new Set(prior.scene.inputs||[]), next=new Set(want.inputs||[]);
      for (const source of old) if (!next.has(source)) add({type:'disconnect',source,target:id},id);
      for (const source of next) if (!old.has(source)) add({type:'connect',source,target:id},id);
    } else add(row,id);
  }
  if (changes.conflicts.length) return {...changes,edits:[],applied:0,revision:outline.revision,warnings:desired.warnings};
  const newCardCount=edits.filter(e=>e.card && !outline.nodes.some(n=>n.id===e.card.id)).length;
  if (outline.nodes.length+newCardCount>100) throw Error('Studio allows 100 cards per canvas; '+(outline.nodes.length+newCardCount)+' requested. Partition the graph or use another canvas.');
  if (previewOnly) return {...changes,edits,applied:0,revision:outline.revision,warnings:desired.warnings};
  if (typeof checkpoint!=='function') throw Error('A durable manifest checkpoint is required.');
  let revision=outline.revision;
  let applied=0;
  // Retain baselines of source-deleted records for later reconciliation.
  const accepted = new Map(known);
  for (let i=0;i<edits.length;i+=30) {
    const batch=edits.slice(i,i+30);
    const args={projectId:canvasId,operationId:randomUUID(),baseNumber:revision,edits:batch};
    const pending=await call('preview_canvas_edits',args);
    const result=await call('update_canvas',{...args,proposalHash:pending.proposalHash});
    revision=result.revision;
    applied+=batch.length;
    for (const owner of owners.slice(i,i+30)) if (!owners.slice(i+30).includes(owner)) accepted.set(owner,planned.get(owner));
    await checkpoint({projectId:project.id,canvasId,revision,records:[...accepted.values()]});
  }
  const latest=await call('read_canvas',{projectId:canvasId});
  const nodes=new Map(latest.nodes.map(n=>[n.id,n]));
  for (const wanted of edits.filter(e=>e.card).map(e=>e.card)) {
    const node=nodes.get(wanted.id);
    if (!node || node.kind!==wanted.kind || node.scene!==wanted.scene || node.name!==wanted.name) throw Error('Studio readback failed for '+wanted.id);
    if (wanted.kind==='image' && wanted.selections?.image?.assetId!==node.selected) throw Error('Studio selection differs on '+wanted.id);
    if (wanted.kind==='text' && node.textLength!==Array.from(wanted.text).length && node.textLength!==wanted.text.length) throw Error('Studio note length differs on '+wanted.id);
  }
  for (const row of desired.records) accepted.set(key(row),row);
  const manifest={...desired,revision:latest.revision,records:[...accepted.values()]};
  await checkpoint(manifest);
  return {applied,revision:latest.revision,conflicts:[],retained:changes.retained,warnings};
}
