import {test} from 'node:test';
import assert from 'node:assert/strict';
import {canvasPlan} from './canvas-plan.mjs';

const project = {
  id:'project', nodes:[{id:'actor',title:'Actor',concept_kind:'Character',reference_name:'actor',asset:'portrait'}],
  assets:['portrait','other','take'].map(id => ({id,name:id,kind:id==='take'?'Video':'Image',remote_asset_id:id})),
  scenes:[{id:'first',title:'First'},{id:'second',title:'Second'}],
  shots:['first','second'].map((scene,i) => ({
    id:scene,scene,title:scene,description:'@actor',concept_variants:{actor:'portrait'},video_asset:i?'take':null
  }))
};
const bindings={characterSheets:{actor:{preset:'expressions'}}};
test('new reference-mode takes use the sheet and existing takes retain their selected portrait',()=>{
  const plan=canvasPlan(project,'canvas',bindings);
  const cards=plan.edits.flatMap(e=>e.card?[e.card]:[]);
  const sheet=cards.find(c=>c.kind==='sheet'), portrait=cards.find(c=>c.alias==='actor');
  const fresh=cards.find(c=>c.name==='first'), archived=cards.find(c=>c.name==='second');
  assert.equal(sheet.preset,'expressions');
  assert.deepEqual(sheet.inputs,[portrait.id]);
  assert.deepEqual(fresh.inputs,[sheet.id]);
  assert.equal(fresh.prompt,'@'+sheet.alias);
  assert.deepEqual(archived.inputs,[portrait.id]);
  assert.deepEqual(archived.selections,{video:{assetId:'take'}});
  const scenes=plan.edits.flatMap(e=>e.scene?[e.scene]:[]);
  for (const s of scenes) for (const ref of s.inputs||[]) assert.equal(cards.find(c=>c.id===ref).scene,undefined);
  assert.ok(archived.position.x < scenes.find(s=>s.id===archived.scene).size.width);
  assert.deepEqual(plan,canvasPlan(project,'canvas',bindings));
});
test('one mention cannot refer to two character variants in the same shot',()=>{
  assert.throws(()=>canvasPlan(project,'canvas',{...bindings,shots:{second:{references:[{asset:'other',name:'actor'}]}}}),/Ambiguous @actor/);
});
test('named audio from the native graph and saved sound and speed reach the video card',()=>{
  const p=structuredClone(project);
  p.assets.push({id:'voice',kind:'Audio',name:'Dialogue',remote_asset_id:'studio-voice'});
  p.nodes.push({id:'target',shot_id:'first'},{id:'guide',reference_name:'dialogue',asset:'voice'});
  p.edges=[['guide','target']];
  Object.assign(p.shots[0],{description:'@dialogue',generation:{studio_options:{generate_audio:false,generation_mode:'quality'}}});
  const cards=canvasPlan(p,'canvas',bindings).edits.flatMap(e=>e.card?[e.card]:[]);
  const audio=cards.find(c=>c.kind==='audio'),video=cards.find(c=>c.name==='first');
  assert.equal(audio.selections.audio.assetId,'studio-voice');
  assert.ok(video.inputs.includes(audio.id));
  assert.equal(video.videoSettings.sound,false);
  assert.equal(video.videoSettings.speed,'quality');
});
