import {constants} from 'node:fs';
import {link, mkdir, open, readFile, realpath, stat, unlink} from 'node:fs/promises';
import {createHash, randomUUID} from 'node:crypto';
import {isAbsolute, join, relative, sep} from 'node:path';
import {concurrent} from './studio-batch.mjs';
import {savedOriginal, saveOriginal} from './canvas-output-media.mjs';

export const MAX_UPLOAD_BYTES = 512 * 1024 * 1024;
export const MAX_DOWNLOAD_BYTES = 512 * 1024 * 1024;
const mediaKinds = {
  'audio/mpeg':'audio', 'audio/wav':'audio', 'video/mp4':'video',
  'image/png':'image', 'image/jpeg':'image', 'image/webp':'image', 'image/gif':'image',
};
export const uploadMimes = Object.keys(mediaKinds);
const uuid = /^[a-f\d]{8}(?:-[a-f\d]{4}){3}-[a-f\d]{12}$/i;
const uploadPrefix = '/storage/v1/object/upload/sign/';
const replayMismatch = 'This upload operation ID belongs to different reviewed inputs.';
const uploadTools = ['create_upload', 'complete_upload', 'get_asset'];
const downloadTools = ['get_asset', 'confirm_download'];
const downloadPermission = 'studio_permission_required';
const downloadUnavailable = 'studio_transport_unavailable';
const activeDownloads = new Map();

function check(condition, message) {
  if (!condition) throw Error(message);
}

function mediaSignature(bytes, mime) {
  const label = (from, to) => bytes.toString('latin1', from, to);
  switch (mime) {
    case 'image/png': return bytes.length >= 24 && bytes.subarray(0, 8).equals(Buffer.from('89504e470d0a1a0a', 'hex')) && label(12, 16) === 'IHDR';
    case 'image/jpeg': return bytes.length >= 4 && bytes.subarray(0, 3).equals(Buffer.from('ffd8ff', 'hex'));
    case 'image/gif': return bytes.length >= 13 && ['GIF87a', 'GIF89a'].includes(label(0, 6));
    case 'image/webp': return bytes.length >= 20 && label(0, 4) === 'RIFF' && label(8, 12) === 'WEBP' && ['VP8 ', 'VP8L', 'VP8X'].includes(label(12, 16));
    case 'audio/wav': return bytes.length >= 44 && label(0, 4) === 'RIFF' && label(8, 12) === 'WAVE';
    case 'audio/mpeg': {
      let start = 0;
      if (label(0, 3) === 'ID3') {
        if (bytes.length < 10 || bytes[3] < 2 || bytes[3] > 4 || bytes.subarray(6, 10).some(value => value & 128)) return false;
        start = 10 + bytes.subarray(6, 10).reduce((size, value) => size * 128 + value, 0);
        if (bytes[3] === 4 && (bytes[5] & 16)) start += 10;
      }
      if (start + 4 > bytes.length) return false;
      const [sync, flags, rate] = bytes.subarray(start, start + 3);
      return sync === 255 && (flags & 224) === 224 && (flags & 24) !== 8 && (flags & 6) === 2 &&
        (rate & 240) !== 240 && (rate & 12) !== 12;
    }
    case 'video/mp4': return bytes.length >= 16 && label(4, 8) === 'ftyp' &&
      bytes.readUInt32BE(0) >= 16 && bytes.readUInt32BE(0) <= bytes.length &&
      !['qt  ', 'M4A ', 'M4B ', 'M4P '].includes(label(8, 12));
    default: return false;
  }
}

async function verifiedBytes(input, roots) {
  const canonical = await realpath(input.path);
  const allowed = await Promise.all(roots.map(root => realpath(root).catch(error => {
    if (error.code !== 'ENOENT') throw error;
    return null;
  })));
  check(allowed.some(root => {
    if (!root) return false;
    const subpath = relative(root, canonical);
    return subpath && subpath !== '..' && !subpath.startsWith('..' + sep) && !isAbsolute(subpath);
  }), 'Use a canonical local file under this workspace assets directory or STORYCRAFT_PROJECT_MEDIA_DIR.');

  const handle = await open(canonical, constants.O_RDONLY | (constants.O_NOFOLLOW ?? 0) | (constants.O_NONBLOCK ?? 0));
  try {
    const file = await handle.stat({bigint:true});
    const canonicalNow = await realpath(canonical);
    const named = await stat(canonicalNow, {bigint:true});
    check(canonicalNow === canonical && file.ino === named.ino && file.dev === named.dev && file.isFile() &&
      file.size === BigInt(input.bytes), 'Local media must be a regular file of the reviewed size.');
    const bytes = Buffer.allocUnsafe(input.bytes);
    let offset = 0;
    while (offset < bytes.length) {
      const {bytesRead} = await handle.read(bytes, offset, bytes.length - offset, offset);
      check(bytesRead > 0, 'Local media changed while reading the reviewed bytes.');
      offset += bytesRead;
    }
    const {bytesRead} = await handle.read(Buffer.alloc(1), 0, 1, offset);
    check(bytesRead === 0 && createHash('sha256').update(bytes).digest('hex') === input.sha256,
      'Local media SHA-256 or byte count changed.');
    check(mediaSignature(bytes, input.mime), 'Local media signature does not match the reviewed MIME.');
    return bytes;
  } finally { await handle.close(); }
}

async function saved(dir, name) {
  try { return JSON.parse(await readFile(join(dir, name + '.json'), 'utf8')); }
  catch (error) { if (error.code !== 'ENOENT') throw error; return null; }
}

async function syncDirectory(path) {
  if (process.platform === 'win32') return;
  const handle = await open(path, 'r');
  try { await handle.sync(); } finally { await handle.close(); }
}

// Install an immutable, flushed step. An exclusive link selects at most one creator.
async function record(dir, step, data) {
  const temporary = join(dir, '.' + randomUUID() + '.part');
  const target = join(dir, step + '.json');
  try {
    const file = await open(temporary, 'wx', 0o600);
    try { await file.writeFile(JSON.stringify(data) + '\n'); await file.sync(); }
    finally { await file.close(); }
    try { await link(temporary, target); }
    catch (error) { if (error.code === 'EEXIST') return false; throw error; }
    await syncDirectory(dir);
    return true;
  } finally { await unlink(temporary).catch(error => { if (error.code !== 'ENOENT') throw error; }); }
}

function identifier(value, asset = false) {
  const id = typeof value === 'string' ? (asset ? value.replace(/^asset:/, '') : value) : '';
  return uuid.test(id) ? id.toLowerCase() : undefined;
}

function signedPut(data, {mime, bytes}) {
  const candidates = [];
  const scan = (record, depth) => {
    if (!record || typeof record !== 'object' || depth > 6) return;
    for (const key of ['url', 'uploadUrl', 'upload_url']) {
      if (typeof record[key] === 'string') candidates.push({
        url:record[key], method:record.method ?? record.uploadMethod,
        headers:record.headers ?? record.requiredHeaders ?? {},
      });
    }
    for (const value of Object.values(record)) scan(value, depth + 1);
  };
  scan(data, 0);
  check(candidates.length === 1 && candidates[0].method === 'PUT', 'Expected one structured PUT instruction.');
  const {url, headers} = candidates[0];
  const endpoint = new URL(url);
  check(endpoint.protocol === 'https:' && endpoint.hostname.endsWith('.supabase.co') && !endpoint.port &&
    !endpoint.username && !endpoint.password && !endpoint.hash && endpoint.pathname.startsWith(uploadPrefix) &&
    endpoint.pathname.length > uploadPrefix.length, 'Expected a qualified Studio storage URL.');
  check(headers && typeof headers === 'object' && !Array.isArray(headers) &&
    Object.values(headers).every(value => typeof value === 'string'), 'Invalid Studio storage headers.');
  const requestHeaders = new Headers(headers);
  check(!['host', 'connection', 'transfer-encoding', 'proxy-authorization'].some(key => requestHeaders.has(key)) &&
    (!requestHeaders.has('content-length') || requestHeaders.get('content-length') === String(bytes)) &&
    (!requestHeaders.has('content-type') || [mime, 'application/octet-stream'].includes(requestHeaders.get('content-type'))),
  'Studio storage headers conflict with the reviewed upload.');
  if (!requestHeaders.has('content-type')) requestHeaders.set('content-type', mime);
  return {url:endpoint.href, headers:requestHeaders};
}

function metadata(value, assetId, input) {
  const asset = value?.asset ?? value;
  const bytes = asset?.bytes ?? asset?.sizeBytes ?? asset?.byteSize ?? asset?.size;
  const state = asset?.state ?? asset?.status;
  // The metadata tool returns ready assets and older replies can omit state.
  check(identifier(asset?.id ?? asset?.assetId, true) === assetId && asset?.kind === mediaKinds[input.mime] &&
    (state == null || state === 'ready') && (bytes == null || bytes === input.bytes) &&
    (asset.mime == null || asset.mime === input.mime), 'Studio Library verification did not match the reviewed media.');
  return {asset_id:assetId, kind:asset.kind, ...(bytes == null ? {} : {studio_bytes:bytes})};
}

function previewMetadata(asset) {
  const data = {};
  for (const [field, value, maximum] of [
    ['width', asset.width, 65535], ['height', asset.height, 65535],
    ['duration_ms', asset.durationMs, Number.MAX_SAFE_INTEGER],
    ['bytes', asset.bytes ?? asset.download?.bytes, Number.MAX_SAFE_INTEGER],
  ]) {
    if (Number.isSafeInteger(value) && value > 0 && value <= maximum) data[field] = value;
  }
  const mime = asset.mime ?? asset.download?.mime;
  if (typeof mime === 'string' && /^(image|audio|video)\/[a-z0-9.+-]{1,48}$/.test(mime) &&
      mime.startsWith(asset.kind + '/')) data.mime = mime;
  return data;
}

export async function libraryInspect({project_id, items}, {local, withStudio}) {
  check(typeof project_id === 'string' && project_id.length && Array.isArray(items) &&
    items.length > 0 && items.length <= 8, 'Choose an existing project and 1-8 Library assets.');
  const targets = items.map(item => {
    const asset_id = identifier(item?.asset_id, true);
    const request_id = identifier(item?.request_id);
    check(asset_id && (item.request_id == null || request_id), 'Library assets and optional request IDs must be exact UUIDs.');
    return {asset_id, ...(request_id ? {request_id} : {})};
  });
  check(new Set(targets.map(t => t.asset_id)).size === targets.length, 'Choose distinct Library assets.');
  const {project} = await local('projects.get', {project_id});
  check(project?.id === project_id, 'Select the existing Storycraft project for this Library inspection.');
  const scopes = ['get_asset', ...(targets.some(t => t.request_id) ? ['get_generation'] : [])];
  const provenance = 'unbound_library_candidate';
  return withStudio(async call => {
    const requests = new Map();
    const rows = await concurrent(targets, 4, async target => {
      const {asset_id, request_id} = target;
      const candidate = {...target, provenance};
      if (request_id) {
        if (!requests.has(request_id)) requests.set(request_id, call('get_generation', {requestId:request_id, waitSeconds:0}));
        const generation = await requests.get(request_id).catch(() => null);
        if (identifier(generation?.requestId) !== request_id ||
          !Array.isArray(generation.outputIds) || !generation.outputIds.some(id => identifier(id, true) === asset_id)) {
          return {candidate:{...candidate, error:'The exact asset was not verified among this request\'s outputs.'}};
        }
        candidate.request_output_verified = true;
      }
      try {
        const reply = await call('get_asset', {assetId:asset_id, preview:true}, {raw:true});
        const info = reply.structuredContent ?? JSON.parse(reply.content.find(c => c.type === 'text').text);
        const asset = info?.asset ?? info;
        const state = asset?.state ?? asset?.status;
        check(identifier(asset?.id ?? asset?.assetId, true) === asset_id && ['image','video','audio'].includes(asset.kind) &&
          (state == null || state === 'ready'), 'Preview asset identity or readiness mismatched.');
        const images = (reply.content ?? []).filter(block => block.type === 'image' &&
          uploadMimes.includes(block.mimeType) && block.mimeType.startsWith('image/') &&
          typeof block.data === 'string' && /^[A-Za-z0-9+/]+={0,2}$/.test(block.data))
          .map(({type, mimeType, data}) => ({type, mimeType, data}));
        return {candidate:{...candidate, kind:asset.kind, state:'ready', inline_images:images.length,
          ...previewMetadata(asset), ...(asset.kind==='video' && images.length===0 ? {poster:'unavailable'} : {})}, images};
      } catch {
        return {candidate:{...candidate, error:'Studio did not return the requested ready Library preview.'}};
      }
    });
    const results = [], preview_content = [];
    for (let index = 0; index < rows.length; index++) {
      const {candidate, images} = rows[index].ok ? rows[index].value :
        {candidate:{...targets[index], provenance, error:'Studio Library inspection failed for this candidate.'}};
      results.push(candidate);
      if (images?.length) {
        preview_content.push({type:'text', text:'Unbound Library candidate asset:' + candidate.asset_id}, ...images);
      }
    }
    return {project_id, results, preview_content};
  }, scopes);
}

function downloadFailure(error, method) {
  const detail = error?.message ?? '';
  const code = error?.studioCode ?? error?.code;
  const status = Number(error?.studioHttpStatus ?? error?.status ?? error?.statusCode ?? code);
  if (code === 'insufficient_scope' || /\binsufficient[ _-]+scope\b|\bmedia:download\b.*\bscope\b/i.test(detail))
    return downloadError('The configured Studio connection lacks the media:download scope for Library originals.', downloadPermission);
  if (status === 401 || ['unauthorized','unauthenticated'].includes(code) || /\b401\b|unauthori[sz]ed|sign-in required/i.test(detail))
    return downloadError('Studio did not authorize this download for the configured connection.', downloadPermission);
  if (status === 403 || ['forbidden','permission_denied','access_denied'].includes(code) ||
      /\b403\b|forbidden|permission denied|downloads? (?:are )?not enabled/i.test(detail))
    return downloadError('Studio denied access to this Library original.', downloadPermission);
  if (status === 429 || (status >= 500 && status < 600) || /\b(?:429|500|502|503|504)\b|timed? out|temporarily unavailable/i.test(detail) ||
      ['ETIMEDOUT','ECONNRESET','EAI_AGAIN','ECONNREFUSED','ENOTFOUND'].includes(code) ||
      ['transport_disconnected','transport_timeout'].includes(error?.studioSource))
    return downloadError('Studio could not serve this download temporarily. Retry the same asset after a pause.', downloadUnavailable);
  if (error instanceof SyntaxError || error?.studioSource === 'invalid_reply') return Error('Studio returned an unreadable download response.');
  return Error(method === 'confirm_download'
    ? 'Studio could not confirm the saved download. Retry the same asset to reconcile its receipt.'
    : 'Studio could not provide this Library original.');
}

function downloadError(message, stopReason) {
  return Object.assign(Error(message), {stopReason});
}

function downloadInput({project_id, asset_id, max_bytes}) {
  const assetId = identifier(asset_id, true);
  check(typeof project_id === 'string' && project_id.length && assetId &&
    Number.isSafeInteger(max_bytes) && max_bytes > 0 && max_bytes <= MAX_DOWNLOAD_BYTES,
  'Choose a project, one exact Studio asset UUID and a byte limit through 512 MiB.');
  return {project_id, asset_id:assetId, max_bytes};
}

async function downloadProject(project_id, {local, root, server}) {
  check(typeof server === 'string' && /^[a-zA-Z0-9_-]+$/.test(server), 'Invalid Studio connection name.');
  const {project} = await local('projects.get', {project_id});
  check(project?.id === project_id, 'Select the existing Storycraft project for this Library download.');
  return {root:await realpath(root), server};
}

async function downloadDir({root, server}, assetId, create = false) {
  let dir = root;
  for (const part of ['canvas-media', server, assetId]) {
    dir = join(dir, part);
    if (create) await mkdir(dir, {mode:0o700}).catch(error => { if (error.code !== 'EEXIST') throw error; });
    const canonical = await realpath(dir).catch(error => {
      if (error.code !== 'ENOENT' || create) throw error;
      return null;
    });
    if (canonical === null) return null;
    check(canonical === dir, 'The Studio download cache must resolve inside this workspace.');
  }
  return dir;
}

async function downloadResult({project_id, asset_id}, dir, saved) {
  const path = join(dir,saved.file);
  check(await realpath(path) === path, 'The downloaded file must resolve inside the Studio cache.');
  return {project_id, asset_id, path, kind:saved.kind, bytes:saved.bytes, sha256:saved.sha256};
}

async function cachedDownload(input, workspace) {
  const dir = await downloadDir(workspace, input.asset_id);
  if (!dir) return;
  const cached = await savedOriginal(dir, input.asset_id, {maxBytes:input.max_bytes});
  if (cached) return downloadResult(input, dir, cached);
}

async function* downloadBody(body) {
  try { yield* body; }
  catch { throw downloadError('Could not fetch the Studio file.', downloadUnavailable); }
}

async function downloadResponse(fetchBytes, url, init) {
  let response;
  try { response = await fetchBytes(url, {...init, redirect:'error'}); }
  catch { throw downloadError('Could not fetch the Studio file.', downloadUnavailable); }
  if (!response?.ok) {
    const error = downloadFailure({status:response?.status});
    throw error.stopReason ? error : Error('Could not fetch the Studio file.');
  }
  if (!response.body) throw downloadError('Could not fetch the Studio file.', downloadUnavailable);
  return {ok:true, body:ReadableStream.from(downloadBody(response.body))};
}

async function transferDownload(input, workspace, call, fetchBytes) {
  const {asset_id:assetId, max_bytes} = input;
  const dir = await downloadDir(workspace, assetId, true);
  const saved = await saveOriginal(async (name, args) => {
    let reply;
    try { reply = await call(name, args); }
    catch (error) { throw downloadFailure(error, name); }
    if (name === 'get_asset') {
      check(reply?.id === assetId && ['audio','image','video'].includes(reply.kind),
        'Studio returned a different asset identity or unsupported media kind.');
      if (reply.download == null) {
        throw downloadError('Studio downloads are unavailable for this connection.', downloadPermission);
      }
      const bytes = reply.download.bytes;
      check(Number.isSafeInteger(bytes) && bytes > 0, 'Studio did not declare the downloadable byte count.');
      check(bytes <= max_bytes, 'Studio download exceeds the requested byte limit.');
    }
    return reply;
  }, assetId, dir, (url, init) => downloadResponse(fetchBytes, url, init), {maxBytes:max_bytes});
  return downloadResult(input, dir, saved);
}

async function downloadAsset(input, workspace, withStudio, fetchBytes) {
  const key = join(workspace.root, 'canvas-media', workspace.server, input.asset_id);
  const previous = activeDownloads.get(key);
  const attempt = Promise.resolve(previous).catch(() => {}).then(async () =>
    await cachedDownload(input, workspace) ??
      await withStudio(call => transferDownload(input, workspace, call, fetchBytes), downloadTools));
  // A concurrent call on the same cache entry rechecks it after this attempt.
  activeDownloads.set(key, attempt);
  try { return await attempt; }
  finally { if (activeDownloads.get(key) === attempt) activeDownloads.delete(key); }
}

export async function libraryDownload(params, {local, withStudio, root, server, fetchBytes = fetch}) {
  const input = downloadInput(params);
  const workspace = await downloadProject(input.project_id, {local, root, server});
  return downloadAsset(input, workspace, withStudio, fetchBytes);
}

export async function libraryDownloadBatch(params, {local, withStudio, root, server, fetchBytes = fetch}) {
  const {project_id, items, concurrency = 2} = params;
  check(Object.keys(params).every(key => ['project_id','items','concurrency'].includes(key)) &&
    Array.isArray(items) && items.length > 0 && items.length <= 8 &&
    Number.isInteger(concurrency) && concurrency >= 1 && concurrency <= 4,
  'Choose 1-8 Library downloads and a concurrency limit from 1 through 4.');
  const inputs = Array.from(items, item => {
    check(item && typeof item === 'object' && !Array.isArray(item) &&
      Object.keys(item).every(key => ['asset_id','max_bytes'].includes(key)),
    'Each download item must use the batch project, exact asset UUID and byte limit.');
    return downloadInput({...item, project_id});
  });
  check(new Set(inputs.map(item => item.asset_id)).size === inputs.length, 'Choose distinct Library assets.');
  const workspace = await downloadProject(project_id, {local, root, server});
  const cache = await concurrent(inputs, concurrency, input => cachedDownload(input, workspace));
  const results = cache.map((row, index) => {
    const {asset_id} = inputs[index];
    if (!row.ok) return {asset_id, status:'error', error:row.error};
    if (row.value) return {...row.value, status:'completed'};
    return {asset_id, status:'not_started'};
  });
  const pending = inputs.map((_, index) => index).filter(index => results[index].status === 'not_started');
  if (!pending.length) return {project_id, results};

  let stopped;
  let dispatch_error;
  try {
    await withStudio(async call => {
      await concurrent(pending, concurrency, async index => {
        if (stopped) return;
        try {
          const result = await downloadAsset(inputs[index], workspace, work => {
            if (!stopped) return work(call);
          }, fetchBytes);
          if (result) results[index] = {...result, status:'completed'};
        } catch (error) {
          stopped ??= error.stopReason;
          results[index] = {...results[index], status:'error', error:error.message};
        }
      });
    }, downloadTools);
  } catch (error) {
    const failure = downloadFailure(error);
    stopped ??= failure.stopReason ?? downloadUnavailable;
    dispatch_error = failure.stopReason ? failure.message : 'Could not establish the configured Studio connection.';
  }
  return {project_id, results, ...(stopped ? {dispatch_stopped:stopped} : {}), ...(dispatch_error ? {dispatch_error} : {})};
}

function uploadInput(params) {
  const {project_id, path, mime, bytes, sha256} = params;
  const operation_id = identifier(params.operation_id);
  check(typeof project_id === 'string' && project_id.length > 0 && operation_id &&
    typeof path === 'string' && isAbsolute(path) && uploadMimes.includes(mime) &&
    Number.isInteger(bytes) && bytes > 0 && bytes <= MAX_UPLOAD_BYTES &&
    typeof sha256 === 'string' && /^[a-f\d]{64}$/.test(sha256),
  'Provide a project ID, UUID operation ID, absolute media path, supported MIME, size through 512 MiB and lowercase SHA-256.');
  return {project_id, operation_id, path, mime, bytes, sha256};
}

function uploadReceipt({project_id, operation_id, mime, bytes, sha256}) {
  return {project_id, operation_id, mime, bytes, sha256};
}

function checkUploadReplay(previous, input) {
  check(JSON.stringify(previous) === JSON.stringify(input), replayMismatch);
}

async function heldUpload(dir, receipt) {
  const intent = await saved(dir, 'created');
  if (!intent) return {...receipt, status:'creation_unknown'};
  const transfer = await saved(dir, 'transferring');
  return {...receipt, status:transfer ? 'upload_unknown' : 'upload_held', intent_id:intent.intent_id};
}

export async function libraryUpload(params, {local, withStudio, root, projectMedia, fetchBytes = fetch}) {
  const input = uploadInput(params);
  const {project_id, operation_id, mime, bytes, sha256} = input;
  const receipt = uploadReceipt(input);
  const {project} = await local('projects.get', {project_id});
  check(project?.id === project_id, 'Select the existing Storycraft project for this upload.');
  const base = join(root, 'studio-library-uploads');
  const dir = join(base, operation_id);
  let creating = await saved(dir, 'creating');
  let payload;
  if (!creating) {
    payload = await verifiedBytes(input, [join(root, 'assets'), ...(projectMedia ? [projectMedia] : [])]);
    await mkdir(dir, {recursive:true, mode:0o700});
    await syncDirectory(root);
    await syncDirectory(base);
    creating = await saved(dir, 'creating');
  }
  if (creating) checkUploadReplay(creating, input);
  const completed = await saved(dir, 'completed');
  if (completed) return {...receipt, ...completed, status:'completed'};
  const uploaded = await saved(dir, 'uploaded');
  const reconcile = async (call, intentId) => {
    const known = await saved(dir, 'provider_asset');
    let assetId = identifier(known?.asset_id, true);
    if (!assetId) {
      const result = await call('complete_upload', {intentId});
      assetId = identifier(result?.assetId ?? result?.asset?.id ?? result?.id, true);
      check(assetId, 'Studio completion did not return a Library ID.');
      if (!await record(dir, 'provider_asset', {asset_id:assetId})) {
        check((await saved(dir, 'provider_asset')).asset_id === assetId, 'Studio returned conflicting Library IDs.');
      }
    }
    const verified = metadata(await call('get_asset', {assetId}), assetId, input);
    await record(dir, 'completed', verified);
    return {...receipt, ...verified, status:'completed'};
  };
  if (uploaded) {
    try { return await withStudio(call => reconcile(call, uploaded.intent_id), ['complete_upload', 'get_asset']); }
    catch { return {...receipt, status:'completion_pending', intent_id:uploaded.intent_id}; }
  }
  const held = () => heldUpload(dir, receipt);
  if (creating) return held();

  let entered = false;
  return withStudio(async call => {
    entered = true;
    if (!await record(dir, 'creating', input)) {
      checkUploadReplay(await saved(dir, 'creating'), input);
      return held();
    }
    let intent_id;
    try {
      const instructions = await call('create_upload', {mime, bytes, sha256});
      intent_id = identifier(instructions?.intentId ?? instructions?.intent?.id);
      check(intent_id, 'Studio did not return a recognized upload intent ID.');
      await record(dir, 'created', {intent_id});
      const maximum = instructions.maxBytes ?? instructions.maxSizeBytes ?? instructions.intent?.maxBytes;
      check(maximum == null || Number.isInteger(maximum) && bytes <= maximum, 'Media exceeds the Studio type limit.');
      const storage = signedPut(instructions, input);
      await record(dir, 'transferring', {intent_id});
      const response = await fetchBytes(storage.url, {
        method:'PUT', headers:storage.headers, body:payload, redirect:'error', signal:AbortSignal.timeout(120000),
      });
      const accepted = response.ok;
      await response.body?.cancel().catch(() => {});
      check(accepted, 'Studio storage did not accept the media bytes.');
      await record(dir, 'uploaded', {intent_id});
    } catch { return held(); }
    try { return await reconcile(call, intent_id); }
    catch { return {...receipt, status:'completion_pending', intent_id}; }
  }, uploadTools).catch(error => {
    if (entered && error.message === replayMismatch) throw error;
    // Transport failures can contain the provider's transient signed instruction.
    throw Error('Storycraft could not establish or reconcile this Studio upload. Reuse the operation ID.');
  });
}

function batchUploadResult(result) {
  if (result.status === 'completed') return result;
  return {...result, status:'held', upload_stage:result.status};
}

export async function libraryUploadBatch({project_id, items, concurrency = 2},
    {local, withStudio, root, projectMedia, fetchBytes = fetch}) {
  check(Array.isArray(items) && items.length > 0 && items.length <= 8 &&
    Number.isInteger(concurrency) && concurrency >= 1 && concurrency <= 4,
  'Choose 1-8 Library uploads and a concurrency limit from 1 through 4.');
  const allowed = ['operation_id','path','mime','bytes','sha256'];
  const inputs = items.map(item => {
    check(item && typeof item === 'object' && !Array.isArray(item) &&
      Object.keys(item).every(key => allowed.includes(key)), 'Each upload item must use the batch project and reviewed media fields.');
    return uploadInput({...item, project_id});
  });
  check(new Set(inputs.map(item => item.operation_id)).size === inputs.length,
    'Choose distinct upload operation IDs.');
  const {project} = await local('projects.get', {project_id});
  check(project?.id === project_id, 'Select the existing Storycraft project for this upload batch.');

  const results = inputs.map(input => ({...uploadReceipt(input), status:'not_started'}));
  const queue = [];
  const roots = [join(root, 'assets'), ...(projectMedia ? [projectMedia] : [])];
  for (const [index, input] of inputs.entries()) {
    const dir = join(root,'studio-library-uploads',input.operation_id);
    const prior = await saved(dir,'creating');
    if (prior) {
      checkUploadReplay(prior, input);
      const completed = await saved(dir,'completed');
      if (completed) {
        results[index] = {...results[index], ...completed, status:'completed'};
        continue;
      }
      const uploaded = await saved(dir,'uploaded');
      if (!uploaded) {
        results[index] = batchUploadResult(await heldUpload(dir, uploadReceipt(input)));
        continue;
      }
      results[index] = {...results[index], status:'held', upload_stage:'completion_pending', intent_id:uploaded.intent_id};
    } else {
      try { await verifiedBytes(input, roots); }
      catch (error) {
        results[index] = {...results[index], status:'error', error:error.message};
        continue;
      }
    }
    queue.push(index);
  }
  if (results.some(item => item.status === 'error') || !queue.length) return {project_id, results};

  let stopped = false;
  let next = 0;
  try {
    await withStudio(async call => {
      const worker = async () => {
        while (!stopped && next < queue.length) {
          const index = queue[next++];
          let transportFailure, studioFailure;
          const watch = async (phase, work) => {
            try {return await work();}
            catch (error) {
              const source = error?.studioSource;
              const status = error?.studioHttpStatus;
              if (['tool_result','rpc_error','invalid_reply','transport_disconnected','transport_timeout'].includes(source)) {
                studioFailure = {phase, source, ...(Number.isInteger(status) && status >= 400 && status <= 599
                  ? {http_status:status} : {})};
              }
              if (phase === 'transfer' || ['transport_disconnected','transport_timeout'].includes(source) ||
                  (source === 'rpc_error' && [502,503,504].includes(status))) {
                stopped = true;
                transportFailure = phase;
              }
              throw error;
            }
          };
          let deferred = false;
          try {
            const result = await libraryUpload(inputs[index], {
              local:async () => ({project}), root, projectMedia,
              withStudio:async work => {
                if (stopped) {
                  deferred = true;
                  throw Error('This upload did not start.');
                }
                return work((name,args) => watch(name, () => call(name,args)));
              },
              fetchBytes:(url, init) => watch('transfer', () => fetchBytes(url,init)),
            });
            if (!deferred) results[index] = batchUploadResult(result);
          } catch (error) {
            if (!deferred) results[index] = {...results[index], status:'error', error:error.message};
          }
          if (transportFailure) results[index].transport_failure_at = transportFailure;
          if (studioFailure) results[index].studio_failure = studioFailure;
        }
      };
      await Promise.all(Array.from({length:Math.min(concurrency,queue.length)}, worker));
    }, uploadTools);
  } catch {
    stopped = true;
  }
  return {project_id, results, ...(stopped ? {dispatch_stopped:'studio_transport_unavailable'} : {})};
}
