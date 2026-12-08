import {constants,createWriteStream} from 'node:fs';
import {readFile,writeFile,mkdir,rename,stat,rm,open} from 'node:fs/promises';
import {join,resolve} from 'node:path';
import {pathToFileURL} from 'node:url';
import {createHash,randomUUID} from 'node:crypto';
import {pipeline} from 'node:stream/promises';
import {withStudioCanvas} from './studio-canvas-client.mjs';

const extensions=new Map(Object.entries({
  'image/jpeg':'jpg','image/png':'png','image/webp':'webp','image/avif':'avif',
  'audio/mpeg':'mp3','audio/mp3':'mp3','audio/wav':'wav','audio/x-wav':'wav','audio/flac':'flac',
  'audio/mp4':'m4a','audio/aac':'aac','audio/ogg':'ogg','audio/webm':'webm',
  'video/mp4':'mp4','video/webm':'webm','video/quicktime':'mov'
}));
const uuid=/^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

async function atomicWrite(file,bytes) {
  const temp=file+'.'+randomUUID();
  try {
    await writeFile(temp,bytes,{mode:0o600,flag:'wx'});
    await rename(temp,file);
  } finally {await rm(temp,{force:true});}
}
async function readOptional(file) {
  try {return JSON.parse(await readFile(file,'utf8'));}
  catch(error){if(error.code!=='ENOENT') throw error;}
}

async function verifyCached(dir, saved, maxBytes) {
  const ext = saved.file.slice('output.'.length);
  if (![...extensions].some(([mime, suffix]) => suffix === ext && mime.startsWith(saved.kind+'/')) ||
      !Number.isSafeInteger(saved.bytes) || saved.bytes < 1)
    throw Error('Cached file has invalid media metadata.');
  if (saved.bytes > maxBytes) throw Error('Cached file exceeds the requested byte limit.');
  const file = await open(join(dir,saved.file),constants.O_RDONLY|(constants.O_NOFOLLOW??0)|(constants.O_NONBLOCK??0));
  try {
    const before = await file.stat({bigint:true});
    if (!before.isFile() || before.size !== BigInt(saved.bytes)) throw Error('Cached file size differs from the Studio record.');
    const digest = createHash('sha256');
    for await (const chunk of file.createReadStream({autoClose:false,end:saved.bytes-1})) digest.update(chunk);
    const sha256 = digest.digest('hex'), after = await file.stat({bigint:true});
    if (after.size !== before.size || after.mtimeNs !== before.mtimeNs || after.ctimeNs !== before.ctimeNs ||
        (saved.sha256 != null && saved.sha256 !== sha256))
      throw Error('Cached file SHA-256 differs from the Studio record.');
    return {...saved,sha256};
  } finally {await file.close();}
}

export async function savedOriginal(dir, assetId, {maxBytes} = {}) {
  const saved = await readOptional(join(dir,'original.json'));
  if (!saved) return null;
  if (saved.assetId !== assetId || !/^output\.[a-z0-9]+$/.test(saved.file)) {
    if (maxBytes != null) throw Error('Cached file has an invalid asset identity or filename.');
    return null;
  }
  if (maxBytes != null) {
    const checked = await verifyCached(dir,saved,maxBytes);
    if (!saved.sha256) await atomicWrite(join(dir,'original.json'),JSON.stringify(checked));
    return checked;
  }
  const info = await stat(join(dir,saved.file)).catch(error => {
    if (error.code !== 'ENOENT') throw error;
    return null;
  });
  return info?.isFile() && info.size > 0 && info.size === saved.bytes ? saved : null;
}

export function mediaDiagnostic(error, mode) {
  if (/^Studio (sign-in|did not return a sign-in|returned an unexpected authorization)/.test(error.message)) return error.message;
  if (/insufficient scope|forbidden|unauthori[sz]ed/i.test(error.message)) {
    return mode === 'original'
      ? 'Studio MCP lacks permission to download originals. Download this asset in Studio or reconnect with download access.'
      : 'Studio MCP lacks permission to preview this asset.';
  }
  return /^(Studio (returned|downloads|has no)|Downloaded file|Cached file)/.test(error.message)
    ? error.message : 'Could not retrieve or confirm the media with the connected Studio account.';
}

export async function downloadStudioMedia({server,assetId,dir,authorize,connect=withStudioCanvas,fetchBytes=fetch}) {
  const saved = await savedOriginal(dir, assetId);
  if (saved) return saved;
  const tools = ['get_asset','confirm_download'];
  const download = call => saveOriginal(call, assetId, dir, fetchBytes);
  try {
    return await connect(server, download, {tools});
  } catch (error) {
    if (!authorize || !/insufficient scope|Studio sign-in required|\b401 Unauthorized\b/i.test(error.message)) throw error;
    return connect(server, download, {tools,authorize});
  }
}

export async function savePreview(call,assetId,dir) {
  const raw=await call('get_asset',{assetId,preview:true},{raw:true});
  const record=raw.structuredContent ?? JSON.parse(raw.content.find(c=>c.type==='text')?.text ?? '{}');
  if(record.id!==assetId) throw Error('Studio returned a different asset identity.');
  const image=raw.content.find(c=>c.type==='image' && extensions.has(c.mimeType) && c.mimeType.startsWith('image/'));
  if(!image) throw Error('Studio has no preview image for this output.');
  const bytes=Buffer.from(image.data,'base64');
  if(!bytes.length) throw Error('Studio returned an empty preview.');
  const file='preview.'+extensions.get(image.mimeType);
  await atomicWrite(join(dir,file),bytes);
  const recordFile={assetId,file,kind:'image',bytes:bytes.length};
  await atomicWrite(join(dir,'preview.json'),JSON.stringify(recordFile));
  return recordFile;
}

// When Studio includes a confirmation receipt, keep it until acknowledgement
// so a retry can confirm the saved bytes without downloading them again.
export async function saveOriginal(call,assetId,dir,fetchBytes=fetch,{maxBytes}={}) {
  const saved = await savedOriginal(dir, assetId, {maxBytes});
  if (saved) return saved;
  const idPath=join(dir,'download-id');
  try {await writeFile(idPath,randomUUID(),{mode:0o600,flag:'wx'});}
  catch(error){if(error.code!=='EEXIST')throw error;}
  const downloadId=(await readFile(idPath,'utf8')).trim();
  if(!uuid.test(downloadId))throw Error('The saved download ID is invalid.');
  const pendingPath=join(dir,'pending.json');
  let pending=await readOptional(pendingPath);
  const resume=!!pending;
  if(!pending) {
    const record=await call('get_asset',{assetId,transferableDownload:true,downloadId});
    const d=record.download;
    if(record.id!==assetId)throw Error('Studio returned a different asset identity.');
    if(!d?.url)throw Error('Studio downloads are unavailable for this connection.');
    const receipt=d.receipt ?? record.receipt ?? record.downloadReceipt?.receipt;
    if((d.downloadId != null && d.downloadId!==downloadId) || (receipt != null && (typeof receipt!=='string' || !/^[\w-]{43}$/.test(receipt))))throw Error('Studio returned an invalid download receipt.');
    const mime=(d.mime ?? '').split(';')[0].toLowerCase(), ext=extensions.get(mime);
    if(!ext || mime.split('/')[0]!==record.kind || !Number.isSafeInteger(d.bytes) || d.bytes<1)throw Error('Studio returned unsupported media metadata.');
    if(maxBytes!=null && d.bytes>maxBytes)throw Error('Studio download exceeds the requested byte limit.');
    if(new URL(d.url).protocol!=='https:')throw Error('Studio returned an invalid download link.');
    const file='output.'+ext, temp=join(dir,randomUUID()+'.part');
    const digest=maxBytes!=null?createHash('sha256'):null;
    try {
      const response=await fetchBytes(d.url,{signal:AbortSignal.timeout(180000)});
      if(!response.ok || !response.body)throw Error('Could not fetch the Studio file.');
      await pipeline(response.body,async function*(chunks) {
        let bytes=0;
        for await(const chunk of chunks){bytes+=chunk.length;if(bytes>d.bytes)throw Error('Downloaded file exceeds its declared size.');digest?.update(chunk);yield chunk;}
      },createWriteStream(temp,{flags:'wx',mode:0o600}));
      if((await stat(temp)).size!==d.bytes)throw Error('Downloaded file size differs from the Studio record.');
      pending={assetId,downloadId,receipt,file,bytes:d.bytes,kind:record.kind,...(digest?{sha256:digest.digest('hex')}:{})};
      await rename(temp,join(dir,file));
      await atomicWrite(pendingPath,JSON.stringify(pending));
    } finally {await rm(temp,{force:true});}
  }
  if(pending.assetId!==assetId || pending.downloadId!==downloadId || !/^output\.[a-z0-9]+$/.test(pending.file))throw Error('The saved media receipt is invalid.');
  if(resume && maxBytes!=null) {
    const prior=pending;
    pending=await verifyCached(dir,pending,maxBytes);
    if(!prior.sha256)await atomicWrite(pendingPath,JSON.stringify(pending));
  }
  const bytesSaved=(await stat(join(dir,pending.file))).size;
  if(bytesSaved!==pending.bytes)throw Error('Cached file size differs from the Studio record.');
  if(pending.receipt != null) {
    await call('confirm_download',{assetId,downloadId,bytesSaved,receipt:pending.receipt});
  }
  const recordFile={assetId,file:pending.file,kind:pending.kind,bytes:bytesSaved,...(pending.sha256?{sha256:pending.sha256}:{})};
  await atomicWrite(join(dir,'original.json'),JSON.stringify(recordFile));
  await rm(pendingPath,{force:true});
  return recordFile;
}

if(process.argv[1] && pathToFileURL(resolve(process.argv[1])).href===import.meta.url) {
  const [mode,server,assetId,dir]=process.argv.slice(2);
  try{
    if(!uuid.test(assetId) || !dir || !['original','preview'].includes(mode))throw Error('Invalid media request.');
    await mkdir(dir,{recursive:true,mode:0o700});
    if (mode === 'preview') {
      await withStudioCanvas(server, call=>savePreview(call,assetId,dir), {tools:['get_asset']});
    } else {
      await downloadStudioMedia({server,assetId,dir,authorize:url=>process.stdout.write(url+'\n')});
    }
  }catch(error){
    // Never put transport details, signed links or receipts in the native UI.
    console.error(mediaDiagnostic(error, mode==='preview'?'preview':'original'));
    process.exitCode=1;
  }
}
