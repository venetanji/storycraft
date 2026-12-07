import test from 'node:test';
import assert from 'node:assert/strict';
import {mkdtemp,readFile,rm} from 'node:fs/promises';
import {join} from 'node:path';
import {tmpdir} from 'node:os';
import {savePreview,saveOriginal,mediaDiagnostic,downloadStudioMedia} from './canvas-output-media.mjs';

import {studioAuthorizationUrl} from './studio-canvas-client.mjs';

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

test('a completed download reuses its verified cache without contacting Studio', async t => {
  const root = await folder(t);
  const call = async (name, args) => name === 'get_asset'
    ? {id: assetId, kind: 'image', download: {downloadId: args.downloadId, receipt: 'a'.repeat(43), bytes: 3, url: 'https://example.test/temp', mime: 'image/png'}}
    : {};
  const first = await saveOriginal(call, assetId, root, async () => new Response('abc'));
  const cached = await saveOriginal(() => assert.fail('Cached downloads should never call Studio'), assetId, root);
  assert.deepEqual(cached, first);
});

test('the Studio reauthorization URL requires download and the existing production scopes', () => {
  const url = new URL('https://bfl-studio.preview.bfl.ai/oauth/authorize');
  url.searchParams.set('redirect_uri', 'http://127.0.0.1:8420/callback');
  url.searchParams.set('code_challenge_method', 'S256');
  const scope = 'models:read library:read media:preview media:download generations:read generations:prepare generations:submit generations:run canvas:read canvas:write canvas:run';
  url.searchParams.set('scope', scope);
  assert.equal(studioAuthorizationUrl(url.href), url.href);
  url.searchParams.set('scope', scope.replace('media:download ', ''));
  assert.throws(() => studioAuthorizationUrl(url.href), /scope/);
  url.searchParams.set('scope', scope);
  url.hostname = 'example.test';
  assert.throws(() => studioAuthorizationUrl(url.href), /authorization/);
});

test('scope errors distinguish preview access from downloading originals', () => {
  const error = Error('Transport error: Insufficient scope');
  assert.match(mediaDiagnostic(error, 'original'), /download originals/);
  assert.match(mediaDiagnostic(error, 'preview'), /preview this asset/);
});

test('a fresh download reuses the saved Studio session before offering sign-in', async t => {
  const root = await folder(t);
  const attempts = [];
  const authorize = () => assert.fail('A valid saved session never opens consent');
  const connect = async (server, work, options) => {
    attempts.push(Boolean(options.authorize));
    return work(async (name, args) => name === 'get_asset'
      ? {id: assetId, kind: 'image', download: {downloadId: args.downloadId, receipt: 'a'.repeat(43), bytes: 3, url: 'https://example.test/temp', mime: 'image/png'}}
      : {});
  };
  await downloadStudioMedia({server:'klaus_canvas',assetId,dir:root,authorize,connect,fetchBytes:async()=>new Response('abc')});
  assert.deepEqual(attempts, [false]);
});

test('a scope failure opens consent once and retries the same asset and download ID', async t => {
  const root = await folder(t);
  const requests = [];
  let logins = 0;
  const authorize = () => logins++;
  const connect = async (server, work, options) => {
    options.authorize?.('consent');
    return work(async (name, args) => {
      if (name === 'confirm_download') return {};
      requests.push([args.assetId, args.downloadId]);
      if (!options.authorize) throw Error('Transport error: Insufficient scope');
      return {id: assetId, kind: 'image', download: {downloadId: args.downloadId, receipt: 'a'.repeat(43), bytes: 3, url: 'https://example.test/temp', mime: 'image/png'}};
    });
  };
  await downloadStudioMedia({server:'klaus_canvas',assetId,dir:root,authorize,connect,fetchBytes:async()=>new Response('abc')});
  assert.equal(logins, 1);
  assert.equal(requests.length, 2);
  assert.deepEqual(requests[0], requests[1]);
});

test('a transfer failure unrelated to scope keeps the saved session and never opens consent', async t => {
  const root = await folder(t);
  let attempts = 0;
  const authorize = () => assert.fail('A transport timeout never opens consent');
  const connect = async () => {
    attempts++;
    throw Error('Studio timed out');
  };
  await assert.rejects(downloadStudioMedia({server:'klaus_canvas',assetId,dir:root,authorize,connect}), /timed out/);
  assert.equal(attempts, 1);
});

test('Studio links without confirmation metadata download and cache the original', async t => {
  const root = await folder(t);
  const calls = [];
  const record = await saveOriginal(async (name, args) => {
    calls.push(name);
    return {
      id: args.assetId, kind: 'video',
      download: {url:'https://example.test/temp', mime:'video/mp4', bytes:3, transferable:true, available:true},
    };
  }, assetId, root, async () => new Response('abc'));
  assert.deepEqual(calls, ['get_asset']);
  assert.deepEqual(record, {assetId, kind:'video', file:'output.mp4', bytes:3});
  assert.equal(await readFile(join(root,record.file),'utf8'), 'abc');
  assert.deepEqual(JSON.parse(await readFile(join(root,'original.json'),'utf8')), record);
});

test('a malformed confirmation receipt still blocks the transfer', async t => {
  const root = await folder(t);
  await assert.rejects(saveOriginal(async (name, args) => ({
    id:assetId, kind:'video',
    download:{url:'https://example.test/temp', mime:'video/mp4', bytes:3, downloadId:args.downloadId, receipt:'malformed'},
  }),assetId,root,() => assert.fail('Unsafe receipt must fail before downloading')), /invalid download receipt/);
});
