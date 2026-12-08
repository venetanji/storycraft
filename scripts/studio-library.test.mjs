import assert from 'node:assert/strict';
import {createHash, randomUUID} from 'node:crypto';
import {mkdir, mkdtemp, readdir, readFile, rm, stat, symlink, writeFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import test from 'node:test';
import {libraryInspect, libraryUpload, MAX_UPLOAD_BYTES} from './studio-library.mjs';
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
  const outside = join(f.dir, 'outside.mp3');
  const shortcut = join(f.projectMedia, 'shortcut.mp3');
  await writeFile(outside, mp3());
  await symlink(outside, shortcut);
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
