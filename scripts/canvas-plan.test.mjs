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

test('camera exports separately, resolves exact sheet mentions and preserves selected takes',()=>{
  const p=structuredClone(project);
  p.shots[0].description='Pass the bread.';
  p.shots[0].camera='Slow push toward @actor.';
  p.shots[1].camera='Locked wide shot.';
  const cards=canvasPlan(p,'canvas',bindings).edits.flatMap(e=>e.card?[e.card]:[]);
  const sheet=cards.find(c=>c.kind==='sheet');
  const fresh=cards.find(c=>c.name==='first'),archived=cards.find(c=>c.name==='second');
  assert.equal(fresh.prompt,'Pass the bread.');
  assert.equal(fresh.camera,'Slow push toward @'+sheet.alias+'.');
  assert.ok(fresh.inputs.includes(sheet.id));
  assert.equal(fresh.videoSettings.model,'flux-3-omni');
  assert.equal(fresh.videoSettings.mode,'references');
  assert.equal(archived.camera,'Locked wide shot.');
  assert.equal(archived.selections.video.assetId,'take');
  assert.equal(project.shots[0].camera,undefined);
});

test('legacy camera defaults empty, while invalid or unresolved video guidance fails',()=>{
  const p=structuredClone(project);
  const first=()=>canvasPlan(p,'canvas',bindings).edits.find(e=>e.card?.name==='first').card;
  assert.equal(first().camera,'');
  for(const camera of ['x'.repeat(501),42,'Close on @unknown.','x'.repeat(493)+' @actor']) {
    p.shots[0].camera=camera;
    assert.throws(first,/camera direction|Unresolved/);
  }
  p.shots[0].camera='Push toward @actor.';
  p.shots[0].use_anchor=true;
  p.shots[0].anchor_asset='other';
  const start=first();
  assert.equal(start.videoSettings.model,'flux-3-omni');
  assert.equal(start.videoSettings.mode,'start');
  assert.equal(start.inputs.length,2); // Explicit refs are preserved for review, never silently dropped.
  assert.equal(start.camera,'Push toward @actor.');
});

test('Canvas resolves only the explicitly selected and hash-bound Concept audio take',()=>{
  const p=structuredClone(project);
  const alias='aud-1234567890123456789012345678';
  const other='aud-8765432109876543210987654321';
  const sha256='f'.repeat(64);
  p.nodes[0].audio_assets=[{asset_id:'voice2',alias:other},{asset_id:'voice',alias}];
  p.assets.push({id:'voice',kind:'Audio',name:'Approved voice',sha256},{id:'voice2',kind:'Audio',name:'Alternate',sha256});
  p.shots[0].description='Follow @'+alias;
  assert.throws(()=>canvasPlan(p,'canvas',bindings),/No verified Studio audio/);
  const mapped={...bindings,assets:{voice:{assetId:'studio-voice',sha256}}};
  const cards=canvasPlan(p,'canvas',mapped).edits.flatMap(e=>e.card?[e.card]:[]);
  const audio=cards.filter(c=>c.kind==='audio');
  assert.equal(audio.length,1);
  assert.equal(audio[0].selections.audio.assetId,'studio-voice');
  assert.ok(cards.find(c=>c.name==='first').inputs.includes(audio[0].id));
  p.assets[3].kind='Image';
  assert.throws(()=>canvasPlan(p,'canvas',mapped),/No verified Studio audio/);
});
