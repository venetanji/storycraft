import test from 'node:test';
import assert from 'node:assert/strict';
import {planStoryGraph,diffStoryGraph} from './story-graph-canvas.mjs';
import {syncStoryGraph} from './story-graph-sync.mjs';

function fixture() {
  return {id:'p',name:'Test',notes:'Project notes',scenes:[{title:'Harbour',id:'scene',description:'Rain'}],
    story_links:[{from:'a',to:'b',relation:'writes to',note:'Before departing',source:'Story draft 2'}],
    assets:[{id:'port',remote_asset_id:'known'}],
    nodes:['a','b','c'].map((id,i)=>({id,title:id.toUpperCase(),concept_kind:'Character',asset:i===0?'port':null})),
    story_canvas:{positions:{},notes:[]}};
}
function studio() {
  let revision=1;
  const rows=new Map(), calls=[];
  const call=async(name,args)=>{
    calls.push(name);
    if(name==='read_canvas' && args.section==='node') return {node:structuredClone(rows.get(args.nodeId).card)};
    if(name==='read_canvas') return {revision,
      nodes:[...rows.values()].filter(r=>r.card).map(({card:c})=>({id:c.id,kind:c.kind,name:c.name,scene:c.scene,selected:c.selections?.image?.assetId,textLength:c.text?.length})),
      scenes:[...rows.values()].filter(r=>r.scene).map(({scene:s})=>({id:s.id,name:s.name,inputs:s.inputs||[]}))};
    assert.equal(args.baseNumber,revision);
    if(name==='preview_canvas_edits') return {proposalHash:'proposal'};
    assert.equal(name,'update_canvas');
    for (const e of args.edits) {
      if(e.card||e.scene) rows.set((e.card||e.scene).id,structuredClone(e));
      else {
        const g=rows.get(e.target).scene;
        if(e.type==='connect') g.inputs=[...new Set([...(g.inputs||[]),e.source])];
        if(e.type==='disconnect') g.inputs=g.inputs.filter(id=>id!==e.source);
      }
    }
    return {revision:++revision};
  };
  return {rows,call,calls};
}
test('graph partitions cover every concept and keep directed relationships as notes with sources',()=>{
  const p=fixture(),story=planStoryGraph(p,'one',{}, {partition:'connected'}), library=planStoryGraph(p,'two',{}, {partition:'unconnected'});
  assert.deepEqual(Object.keys(story.coverage.concepts),['a','b']);
  assert.deepEqual(Object.keys(library.coverage.concepts),['c']);
  const link=story.coverage.relationships[0];
  assert.equal(story.records.find(r=>r.card?.id===link.cardId).card.text,'A → B\n\nBefore departing\n\nSource: Story draft 2');
  assert.deepEqual(story.records.find(r=>r.scene?.id===link.groupId).scene.inputs,[story.coverage.concepts.a.cardId,story.coverage.concepts.b.cardId]);
  assert.equal(story.records.filter(r=>r.card?.kind==='image')[0].card.selections.image.assetId,'known');
  assert.deepEqual(story,planStoryGraph(p,'one',{}, {partition:'connected'}));
});
test('linked notes, edits and out-of-bounds moves sync while Studio selections and unrelated cards survive',async()=>{
  const project=fixture(), live=studio();let previous=null;
  const sync=()=>syncStoryGraph({project,canvasId:'one',call:live.call,previous,checkpoint:v=>{previous=structuredClone(v)}});
  await sync();const cid=previous.coverage.concepts.a.cardId;
  const card=live.rows.get(cid).card;
  card.selections.image={assetId:'new Studio take',requestId:'existing'};
  live.rows.set('outside',{type:'put_card',card:{id:'outside',kind:'text',name:'Independent',text:'User created'}});
  project.story_canvas.positions.a=[3000,6500];
  project.story_canvas.notes.push({id:'stable',title:'Performance',text:'Wait a beat.',x:3320,y:6500,concept_id:'a'});
  const changed=await sync();
  assert.equal(changed.applied,2);
  assert.equal(live.rows.get(cid).card.selections.image.assetId,'new Studio take');
  assert.deepEqual(live.rows.get(cid).card.position,{x:3000,y:6500});
  const id=previous.coverage.notes['note/stable'].cardId;
  assert.equal(live.rows.get(id).card.text,'Wait a beat.\n\nA');
  const noOp=await sync();assert.equal(noOp.applied,0);
  assert.ok(live.rows.has('outside'));
  project.story_canvas.notes.length=0;
  const removed=await sync();assert.ok(removed.retained.includes(id));assert.ok(live.rows.has(id));
  live.rows.delete(cid);
  const later=await sync();assert.equal(later.applied,0);assert.ok(later.retained.includes(cid));assert.ok(!live.rows.has(cid));
});
test('native and Studio edits to the same note conflict without changing the canvas',async()=>{
  const p=fixture(),live=studio();let previous;
  const sync=()=>syncStoryGraph({project:p,canvasId:'same',call:live.call,previous,checkpoint:v=>{previous=v}});
  await sync();
  const id=previous.coverage.notes['project-notes'].cardId;
  live.rows.get(id).card.text='Studio revision';
  p.notes='Native revision';
  const conflict=await sync();
  assert.equal(conflict.applied,0);assert.deepEqual(conflict.conflicts.map(c=>c.field),['text']);assert.equal(live.rows.get(id).card.text,'Studio revision');
});
test('foreign manifests and overfull canvases fail before any write',async()=>{
 const p=fixture(),one=planStoryGraph(p,'one'),two=planStoryGraph(p,'two');
 assert.throws(()=>diffStoryGraph(one,two,two),/destination mismatch/);
 const live=studio();
 for(let i=0;i<100;i++)live.rows.set('user'+i,{card:{id:'user'+i,kind:'text'}});
 await assert.rejects(syncStoryGraph({call:live.call,project:p,canvasId:'one',checkpoint:()=>{}}),/100 cards/);
 assert.ok(!live.calls.includes('update_canvas'));
});
