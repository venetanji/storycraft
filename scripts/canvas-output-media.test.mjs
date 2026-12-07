import test from 'node:test';
import assert from 'node:assert/strict';
import {mkdtemp,readFile,rm} from 'node:fs/promises';
import {join} from 'node:path';
import {tmpdir} from 'node:os';
import {savePreview,saveOriginal} from './canvas-output-media.mjs';

const assetId='283b7fbd-7891-433d-830c-fe38b35862ee';
async function folder(t) {
  const root=await mkdtemp(join(tmpdir(),'storycraft-media-'));
  t.after(()=>rm(root,{recursive:true,force:true}));
  return root;
}
test('an inline Studio poster is tied to its asset and cached as an image',async t=>{
  const root=await folder(t);
  const picture={type:'image',mimeType:'image/png',data:'YWJj'};
  const reply={structuredContent:{id:assetId,kind:'video'},content:[picture]};
  await assert.rejects(savePreview(async()=>({...reply,structuredContent:{id:'other'}}),assetId,root),/identity/);
  const result=await savePreview(async(name,args,options)=>{
    assert.equal(name,'get_asset');assert.deepEqual(args,{assetId,preview:true});assert.equal(options.raw,true);return reply;
  },assetId,root);
  assert.equal(result.kind,'image');
  assert.equal(await readFile(join(root,result.file),'utf8'),'abc');
});
test('retry after a failed confirmation only reports the existing verified bytes',async t=>{
  const root=await folder(t);let gets=0,saves=0,confirmations=0;
  const call=async(name,args)=>{
    if(name==='get_asset'){
      gets++;return {id:assetId,kind:'audio',download:{downloadId:args.downloadId,receipt:'a'.repeat(43),bytes:3,url:'https://example.test/temp',mime:'audio/mpeg'}};
    }
    assert.equal(name,'confirm_download');assert.equal(args.bytesSaved,3);confirmations++;
    if(confirmations===1)throw Error('offline');
    return {};
  };
  const fetchBytes=async()=>{saves++;return new Response('abc');};
  await assert.rejects(saveOriginal(call,assetId,root,fetchBytes),/offline/);
  const result=await saveOriginal(call,assetId,root,fetchBytes);
  assert.equal(result.kind,'audio');assert.equal(gets,1);assert.equal(saves,1);assert.equal(confirmations,2);
});
test('a short download never receives a confirmation',async t=>{
  const root=await folder(t);
  await assert.rejects(saveOriginal(async(name,args)=>{
    assert.equal(name,'get_asset');return {id:assetId,kind:'video',download:{downloadId:args.downloadId,receipt:'a'.repeat(43),bytes:4,url:'https://example.test/temp',mime:'video/mp4'}};
  },assetId,root,async()=>new Response('abc')),/size/);
});
