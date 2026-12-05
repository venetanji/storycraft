import test from 'node:test';
import assert from 'node:assert/strict';
import {mkdtempSync,mkdirSync,writeFileSync,symlinkSync,rmSync} from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {materializeMedia} from './media-inputs.mjs';

test('reference materialization preserves image order and verifies an extracted-frame digest',()=> {
  const root=mkdtempSync(path.join(os.tmpdir(),'storycraft-media-'));mkdirSync(path.join(root,'assets'));
  try {
    const a=path.join(root,'assets','a.png'),b=path.join(root,'assets','b.jpg');
    writeFileSync(a,Buffer.from('89504e470d0a1a0a0000000d49484452','hex'));writeFileSync(b,Buffer.from('ffd8ffe000104a464946','hex'));
    const result=materializeMedia({root,media_refs:[{asset_id:'a',name:'klaus',path:a},{asset_id:'b',name:'tavern',path:b}],first_frame:{asset_id:'a',path:a}});
    assert.deepEqual(result.request.reference_inputs.map(r=>r.name),['klaus','tavern']);
    assert.ok(result.request.first_frame_data.startsWith('data:image/png;base64,'));
    assert.deepEqual(result.manifest.references.map(r=>r.asset_id),['a','b']);
    assert.equal(result.manifest.first_frame.sha256,result.manifest.references[0].sha256);
    assert.throws(()=>materializeMedia({root,first_frame:{path:a,sha256:'0'.repeat(64)}}),/changed/i);
  } finally {rmSync(root,{recursive:true,force:true});}
});
test('project media cannot read paths outside its assets directory or non-image files',()=> {
  const root=mkdtempSync(path.join(os.tmpdir(),'storycraft-media-'));mkdirSync(path.join(root,'assets'));
  try {
    const outside=path.join(root,'outside.png'),inside=path.join(root,'assets','secret.png');
    writeFileSync(outside,Buffer.from('89504e470d0a1a0a','hex'));writeFileSync(inside,'private text');
    symlinkSync(outside,path.join(root,'assets','linked.png'));
    for(const candidate of [outside,inside,path.join(root,'assets','linked.png')])assert.throws(()=>materializeMedia({root,media_refs:[{path:candidate,name:'ref'}]}));
  } finally {rmSync(root,{recursive:true,force:true});}
});
test('combined inline image request respects the provider request byte limit',()=> {
  const root=mkdtempSync(path.join(os.tmpdir(),'storycraft-media-'));mkdirSync(path.join(root,'assets'));
  try {
    const image=path.join(root,'assets','a.png');
    writeFileSync(image,Buffer.concat([Buffer.from('89504e470d0a1a0a','hex'),Buffer.alloc(512)]));
    assert.throws(()=>materializeMedia({root,prompt:'test',media_refs:[{path:image,name:'one'},{path:image,name:'two'}]},{requestBytes:1000}),/request.*limit/i);
    assert.throws(()=>materializeMedia({root,kind:'Video',model:'flux-3-video',seconds:5,first_frame:{path:image},timed_keyframes:[{seconds:1.5,image:{path:image}}]},{requestBytes:1000}),/request.*limit/i);
  } finally {rmSync(root,{recursive:true,force:true});}
});

test('derived source and lineage fields cannot bypass local image materialization',()=>{
  const root=mkdtempSync(path.join(os.tmpdir(),'storycraft-media-'));
  mkdirSync(path.join(root,'assets'));
  try {
    for(const forged of [{reference_inputs:[{source:'asset:unreviewed'}]},{first_frame_data:'data:image/png;base64,'+Buffer.from('synthetic-test').toString('base64')},{element_uses:[{elementId:'unreviewed'}]},{timed_keyframe_inputs:[{seconds:1.5,source:'asset:unreviewed'}]}]) {
      assert.throws(()=>materializeMedia({root,prompt:'A clear sky',...forged}),/derived|reviewed local/i);
    }
  }finally{rmSync(root,{recursive:true,force:true});}
});

test('timed keyframes preserve ordered image bytes and per-frame provenance beside the zero-time alias',()=>{
  const root=mkdtempSync(path.join(os.tmpdir(),'storycraft-media-'));mkdirSync(path.join(root,'assets'));
  try {
    const a={asset_id:'first',name:'outgoing-frame',role:'first-frame',path:path.join(root,'assets','a.png')},b={asset_id:'girl',name:'girl-coverage',role:'timed-keyframe',path:path.join(root,'assets','b.jpg')};
    writeFileSync(a.path,Buffer.from('89504e470d0a1a0a0000000d49484452','hex'));writeFileSync(b.path,Buffer.from('ffd8ffe000104a464946','hex'));
    const request={root,kind:'Video',model:'flux-3-video',seconds:5,first_frame:a,timed_keyframes:[{seconds:1.5,image:b},{seconds:3,image:a}]};
    const result=materializeMedia(request);
    assert.deepEqual(result.request.timed_keyframe_inputs.map(frame=>frame.seconds),[1.5,3]);assert.ok(result.request.timed_keyframe_inputs[0].source.startsWith('data:image/jpeg;base64,'));assert.equal(result.request.timed_keyframe_inputs[1].source,result.request.first_frame_data);assert.equal(result.request.timed_keyframes,undefined);
    assert.deepEqual(result.manifest.timed_keyframes.map(frame=>[frame.seconds,frame.image.asset_id,frame.image.role]),[[1.5,'girl','timed-keyframe'],[3,'first','first-frame']]);assert.equal(result.manifest.timed_keyframes[1].image.sha256,result.manifest.first_frame.sha256);
    b.sha256=result.manifest.timed_keyframes[0].image.sha256;writeFileSync(b.path,Buffer.from('ffd8ffe000104a46494601','hex'));assert.throws(()=>materializeMedia(request),/changed/i);
    const outside=path.join(root,'outside.png');writeFileSync(outside,Buffer.from('89504e470d0a1a0a','hex'));assert.throws(()=>materializeMedia({...request,timed_keyframes:[{seconds:1.5,image:{...b,path:outside,sha256:undefined}}]}),/assets directory/i);
  } finally {rmSync(root,{recursive:true,force:true});}
});
test('invalid timed frame sets fail before reading or syncing image bytes',()=>{
  const root=mkdtempSync(path.join(os.tmpdir(),'storycraft-media-'));mkdirSync(path.join(root,'assets'));
  try {
    const image={asset_id:'a',path:path.join(root,'assets','a.png')};writeFileSync(image.path,Buffer.from('89504e470d0a1a0a','hex'));
    const base={root,kind:'Video',model:'flux-3-video',seconds:5,first_frame:image,timed_keyframes:[{seconds:1.5,image}]};
    const bad=[{first_frame:null},{kind:'Image'},{model:'flux-3-omni'},{media_refs:[{...image,name:'named'}]},{timed_keyframes:{}},...[-1,0,NaN,Infinity,'1.5',6].map(seconds=>({timed_keyframes:[{seconds,image}]})),{timed_keyframes:[{seconds:2,image},{seconds:1,image}]},{timed_keyframes:[{seconds:1,image},{seconds:1,image}]},{timed_keyframes:Array.from({length:10},(_,i)=>({seconds:(i+1)/2,image}))}];
    for(const delta of bad)assert.throws(()=>materializeMedia({...base,...delta}),/timed|keyframe|first|video|named/i);
  } finally {rmSync(root,{recursive:true,force:true});}
});
