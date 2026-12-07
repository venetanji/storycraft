import test from 'node:test';
import assert from 'node:assert/strict';
import {loadStudio,loadFile} from './load-studio-board.mjs';
import {mkdtemp,writeFile,rm} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join} from 'node:path';

test('saved plan uses group origins and local shot and selection bindings',async t=>{
  const dir=await mkdtemp(join(tmpdir(),'board-test-'));
  t.after(()=>rm(dir,{recursive:true,force:true}));
  const path=join(dir,'plan.json');
  const scene={id:'scene',name:'Port',position:{x:200,y:300},size:{width:600,height:400}};
  const card={id:'shot',kind:'video',name:'Boat',scene:'scene',position:{x:20,y:48},selections:{video:{assetId:'remote'}}};
  await writeFile(path,JSON.stringify({projectId:'board',edits:[{type:'put_scene',scene},{type:'put_card',card},{type:'put_scene',scene:{...scene,inputs:['shot']}}]}));
  await writeFile(join(dir,'bindings.json'),JSON.stringify({ids:{'shot/native-shot':'shot'},assets:{'native-asset':{assetId:'remote'}}}));
  const board=await loadFile(path);
  assert.equal(board.groups.length,1);assert.deepEqual(board.groups[0].inputs,['shot']);
  assert.deepEqual(board.cards[0].xy,[220,348]);
  assert.equal(board.cards[0].local_shot,'native-shot');
  assert.equal(board.cards[0].local_asset,'native-asset');
  await writeFile(path,JSON.stringify(board));
  assert.deepEqual(await loadFile(path),JSON.parse(JSON.stringify(board)));
});

test('live read paginates text and preserves cached group origin with provenance',async()=>{
  const outline={revision:11,scenes:[{id:'s',inputs:['card']},{id:'t'}],nodes:[{id:'card',textLength:6}]};
  const requests=[];
  const board=await loadStudio(async(name,args)=>{
    assert.equal(name,'read_canvas');requests.push(args);
    return args.section ? {revision:11,node:{id:'card',kind:'text',scene:'s',position:{x:5,y:9},text:args.offset?'def':'abc'}}:outline;
  },'board',{id:'board',groups:[{id:'s',xy:[100,40],size:[400,500]}]});
  assert.deepEqual(board.cards[0].xy,[105,49]);assert.equal(board.cards[0].text,'abcdef');
  assert.deepEqual(board.groups[0].inputs,['card']);
  assert.match(board.source,/cached geometry for 1 groups; estimated geometry for 1 groups/);
  assert.deepEqual(requests.map(r=>r.offset),[undefined,undefined,3,undefined]);
});

test('rejects torn live snapshots',async()=>{
  let revision=1;
  await assert.rejects(loadStudio(async()=>({revision:revision++,scenes:[],nodes:[]}),'b'),/revision changed/);
});
