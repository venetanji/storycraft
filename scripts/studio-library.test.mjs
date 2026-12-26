import assert from 'node:assert/strict';
import {createHash, randomUUID} from 'node:crypto';
import {mkdir, mkdtemp, readdir, readFile, realpath, rm, stat, symlink, writeFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import test from 'node:test';
import {libraryDownload, libraryDownloadBatch, libraryInspect, libraryUpload, libraryUploadBatch, MAX_DOWNLOAD_BYTES, MAX_UPLOAD_BYTES} from './studio-library.mjs';
import {tools} from './storycraft-mcp.mjs';

const signed = 'https://fixture.supabase.co/storage/v1/object/upload/sign/folder/guide?token=secret-token';
const headerSecret = 'secret-header-value';

function wave() {
  const bytes = Buffer.alloc(46);
  bytes.write('RIFF', 0);
  bytes.writeUInt32LE(38, 4);
  bytes.write('WAVEfmt ', 8);
  bytes.writeUInt32LE(16, 16);
  bytes.writeUInt16LE(1, 20);
  bytes.writeUInt16LE(1, 22);
  bytes.writeUInt32LE(8000, 24);
  bytes.writeUInt32LE(16000, 28);
  bytes.writeUInt16LE(2, 32);
  bytes.writeUInt16LE(16, 34);
  bytes.write('data', 36);
  bytes.writeUInt32LE(2, 40);
  return bytes;
}

function mp3() {
  const frame = Buffer.alloc(417);
  Buffer.from('fffb9000', 'hex').copy(frame);
  return Buffer.concat([Buffer.from('49443304000000000000', 'hex'), frame, frame]);
}

function facts(bytes) {
  return {bytes:bytes.length, sha256:createHash('sha256').update(bytes).digest('hex')};
}

async function fixture(t, mime = 'audio/mpeg', payload = mp3(), inAssets = false) {
  const dir = await mkdtemp(join(tmpdir(), 'storycraft-upload-'));
  t.after(() => rm(dir, {recursive:true, force:true}));
  const root = join(dir, 'native');
  const projectMedia = join(dir, 'media');
  await mkdir(join(root, 'assets'), {recursive:true});
  await mkdir(projectMedia);
  const path = join(inAssets ? join(root, 'assets') : projectMedia, 'guide');
  await writeFile(path, payload);
  const params = {project_id:'fixture-project', operation_id:randomUUID(), path, mime, ...facts(payload)};
  const receipt = join(root, 'studio-library-uploads', params.operation_id);
  const intentId = randomUUID();
  const assetId = randomUUID();
  const calls = [];
  const behavior = {
    create:async () => ({intent:{id:intentId}, upload:{uploadUrl:signed, uploadMethod:'PUT', requiredHeaders:{'x-sample':headerSecret}},
      command:'deliberately unused provider shell instructions'}),
    upload:async () => new Response(null, {status:200}),
    complete:async () => ({assetId:'asset:' + assetId}),
    get:async () => ({id:assetId, state:'ready', kind:mime.split('/')[0], bytes:payload.length}),
  };
  const deps = {
    root, projectMedia,
    local:async (method, args) => {
      assert.equal(method, 'projects.get');
      assert.deepEqual(args, {project_id:params.project_id});
      return {project:{id:params.project_id}};
    },
    withStudio:async (work, allowed) => work(async (tool, args) => {
      assert(allowed.includes(tool));
      calls.push([tool, args]);
      if (tool === 'create_upload') {
        assert.deepEqual(args, {mime, ...facts(payload)});
        assert.equal((await stat(join(receipt, 'creating.json'))).isFile(), true);
        return behavior.create();
      }
      if (tool === 'complete_upload') {
        assert.deepEqual(args, {intentId});
        assert.equal((await stat(join(receipt, 'uploaded.json'))).isFile(), true);
        return behavior.complete();
      }
      if (tool === 'get_asset') {
        assert.deepEqual(args, {assetId});
        return behavior.get();
      }
      assert.fail('Unexpected provider tool');
    }),
    fetchBytes:async (url, init) => {
      assert.equal(url, signed);
      assert.equal(init.method, 'PUT');
      assert.equal(init.redirect, 'error');
      assert.equal(init.headers.get('x-sample'), headerSecret);
      assert.equal(init.headers.get('content-type'), mime);
      assert.deepEqual(init.body, payload);
      assert.equal((await stat(join(receipt, 'transferring.json'))).isFile(), true);
      calls.push(['PUT']);
      return behavior.upload();
    },
  };
  return {dir, root, projectMedia, params, receipt, intentId, assetId, behavior, calls, deps};
}

test('typed Storycraft method accepts genuine audio MIME and exact media facts', () => {
  const tool = tools.find(item => item.name === 'storycraft_library_upload');
  assert(tool);
  assert.deepEqual(tool.inputSchema.required, ['project_id','operation_id','path','mime','bytes','sha256']);
  assert.equal(tool.inputSchema.properties.bytes.maximum, MAX_UPLOAD_BYTES);
  assert(tool.inputSchema.properties.mime.enum.includes('audio/mpeg'));
  assert(tool.inputSchema.properties.mime.enum.includes('audio/wav'));
});

for (const [mime, payload, inAssets] of [['audio/mpeg', mp3(), false], ['audio/wav', wave(), true]]) {
  test('uploads reviewed ' + mime + ' and replays completed receipt without another transfer', async t => {
    const f = await fixture(t, mime, payload, inAssets);
    const result = await libraryUpload(f.params, f.deps);
    assert.equal(result.status, 'completed');
    assert.equal(result.kind, 'audio');
    assert.equal(result.asset_id, f.assetId);
    assert.equal(result.studio_bytes, payload.length);
    assert.deepEqual(f.calls.map(([tool]) => tool), ['create_upload','PUT','complete_upload','get_asset']);
    await rm(f.params.path);
    assert.deepEqual(await libraryUpload(f.params, f.deps), result);
    assert.equal(f.calls.length, 4);
    for (const name of await readdir(f.receipt)) {
      const bytes = await readFile(join(f.receipt, name), 'utf8');
      assert.doesNotMatch(bytes, /supabase|secret-token|secret-header-value|shell instructions/);
      if (process.platform !== 'win32') assert.equal((await stat(join(f.receipt, name))).mode & 0o777, 0o600);
    }
    assert.doesNotMatch(JSON.stringify(result), /supabase|secret-token|secret-header-value|shell instructions/);
  });
}

test('rejects wrong size, SHA, MIME and an outside-target symlink locally', async t => {
  const f = await fixture(t);
  await assert.rejects(libraryUpload({...f.params, bytes:f.params.bytes + 1}, f.deps), /reviewed size/);
  await assert.rejects(libraryUpload({...f.params, sha256:'0'.repeat(64)}, f.deps), /SHA-256/);
  await assert.rejects(libraryUpload({...f.params, mime:'audio/wav'}, f.deps), /signature/);
  // Directory junctions exercise canonical containment on Windows without
  // requiring administrator privileges or Developer Mode for file symlinks.
  const outsideDir = join(f.dir, 'outside');
  await mkdir(outsideDir);
  const outside = join(outsideDir, 'outside.mp3');
  const shortcut = process.platform === 'win32'
    ? join(f.projectMedia, 'shortcut', 'outside.mp3')
    : join(f.projectMedia, 'shortcut.mp3');
  await writeFile(outside, mp3());
  if (process.platform === 'win32') {
    await symlink(outsideDir, join(f.projectMedia, 'shortcut'), 'junction');
  } else {
    await symlink(outside, shortcut);
  }
  await assert.rejects(libraryUpload({...f.params, path:shortcut}, f.deps), /canonical local file/);
  assert.equal(f.calls.length, 0);
});

test('MP4 bytes cannot satisfy a declared audio MIME', async t => {
  const video = Buffer.from('000000186674797069736f6d0000000069736f6d6d703432', 'hex');
  const f = await fixture(t, 'audio/mpeg', video);
  await assert.rejects(libraryUpload(f.params, f.deps), /signature/);
  assert.equal(f.calls.length, 0);
});

test('freezes the bytes before Studio can modify the source path', async t => {
  const f = await fixture(t);
  const originalCreate = f.behavior.create;
  f.behavior.create = async () => {
    await writeFile(f.params.path, Buffer.alloc(f.params.bytes, 9));
    return originalCreate();
  };
  const result = await libraryUpload(f.params, f.deps);
  assert.equal(result.status, 'completed');
  assert.equal(result.sha256, f.params.sha256);
});

test('an interrupted create stays held and a different request cannot reuse its UUID', async t => {
  const f = await fixture(t);
  f.behavior.create = async () => { throw Error('Closed connection after service acceptance ' + signed); };
  const held = await libraryUpload(f.params, f.deps);
  assert.equal(held.status, 'creation_unknown');
  assert.deepEqual(await libraryUpload(f.params, f.deps), held);
  await assert.rejects(libraryUpload({...f.params, mime:'audio/wav'}, f.deps), /different reviewed inputs/);
  await assert.rejects(libraryUpload({...f.params, path:join(f.projectMedia, 'other')}, f.deps), /different reviewed inputs/);
  await assert.rejects(libraryUpload({...f.params, sha256:'0'.repeat(64)}, f.deps), /different reviewed inputs/);
  assert.deepEqual(f.calls.map(([tool]) => tool), ['create_upload']);
  assert.doesNotMatch(JSON.stringify(held), /secret-token/);
});

test('rejects the narrower Studio size limit before a PUT', async t => {
  const f = await fixture(t);
  const create = f.behavior.create;
  f.behavior.create = async () => ({...(await create()), maxBytes:f.params.bytes - 1});
  const held = await libraryUpload(f.params, f.deps);
  assert.equal(held.status, 'upload_held');
  assert.equal(held.intent_id, f.intentId);
  assert.deepEqual(f.calls.map(([tool]) => tool), ['create_upload']);
});

test('holds each invalid instruction with its opaque intent and no byte transfer', async t => {
  for (const upload of [
    {method:'POST', url:signed},
    {method:'PUT', url:'https://fixture.supabase.co.evil.invalid/storage/v1/object/upload/sign/x'},
    {method:'PUT', url:'https://fixture.supabase.co/storage/v1/object/public/x'},
    {method:'PUT', url:'http://fixture.supabase.co/storage/v1/object/upload/sign/x'},
    {method:'PUT', url:signed, uploadUrl:signed},
    {method:'PUT', url:signed, headers:{host:'external.invalid'}},
    {command:'printf do-not-execute'},
  ]) {
    const f = await fixture(t);
    f.behavior.create = async () => ({intentId:f.intentId, upload});
    const held = await libraryUpload(f.params, f.deps);
    assert.equal(held.status, 'upload_held');
    assert.equal(held.intent_id, f.intentId);
    assert.deepEqual(await libraryUpload(f.params, f.deps), held);
    assert.deepEqual(f.calls.map(([tool]) => tool), ['create_upload']);
    assert.doesNotMatch(JSON.stringify(held), /do-not-execute|secret-token/);
  }
});

test('interruption in byte transfer never attempts a new upload or completion', async t => {
  const f = await fixture(t);
  f.behavior.upload = async () => { throw Error('Transient failure with ' + signed); };
  const result = await libraryUpload(f.params, f.deps);
  assert.equal(result.status, 'upload_unknown');
  assert.equal(result.intent_id, f.intentId);
  assert.deepEqual(await libraryUpload(f.params, f.deps), result);
  assert.deepEqual(f.calls.map(([tool]) => tool), ['create_upload','PUT']);
});

test('lost completion resumes only the accepted upload intent', async t => {
  const f = await fixture(t);
  const complete = f.behavior.complete;
  f.behavior.complete = async () => { throw Error('Acceptance reply lost ' + signed); };
  assert.equal((await libraryUpload(f.params, f.deps)).status, 'completion_pending');
  f.behavior.complete = complete;
  const result = await libraryUpload(f.params, f.deps);
  assert.equal(result.status, 'completed');
  assert.equal(result.asset_id, f.assetId);
  assert.deepEqual(f.calls.map(([tool]) => tool), ['create_upload','PUT','complete_upload','complete_upload','get_asset']);
});

test('checks Library metadata and repeats only verification after identity is known', async t => {
  const f = await fixture(t);
  const get = f.behavior.get;
  f.behavior.get = async () => ({id:f.assetId, kind:'video', state:'ready'});
  assert.equal((await libraryUpload(f.params, f.deps)).status, 'completion_pending');
  f.behavior.get = async () => ({...await get(), bytes:f.params.bytes + 1});
  assert.equal((await libraryUpload(f.params, f.deps)).status, 'completion_pending');
  f.behavior.get = async () => ({...await get(), state:undefined});
  assert.equal((await libraryUpload(f.params, f.deps)).status, 'completed');
  assert.deepEqual(f.calls.map(([tool]) => tool), ['create_upload','PUT','complete_upload','get_asset','get_asset','get_asset']);
});

test('concurrent same-operation calls make one create and one PUT', async t => {
  const f = await fixture(t);
  const attempts = await Promise.all([libraryUpload(f.params,f.deps), libraryUpload(f.params,f.deps)]);
  assert(attempts.some(result => result.status === 'completed'));
  assert.equal(f.calls.filter(([tool]) => tool === 'create_upload').length, 1);
  assert.equal(f.calls.filter(([tool]) => tool === 'PUT').length, 1);
  assert.equal((await libraryUpload(f.params, f.deps)).status, 'completed');
});

test('Library inspection verifies optional output membership and returns inline candidates without writes', async () => {
  const fromRequest = randomUUID(), mismatch = randomUUID(), unbound = randomUUID(), request = randomUUID();
  const data = 'c3ludGhldGlj';
  const calls = [];
  const api = {
    local:async (method, params) => {
      assert.equal(method, 'projects.get');
      assert.deepEqual(params, {project_id:'project'});
      return {project:{id:'project'}};
    },
    withStudio:async (work, scopes) => {
      assert.deepEqual(scopes, ['get_asset','get_generation']);
      return work(async (name, args, options) => {
        calls.push([name, args]);
        if (name === 'get_generation') {
          assert.deepEqual(args, {requestId:request, waitSeconds:0});
          return {requestId:request, outputIds:['asset:' + fromRequest]};
        }
        assert.equal(name, 'get_asset');
        assert([fromRequest, unbound].includes(args.assetId));
        assert.deepEqual(args, {assetId:args.assetId, preview:true});
        assert.deepEqual(options, {raw:true});
        return {structuredContent:{id:args.assetId, kind:'image', unrelatedUrl:signed},
          content:[{type:'image', mimeType:'image/png', data}, {type:'text', text:signed}]};
      });
    },
  };
  const result = await libraryInspect({project_id:'project', items:[
    {asset_id:fromRequest, request_id:request}, {asset_id:mismatch, request_id:request}, {asset_id:'asset:' + unbound},
  ]}, api);
  assert.equal(calls.filter(([name]) => name === 'get_generation').length, 1);
  assert.equal(calls.filter(([name]) => name === 'get_asset').length, 2);
  assert(result.results.every(item => item.provenance === 'unbound_library_candidate'));
  assert.equal(result.results[0].request_output_verified, true);
  assert.match(result.results[1].error, /not verified/);
  assert.equal(result.results[2].request_output_verified, undefined);
  assert.equal(result.preview_content.filter(item => item.type === 'image').length, 2);
  assert.doesNotMatch(JSON.stringify(result), /supabase|secret-token/);
});

test('Library previews share one connection with at most four active reads', async () => {
  let active = 0, maximum = 0, connections = 0;
  const items = Array.from({length:8}, () => ({asset_id:randomUUID()}));
  const deps = {
    local:async () => ({project:{id:'project'}}),
    withStudio:async (work, scopes) => {
      assert.deepEqual(scopes, ['get_asset']);
      connections++;
      return work(async (tool, args) => {
        assert.equal(tool, 'get_asset');
        maximum = Math.max(maximum, ++active);
        await new Promise(resolve => setImmediate(resolve));
        active--;
        return {content:[{type:'text',text:JSON.stringify({id:args.assetId, kind:'audio', state:'ready'})}]};
      });
    },
  };
  const response = await libraryInspect({project_id:'project', items}, deps);
  assert.equal(connections, 1);
  assert.equal(maximum, 4);
  assert.equal(response.preview_content.length, 0);
  assert.equal(response.results.length, 8);
  assert(response.results.every(item => item.kind === 'audio' && item.inline_images === 0));
  await assert.rejects(libraryInspect({project_id:'wrong', items}, deps), /existing Storycraft project/);
  await assert.rejects(libraryInspect({project_id:'project', items:[...items, {asset_id:randomUUID()}]}, deps), /1-8/);
  assert.equal(connections, 1);
});

test('Library inspection preserves bounded media facts when Studio returns no video poster', async () => {
  const asset_id = randomUUID();
  const deps = {
    local:async () => ({project:{id:'project'}}),
    withStudio:async work => work(async (name, args) => {
      assert.equal(name, 'get_asset');
      assert.deepEqual(args, {assetId:asset_id, preview:true});
      return {structuredContent:{id:asset_id, kind:'video', state:'ready', width:3840, height:2160,
        durationMs:8000,durationSeconds:999,mediaUrl:signed,
        download:{bytes:32000,mime:'video/mp4',url:signed}, origin:'private metadata'}, content:[]};
    }),
  };
  const response = await libraryInspect({project_id:'project',items:[{asset_id}]}, deps);
  assert.deepEqual(response.results[0], {asset_id, provenance:'unbound_library_candidate', kind:'video',
    state:'ready', inline_images:0, width:3840,height:2160,duration_ms:8000,bytes:32000,mime:'video/mp4',poster:'unavailable'});
  assert.deepEqual(response.preview_content,[]);
  assert.doesNotMatch(JSON.stringify(response), /secret|supabase|private metadata/);
  deps.withStudio = async work => work(async () => ({
    structuredContent:{id:asset_id,kind:'video',width:999999,height:'2160',durationMs:Infinity,bytes:-1,mime:'image/png'},
    content:[{type:'image',mimeType:'image/png',data:'YWJj'}],
  }));
  const withPoster = await libraryInspect({project_id:'project',items:[{asset_id}]}, deps);
  assert.deepEqual(withPoster.results[0], {asset_id, provenance:'unbound_library_candidate', kind:'video',
    state:'ready', inline_images:1});
});

async function downloadFixture(t) {
  const dir = await mkdtemp(join(tmpdir(), 'storycraft-download-'));
  t.after(() => rm(dir, {recursive:true, force:true}));
  const root = await realpath(dir);
  const assetId = randomUUID();
  const params = {project_id:'project', asset_id:assetId, max_bytes:20};
  const cache = join(root, 'canvas-media', 'studio', assetId);
  const calls = [];
  const payload = 'abc';
  const behavior = {
    get:async args => ({id:assetId, kind:'audio', download:{
      url:signed, mime:'audio/mpeg', bytes:payload.length, receipt:'a'.repeat(43), downloadId:args.downloadId,
    }}),
    transfer:async () => new Response(payload),
    confirm:async () => ({}),
  };
  const deps = {
    root, server:'studio',
    local:async (name, args) => {
      assert.equal(name, 'projects.get');
      assert.deepEqual(args, {project_id:'project'});
      return {project:{id:'project'}};
    },
    withStudio:async (work, scopes) => {
      assert.deepEqual(scopes, ['get_asset','confirm_download']);
      return work(async (name,args) => {
        calls.push([name,args]);
        if (name === 'get_asset') {
          assert.equal(args.assetId, assetId);
          assert.equal(args.transferableDownload, true);
          return behavior.get(args);
        }
        assert.equal(name, 'confirm_download');
        assert.equal(args.assetId, assetId);
        assert.equal(args.bytesSaved, payload.length);
        return behavior.confirm();
      });
    },
    fetchBytes:async url => {
      assert.equal(url, signed);
      calls.push(['GET']);
      return behavior.transfer();
    },
  };
  return {params, cache, calls, behavior, deps, payload};
}

test('Library download authenticates only the selected original and verifies a repeated cache read', async t => {
  const f = await downloadFixture(t);
  const result = await libraryDownload(f.params, f.deps);
  assert.deepEqual(result, {
    project_id:f.params.project_id, asset_id:f.params.asset_id,
    path:join(f.cache,'output.mp3'), kind:'audio', ...facts(Buffer.from(f.payload)),
  });
  assert.equal(await readFile(result.path, 'utf8'), f.payload);
  assert.deepEqual(await libraryDownload({...f.params, asset_id:'asset:'+f.params.asset_id}, f.deps), result);
  await assert.rejects(libraryDownload({...f.params, max_bytes:2}, f.deps), /requested byte limit/);
  assert.deepEqual(f.calls.map(([name]) => name), ['get_asset','GET','confirm_download']);
  for (const name of await readdir(f.cache)) {
    assert.doesNotMatch(await readFile(join(f.cache,name),'utf8'), /supabase|secret-token/);
  }
});

test('Library download checks explicit limits, provider identity and MIME before transfer', async t => {
  const f = await downloadFixture(t);
  await assert.rejects(libraryDownload({...f.params, max_bytes:undefined}, f.deps), /byte limit/);
  await assert.rejects(libraryDownload({...f.params, max_bytes:MAX_UPLOAD_BYTES+1}, f.deps), /byte limit/);
  const get = f.behavior.get;
  await assert.rejects(libraryDownload({...f.params,max_bytes:2}, f.deps), /exceeds the requested byte limit/);
  f.behavior.get = async args => ({...await get(args), id:randomUUID()});
  await assert.rejects(libraryDownload(f.params, f.deps), /different asset identity/);
  f.behavior.get = async args => ({...await get(args), kind:'text'});
  await assert.rejects(libraryDownload(f.params, f.deps), /unsupported media kind/);
  f.behavior.get = async args => ({...await get(args), kind:'video'});
  await assert.rejects(libraryDownload(f.params, f.deps), /unsupported media metadata/);
  assert.deepEqual(f.calls.map(([name]) => name), ['get_asset','get_asset','get_asset','get_asset']);
});

test('a truncated transfer keeps the download ID and never confirms incomplete bytes', async t => {
  const f = await downloadFixture(t);
  const transfer = f.behavior.transfer;
  f.behavior.transfer = async () => new Response('ab');
  await assert.rejects(libraryDownload(f.params, f.deps), /size differs/);
  f.behavior.transfer = transfer;
  await libraryDownload(f.params, f.deps);
  assert.deepEqual(f.calls.map(([name]) => name), ['get_asset','GET','get_asset','GET','confirm_download']);
  assert.equal(f.calls[0][1].downloadId, f.calls[2][1].downloadId);
});

test('Library download refuses same-size corruption and truncation in a completed cache', async t => {
  const f = await downloadFixture(t);
  const {path} = await libraryDownload(f.params,f.deps);
  await writeFile(path, 'def');
  await assert.rejects(libraryDownload(f.params,f.deps), /SHA-256 differs/);
  await writeFile(path, 'ab');
  await assert.rejects(libraryDownload(f.params,f.deps), /size differs/);
  assert.deepEqual(f.calls.map(([name]) => name), ['get_asset','GET','confirm_download']);
});

test('Library download verifies pending bytes before reconciling confirmation', async t => {
  const f = await downloadFixture(t);
  const confirm = f.behavior.confirm;
  f.behavior.confirm = async () => { throw Error('Interrupted confirmation at '+signed); };
  await assert.rejects(libraryDownload(f.params,f.deps),
    {message:'Studio could not confirm the saved download. Retry the same asset to reconcile its receipt.'});
  const pending = join(f.cache,'pending.json');
  const original = join(f.cache,'output.mp3');
  const held = JSON.parse(await readFile(pending,'utf8'));
  assert.equal(held.sha256,facts(Buffer.from(f.payload)).sha256);
  assert.doesNotMatch(JSON.stringify(held), /secret-token|supabase/);
  await writeFile(original, 'def');
  await assert.rejects(libraryDownload(f.params,f.deps), /SHA-256 differs/);
  await writeFile(original, f.payload);
  f.behavior.confirm = confirm;
  const result = await libraryDownload(f.params,f.deps);
  assert.equal(result.sha256, held.sha256);
  assert.deepEqual(f.calls.map(([name]) => name), ['get_asset','GET','confirm_download','confirm_download']);
});

test('Library download verifies and upgrades the existing desktop cache without transfer', async t => {
  const f = await downloadFixture(t);
  await mkdir(f.cache,{recursive:true});
  await writeFile(join(f.cache,'output.mp3'),f.payload);
  const original = join(f.cache,'original.json');
  await writeFile(original, JSON.stringify({assetId:f.params.asset_id, file:'output.mp3', bytes:3, kind:'audio'}));
  const result = await libraryDownload(f.params,f.deps);
  assert.equal(result.sha256, facts(Buffer.from(f.payload)).sha256);
  assert.equal(JSON.parse(await readFile(original,'utf8')).sha256,result.sha256);
  assert.equal(f.calls.length, 0);
});

test('Library download refuses a symlink out of the standard cache', async t => {
  const f = await downloadFixture(t);
  const outside = join(f.deps.root,'elsewhere');
  await mkdir(outside);
  await symlink(outside,join(f.deps.root,'canvas-media'),process.platform === 'win32' ? 'junction' : 'dir');
  await assert.rejects(libraryDownload(f.params,f.deps), /cache must resolve inside/);
  assert.deepEqual(await readdir(outside), []);
  assert.equal(f.calls.length, 0);
});

test('Library download reports safe scope, auth, permission, temporary and response failures', async t => {
  const f = await downloadFixture(t);
  const privateDetail = ' https://private.invalid/?signed=token Authorization: Bearer secret-header-value';
  for (const [error, message] of [
    [Error('Insufficient scope'+privateDetail), 'The configured Studio connection lacks the media:download scope for Library originals.'],
    [Object.assign(Error(privateDetail), {status:401}), 'Studio did not authorize this download for the configured connection.'],
    [Error('403 Forbidden'+privateDetail), 'Studio denied access to this Library original.'],
    [Object.assign(Error(privateDetail), {code:'ECONNRESET'}), 'Studio could not serve this download temporarily. Retry the same asset after a pause.'],
    [new SyntaxError(privateDetail), 'Studio returned an unreadable download response.'],
    [Error(privateDetail), 'Studio could not provide this Library original.'],
  ]) {
    f.behavior.get = async () => { throw error; };
    await assert.rejects(libraryDownload(f.params,f.deps), {message});
  }
  assert(f.calls.every(([name]) => name === 'get_asset'));
  assert.deepEqual(await readdir(f.cache), ['download-id']);
});

async function downloadBatchFixture(t, count) {
  const root = await mkdtemp(join(tmpdir(), 'storycraft-download-batch-'));
  t.after(() => rm(root, {recursive:true, force:true}));
  const server = 'studio';
  const cache = join(root, 'canvas-media', server);
  const rows = Array.from({length:count}, (_, index) => {
    const asset_id = randomUUID();
    const [kind, mime] = [['image','image/png'],['video','video/mp4'],['audio','audio/mpeg']][index % 3];
    const payload = Buffer.from('fixture-media-' + index);
    return {index, asset_id, kind, mime, payload, dir:join(cache, asset_id),
      url:'https://fixture.invalid/' + asset_id + '?token=signed-fixture'};
  });
  const params = {project_id:'project', items:rows.map(({asset_id}) => ({asset_id, max_bytes:64}))};
  const calls = [];
  const connections = [];
  const active = new Set();
  let localReads = 0, peak = 0;
  const behavior = {
    get:async (row, args) => ({id:row.asset_id, kind:row.kind, download:{
      url:row.url, mime:row.mime, bytes:row.payload.length, receipt:'a'.repeat(43), downloadId:args.downloadId,
    }}),
    transfer:async row => new Response(row.payload),
    confirm:async () => ({}),
  };
  const deps = {
    root, server,
    local:async (name, args) => {
      localReads++;
      assert.equal(name, 'projects.get');
      assert.deepEqual(args, {project_id:params.project_id});
      return {project:{id:params.project_id}};
    },
    withStudio:async (work, scope) => {
      connections.push(scope);
      assert.deepEqual(scope, ['get_asset','confirm_download']);
      return work(async (name, args) => {
        const row = rows.find(row => row.asset_id === args.assetId);
        assert(row);
        calls.push([name,row.index,args]);
        if (name === 'get_asset') {
          assert.equal(args.transferableDownload, true);
          assert.equal(await readFile(join(row.dir,'download-id'),'utf8'), args.downloadId);
          active.add(row.index);
          peak = Math.max(peak, active.size);
          return behavior.get(row,args);
        }
        assert.equal(name, 'confirm_download');
        assert.equal(args.bytesSaved, row.payload.length);
        try { return await behavior.confirm(row,args); }
        finally { active.delete(row.index); }
      });
    },
    fetchBytes:async (url, options) => {
      const row = rows.find(row => row.url === url);
      assert(row, 'Only the exact transferable original URL may be used.');
      assert.equal(options.redirect, 'error');
      calls.push(['GET',row.index]);
      return behavior.transfer(row);
    },
  };
  return {params, rows, deps, behavior, calls, connections, cache,
    get peak(){return peak;}, get localReads(){return localReads;}};
}

for (const [concurrency, expected] of [[undefined,2],[4,4]]) {
  test('Library download batch shares one connection with ' + expected + ' concurrent exact originals', async t => {
    const f = await downloadBatchFixture(t, 8);
    const initialStarted = Promise.withResolvers(), laterStarted = Promise.withResolvers();
    const confirmed = [];
    let starts = 0;
    const get = f.behavior.get;
    f.behavior.get = async (row, args) => {
      if (row.index < expected) {
        if (++starts === expected) initialStarted.resolve();
        await initialStarted.promise;
      }
      if (row.index === expected) laterStarted.resolve();
      return get(row,args);
    };
    f.behavior.confirm = async ({index}) => {
      if (index === 0) await laterStarted.promise;
      confirmed.push(index);
      return {};
    };
    const params = {...f.params, concurrency};
    const downloaded = await libraryDownloadBatch(params, f.deps);
    assert.equal(f.connections.length, 1);
    assert.equal(f.localReads, 1);
    assert.equal(f.peak, expected);
    assert.deepEqual(downloaded.results.map(row => row.asset_id), f.rows.map(row => row.asset_id));
    for (const [index, result] of downloaded.results.entries()) {
      const row = f.rows[index];
      assert.equal(result.status, 'completed');
      assert.equal(result.kind, row.kind);
      assert.equal(result.path, await realpath(result.path));
      assert.equal(result.bytes, row.payload.length);
      assert.equal(result.sha256, facts(row.payload).sha256);
      assert.deepEqual(await readFile(result.path), row.payload);
      const [get, transfer, confirm] = f.calls.filter(([, item]) => item === index);
      assert.deepEqual([get[0],transfer[0],confirm[0]], ['get_asset','GET','confirm_download']);
      assert.equal(get[2].downloadId, confirm[2].downloadId);
    }
    assert.notEqual(confirmed[0], 0);
    assert.equal(f.calls.length, 24);
    assert.deepEqual(await libraryDownloadBatch(params, f.deps), downloaded);
    assert.equal(f.connections.length, 1);
    assert.equal(f.calls.length, 24);
    const first = downloaded.results[0];
    await writeFile(first.path, Buffer.alloc(first.bytes));
    const corrupt = await libraryDownloadBatch(params, f.deps);
    assert.match(corrupt.results[0].error, /SHA-256 differs/);
    assert.deepEqual(corrupt.results.slice(1), downloaded.results.slice(1));
    assert.equal(f.connections.length, 1);
    assert.doesNotMatch(JSON.stringify(downloaded), /signed-fixture/);
  });
}

test('Library batch validates every exact ID, distinctness and byte limit before local or Studio work', async t => {
  const f = await downloadBatchFixture(t, 2);
  const [first, second] = f.params.items;
  for (const params of [
    {...f.params, project_id:''}, {...f.params, items:[]}, {...f.params, items:Array(9).fill(first)},
    {...f.params, concurrency:0}, {...f.params, concurrency:5}, {...f.params, concurrency:1.5},
    {...f.params, items:[first, {...second, asset_id:'asset:'+first.asset_id.toUpperCase()}]},
    {...f.params, items:[first, {...second, asset_id:'not-a-uuid'}]},
    {...f.params, items:[first, {...second, max_bytes:undefined}]},
    {...f.params, items:[first, {...second, max_bytes:1.5}]},
    {...f.params, items:[first, {...second, max_bytes:0}]},
    {...f.params, items:[first, {...second, max_bytes:MAX_DOWNLOAD_BYTES+1}]},
    {...f.params, items:[first, {...second, url:signed}]},
    {...f.params, auto_login:true},
  ]) await assert.rejects(libraryDownloadBatch(params, f.deps));
  assert.equal(f.localReads, 0);
  assert.equal(f.connections.length, 0);
  assert.deepEqual(await readdir(f.deps.root), []);
});

test('oversize and mismatched Studio replies fail their own items before fetching bytes', async t => {
  const f = await downloadBatchFixture(t, 4);
  f.params.items[0].max_bytes = 2;
  const get = f.behavior.get;
  f.behavior.get = async (row,args) => {
    const reply = await get(row,args);
    if (row.index === 1) reply.id = f.rows[0].asset_id;
    if (row.index === 2) reply.download.mime = 'audio-wrong/type';
    return reply;
  };
  const batch = await libraryDownloadBatch(f.params, f.deps);
  assert.deepEqual(batch.results.map(row => row.status), ['error','error','error','completed']);
  assert.match(batch.results[0].error, /exceeds the requested byte limit/);
  assert.match(batch.results[1].error, /different asset identity/);
  assert.match(batch.results[2].error, /unsupported media metadata/);
  assert.deepEqual(f.calls.filter(([name]) => name === 'GET').map(([, index]) => index), [3]);
  assert.equal(batch.dispatch_stopped, undefined);
});

for (const [stage, providerError, stop] of [
  ['get_asset', {studioSource:'tool_result',studioCode:'insufficient_scope',studioHttpStatus:403}, 'studio_permission_required'],
  ['confirm_download', {studioSource:'transport_disconnected'}, 'studio_transport_unavailable'],
]) {
  test('batch ' + stage + ' failure stops new attempts and preserves in-flight and cached originals', async t => {
    const f = await downloadBatchFixture(t, 5);
    const cached = await libraryDownload({project_id:f.params.project_id,...f.params.items[4]},f.deps);
    f.calls.length = 0;
    f.connections.length = 0;
    const otherStarted = Promise.withResolvers(), releaseOther = Promise.withResolvers();
    const get = f.behavior.get;
    const fail = async () => {
      await otherStarted.promise;
      setImmediate(() => releaseOther.resolve());
      throw Object.assign(Error(signed),providerError);
    };
    f.behavior.get = async (row,args) => {
      if (row.index === 0 && stage === 'get_asset') await fail();
      return get(row,args);
    };
    f.behavior.confirm = async ({index}) => {
      if (index === 1) {
        otherStarted.resolve();
        await releaseOther.promise;
      }
      if (index === 0 && stage === 'confirm_download') await fail();
      return {};
    };
    const partial = await libraryDownloadBatch(f.params,f.deps);
    assert.equal(f.connections.length, 1);
    assert.equal(partial.dispatch_stopped, stop);
    assert.deepEqual(partial.results.map(row => row.status), ['error','completed','not_started','not_started','completed']);
    assert.deepEqual(partial.results[4], {...cached,status:'completed'});
    assert.deepEqual((await readdir(f.cache)).sort(), [0,1,4].map(index => f.rows[index].asset_id).sort());
    assert.doesNotMatch(JSON.stringify(partial), /secret-token|supabase/);
    const firstId = f.calls.find(([name,index]) => name === 'get_asset' && index === 0)[2].downloadId;
    const before = f.calls.length;
    f.behavior.get = get;
    f.behavior.confirm = async () => ({});
    const replay = await libraryDownloadBatch(f.params,f.deps);
    assert(replay.results.every(row => row.status === 'completed'));
    const retried = f.calls.slice(before).filter(([, index]) => index === 0);
    assert.deepEqual(retried.map(([name]) => name), stage === 'get_asset'
      ? ['get_asset','GET','confirm_download'] : ['confirm_download']);
    assert.equal(retried[0][2].downloadId, firstId);
  });
}

test('signed transfer permission and interrupted bodies both stop pending downloads', async t => {
  const f = await downloadBatchFixture(t, 3);
  for (const [transfer, stop] of [
    [async () => new Response(null,{status:403}), 'studio_permission_required'],
    [async () => new Response(new ReadableStream({start(controller){controller.error(Error(signed));}})), 'studio_transport_unavailable'],
  ]) {
    f.behavior.transfer = transfer;
    f.calls.length = 0;
    const batch = await libraryDownloadBatch({...f.params,concurrency:1},f.deps);
    assert.equal(batch.dispatch_stopped, stop);
    assert.deepEqual(batch.results.map(row => row.status), ['error','not_started','not_started']);
    assert.deepEqual(f.calls.map(([name,index]) => [name,index]), [['get_asset',0],['GET',0]]);
    assert.doesNotMatch(JSON.stringify(batch), /secret-token|supabase/);
  }
});

test('an exact metadata reply without a transferable original stops the batch before transfer', async t => {
  const f = await downloadBatchFixture(t, 2);
  f.behavior.get = async row => ({id:row.asset_id, kind:row.kind});
  const batch = await libraryDownloadBatch({...f.params,concurrency:1},f.deps);
  assert.equal(batch.dispatch_stopped, 'studio_permission_required');
  assert.deepEqual(batch.results.map(row => row.status), ['error','not_started']);
  assert.deepEqual(f.calls.map(([name,index]) => [name,index]), [['get_asset',0]]);
});

test('connection permission failure returns verified cache hits and leaves pending originals unstarted', async t => {
  const f = await downloadBatchFixture(t, 2);
  const cached = await libraryDownload({project_id:f.params.project_id,...f.params.items[1]},f.deps);
  f.deps.withStudio = async () => { throw Object.assign(Error(signed),{studioHttpStatus:401}); };
  const batch = await libraryDownloadBatch(f.params,f.deps);
  assert.equal(batch.dispatch_stopped, 'studio_permission_required');
  assert.match(batch.dispatch_error, /did not authorize/);
  assert.deepEqual(batch.results,[{asset_id:f.rows[0].asset_id,status:'not_started'}, {...cached,status:'completed'}]);
  assert.deepEqual(await readdir(f.cache), [cached.asset_id]);
});

test('overlapping single and batch downloads share a completed cache entry', async t => {
  const f = await downloadBatchFixture(t, 1);
  const started = Promise.withResolvers(), proceed = Promise.withResolvers(), batchConnected = Promise.withResolvers();
  f.behavior.confirm = async () => {
    started.resolve();
    await proceed.promise;
    return {};
  };
  const first = libraryDownload({project_id:f.params.project_id,...f.params.items[0]},f.deps);
  await started.promise;
  const withStudio = f.deps.withStudio;
  f.deps.withStudio = (work, scope) => withStudio(call => {
    batchConnected.resolve();
    return work(call);
  }, scope);
  const batch = libraryDownloadBatch(f.params,f.deps);
  await batchConnected.promise;
  proceed.resolve();
  assert.deepEqual((await batch).results,[{...await first,status:'completed'}]);
  assert.deepEqual(f.calls.map(([name]) => name), ['get_asset','GET','confirm_download']);
});

async function uploadBatchFixture(t, count) {
  const root = await mkdtemp(join(tmpdir(), 'storycraft-upload-batch-'));
  t.after(() => rm(root, {recursive:true, force:true}));
  const assets = join(root, 'assets');
  await mkdir(assets);
  const rows = await Promise.all(Array.from({length:count}, async (_,index) => {
    const path = join(assets, `guide-${index}.mp3`);
    const payload = mp3();
    payload[payload.length-1] = index;
    await writeFile(path, payload);
    return {index,payload,intent:randomUUID(),assetId:randomUUID(),
      input:{path,operation_id:randomUUID(),mime:'audio/mpeg',...facts(payload)}};
  }));
  const params = {project_id:'project',items:rows.map(row=>row.input)};
  const calls = [];
  let connections = 0, active = 0, peak = 0;
  const behavior = {
    create:async () => {await new Promise(resolve=>setTimeout(resolve,5));},
    complete:async () => {},
  };
  const deps = {
    root,
    local:async (method,args) => {
      assert.equal(method,'projects.get');
      return {project:{id:args.project_id}};
    },
    withStudio:async (work,scope) => {
      connections++;
      assert.deepEqual(scope,['create_upload','complete_upload','get_asset']);
      return work(async (name,args) => {
        const row = rows.find(row=>args.sha256===row.input.sha256 || args.intentId===row.intent || args.assetId===row.assetId);
        assert(row);
        calls.push([name,row.index]);
        if (name==='create_upload') {
          const dir=join(root,'studio-library-uploads',row.input.operation_id);
          assert.equal((await stat(join(dir,'creating.json'))).isFile(),true);
          active++;
          peak=Math.max(peak,active);
          try {await behavior.create(row);}
          finally {active--;}
          return {intentId:row.intent, upload:{url:signed,method:'PUT'}};
        }
        if (name==='complete_upload') {
          await behavior.complete(row);
          return {assetId:row.assetId};
        }
        assert.equal(name,'get_asset');
        return {id:row.assetId,kind:'audio',bytes:row.input.bytes,state:'ready'};
      });
    },
    fetchBytes:async (url, options) => {
      assert.equal(url,signed);
      const row=rows.find(row=>row.payload.equals(options.body));
      assert(row);
      calls.push(['PUT',row.index]);
      return new Response(null,{status:200});
    },
  };
  return {params,rows,deps,calls,behavior,get connections(){return connections;},get peak(){return peak;}};
}

test('one typed Library upload batch shares a Studio connection and replays saved receipts locally', async t => {
  const tool=tools.find(item=>item.name==='storycraft_library_upload_batch');
  assert.equal(tool.inputSchema.properties.items.maxItems,8);
  assert.equal(tool.inputSchema.properties.concurrency.default,2);
  assert.equal(tool.inputSchema.properties.concurrency.maximum,4);
  assert.equal(tool.inputSchema.properties.items.items.additionalProperties,false);
  const f=await uploadBatchFixture(t,5);
  const first=await libraryUploadBatch(f.params,f.deps);
  assert.equal(f.connections,1);
  assert.equal(f.peak,2);
  assert.deepEqual(first.results.map(row=>row.asset_id),f.rows.map(row=>row.assetId));
  assert(first.results.every(row=>row.status==='completed'&&row.kind==='audio'));
  for (const item of f.params.items) await rm(item.path);
  assert.deepEqual(await libraryUploadBatch(f.params,f.deps),first);
  assert.equal(f.connections,1);
  assert.equal(f.calls.filter(([name])=>name==='PUT').length,5);
  assert.doesNotMatch(JSON.stringify(first),/supabase|secret-token/);
});

test('validation rejects foreign or duplicate operations and file drift before starting any transfer', async t => {
  const f=await uploadBatchFixture(t,2);
  const [first,second]=f.params.items;
  for(const params of [
    {...f.params,concurrency:5},
    {...f.params,items:Array(9).fill(first)},
    {...f.params,items:[first,{...second,project_id:'foreign'}]},
    {...f.params,items:[first,{...second,operation_id:first.operation_id.toUpperCase()}]},
    {...f.params,items:[first,{...second,bytes:MAX_UPLOAD_BYTES+1}]},
  ]) await assert.rejects(libraryUploadBatch(params,f.deps));
  for(const bad of [{bytes:second.bytes+1},{sha256:'0'.repeat(64)}]) {
    const result=await libraryUploadBatch({...f.params,items:[first,{...second,...bad}]},f.deps);
    assert.deepEqual(result.results.map(row=>row.status),['not_started','error']);
    assert.match(result.results[1].error,/reviewed size|SHA-256/);
  }
  assert.equal(f.connections,0);
  assert.equal(f.calls.length,0);
  assert.deepEqual(await readdir(f.deps.root),['assets']);
  await libraryUploadBatch(f.params,f.deps);
  await assert.rejects(libraryUploadBatch({...f.params,project_id:'foreign'},f.deps),/different reviewed inputs/);
  assert.equal(f.connections,1);
});

test('a transport failure holds its intent, lets in-flight operations finish and leaves pending items untouched', async t => {
  const f=await uploadBatchFixture(t,4);
  let started;
  const otherStarted=new Promise(resolve=>{started=resolve;});
  f.behavior.create=async ({index})=>{
    if (index===0) {
      await otherStarted;
      throw Object.assign(Error(signed),{studioSource:'transport_disconnected'});
    }
    if (index===1) started();
  };
  const result=await libraryUploadBatch(f.params,f.deps);
  assert.equal(f.connections,1);
  assert.equal(result.dispatch_stopped,'studio_transport_unavailable');
  assert.deepEqual(result.results.map(row=>row.status),['held','completed','not_started','not_started']);
  assert.equal(result.results[0].upload_stage,'creation_unknown');
  assert.equal(result.results[0].transport_failure_at,'create_upload');
  assert.deepEqual(result.results[0].studio_failure,{phase:'create_upload',source:'transport_disconnected'});
  assert.doesNotMatch(JSON.stringify(result),/supabase|secret-token/);
  const receipts=await readdir(join(f.deps.root,'studio-library-uploads'));
  assert.deepEqual(receipts.sort(),f.params.items.slice(0,2).map(row=>row.operation_id).sort());
  const replay=await libraryUploadBatch(f.params,f.deps);
  assert.deepEqual(replay.results.map(row=>row.status),['held','completed','completed','completed']);
  assert.deepEqual(f.calls.filter(([name])=>name==='create_upload').map(([,index])=>index).sort(),[0,1,2,3]);
});

test('a batch whose Studio transport never connects leaves all new intents unstarted', async t => {
  const f=await uploadBatchFixture(t,2);
  f.deps.withStudio=async ()=>{throw Error(signed);};
  const result=await libraryUploadBatch(f.params,f.deps);
  assert.equal(result.dispatch_stopped,'studio_transport_unavailable');
  assert(result.results.every(row=>row.status==='not_started'));
  assert.deepEqual(await readdir(f.deps.root),['assets']);
  assert.doesNotMatch(JSON.stringify(result),/supabase|secret-token/);
});

test('an item changed after preflight fails its own freeze while another item can complete', async t => {
  const f=await uploadBatchFixture(t,2);
  const connect=f.deps.withStudio;
  f.deps.withStudio=async (work,scope)=>{
    const updated=Buffer.from(f.rows[0].payload);
    updated[updated.length-1]=9;
    await writeFile(f.params.items[0].path, updated);
    return connect(work,scope);
  };
  const result=await libraryUploadBatch(f.params,f.deps);
  assert.deepEqual(result.results.map(row=>row.status),['error','completed']);
  assert.match(result.results[0].error,/SHA-256/);
  assert(f.calls.every(([,index])=>index===1));
  assert.deepEqual(await readdir(join(f.deps.root,'studio-library-uploads')),[f.params.items[1].operation_id]);
});

test('completion recovery shares one connection and uses the original upload receipt', async t => {
  const f=await uploadBatchFixture(t,2);
  f.behavior.complete=async ({index})=>{if(index===0)throw Error('completion reply unavailable');};
  const result=await libraryUploadBatch(f.params,f.deps);
  assert.deepEqual(result.results.map(row=>row.status),['held','completed']);
  assert.equal(result.results[0].upload_stage,'completion_pending');
  f.behavior.complete=async ()=>{};
  const replay=await libraryUploadBatch(f.params,f.deps);
  assert.deepEqual(replay.results.map(row=>row.status),['completed','completed']);
  assert.equal(f.connections,2);
  assert.deepEqual(f.calls.filter(([name])=>name==='PUT').map(([,index])=>index).sort(),[0,1]);
  assert.equal(f.calls.filter(([name,index])=>name==='complete_upload'&&index===0).length,2);
});
