import {readFileSync,statSync,readdirSync,readlinkSync} from 'node:fs';
import {homedir} from 'node:os';
import {join,resolve} from 'node:path';
import {pathToFileURL} from 'node:url';
import {readApprovedStudioProfile,STUDIO_IDENTITY_STATE} from './bfl-auth.mjs';
import {apiAnythingDirectory} from './runtime-paths.mjs';
import {createStudioLibraryTransport} from './bfl-library.mjs';

const SITE='bfl-studio.preview.bfl.ai',ORIGIN='https://'+SITE;
const ACCESS=/^__Host-studio-access(?:\.\d+)?$/;
const isAuth=c=>c.domain===SITE&&c.path==='/'&&(ACCESS.test(c.name)||c.name==='__Host-studio-refresh');
function authCookies(cookies) {
  const selected=cookies.filter(c=>c.domain===SITE&&c.path==='/'&&c.secure&&c.httpOnly&&(ACCESS.test(c.name)||c.name==='__Host-studio-refresh'));
  if(!selected.some(c=>ACCESS.test(c.name))||!selected.some(c=>c.name==='__Host-studio-refresh'))throw Error('Complete the dedicated Studio Discord login first');
  return selected;
}

export function studioEndpoint(value) {
  let url;try{url=new URL(value);}catch{throw Error('Record the dedicated browser loopback CDP URL first');}
  if(url.protocol!=='http:'||!['127.0.0.1','[::1]'].includes(url.hostname)||!url.port||url.username||url.password||url.pathname!=='/'||url.search||url.hash)throw Error('Studio CDP must be an explicit loopback HTTP endpoint');
  return url;
}

export function studioRecordEndpoint(record) {
  const current=record?.cdp_url,legacy=record?.debugging_origin;
  const endpoint=studioEndpoint(current===undefined?legacy:current);
  if(current!==undefined&&legacy!==undefined&&studioEndpoint(legacy).origin!==endpoint.origin)throw Error('Studio CDP record contains conflicting loopback endpoints');
  return endpoint;
}

export async function connectStudioCdp(endpoint,{fetchImpl=fetch,WebSocketImpl=WebSocket,timeout=10000}={}) {
  const origin=studioEndpoint(endpoint);
  let discovery;
  try {
    const response=await fetchImpl(origin.origin+'/json/version',{redirect:'error',signal:AbortSignal.timeout(timeout)});
    if(!response.ok)throw Error();
    discovery=await response.json();
  } catch {throw Error('Cannot discover the dedicated loopback Studio browser');}
  let url;
  try {url=new URL(discovery.webSocketDebuggerUrl);}catch{throw Error('Invalid dedicated browser WebSocket endpoint');}
  if(url.protocol!=='ws:'||url.hostname!==origin.hostname||url.port!==origin.port||url.username||url.password||!/^\/devtools\/browser\/[A-Za-z0-9-]+$/.test(url.pathname)||url.search||url.hash)throw Error('Dedicated browser WebSocket must stay on the approved loopback endpoint');
  // Use bounded protocol reads; automation clients initialize page settings on attach.
  const socket=new WebSocketImpl(url.href),pending=new Map();
  let sequence=0;
  const fail=()=>{for(const item of pending.values()){clearTimeout(item.timer);item.reject(Error('Dedicated browser CDP connection ended'));}pending.clear();};
  socket.addEventListener('close',fail);
  socket.addEventListener('error',fail);
  socket.addEventListener('message',event=>{
    let result;
    try {if(typeof event.data!=='string'||event.data.length>1024*1024)throw Error();result=JSON.parse(event.data);}catch{fail();socket.close();return;}
    const item=pending.get(result.id);
    if(!item)return;
    pending.delete(result.id);clearTimeout(item.timer);
    if(result.error)item.reject(Error('Dedicated browser CDP read failed'));else item.resolve(result.result);
  });
  await new Promise((resolveOpen,reject)=>{
    const timer=setTimeout(()=>{socket.close();reject(Error('Dedicated browser CDP connection timed out'));},timeout);
    socket.addEventListener('open',()=>{clearTimeout(timer);resolveOpen();},{once:true});
    socket.addEventListener('error',()=>{clearTimeout(timer);reject(Error('Cannot connect to the dedicated browser'));},{once:true});
    socket.addEventListener('close',()=>{clearTimeout(timer);reject(Error('Dedicated browser connection closed'));},{once:true});
  });
  return {
    send(method,params={},sessionId) {
      return new Promise((resolveResult,reject)=>{
        const id=++sequence;
        const timer=setTimeout(()=>{pending.delete(id);reject(Error('Dedicated browser CDP read timed out'));},timeout);
        pending.set(id,{resolve:resolveResult,reject,timer});
        try {socket.send(JSON.stringify({id,method,params,...(sessionId?{sessionId}:{})}));}
        catch {clearTimeout(timer);pending.delete(id);reject(Error('Cannot read the dedicated browser'));}
      });
    },
    close(){fail();socket.close();},
  };
}

const processRecord=pid=>({uid:statSync('/proc/'+pid).uid,argv:readFileSync('/proc/'+pid+'/cmdline').toString().split('\0')});
function browserFlags(argv,approvedRoot) {
  const ambiguous=()=>{throw Error('The dedicated browser arguments are ambiguous; no cookies were read');};
  if(!Array.isArray(argv))ambiguous();
  let args=argv.at(-1)===''?argv.slice(0,-1):[...argv];
  if(!args.length||args.some(arg=>typeof arg!=='string'||!arg||/[\u0000-\u001f\u007f]/.test(arg)))ambiguous();
  // Chrome may flatten its process title. Accept only plain single-space tokens.
  if(args[0].includes(' ')) {
    if(args.length!==1||/["'\\]|[^\S ]|^ | $| {2}/u.test(args[0])||/\s/u.test(approvedRoot))ambiguous();
    args=args[0].split(' ');
  }
  const names=['--user-data-dir','--profile-directory','--remote-debugging-port'];
  const nameOf=arg=>names.find(name=>arg===name||arg.startsWith(name+'='));
  const flags=new Map();
  for(let index=1;index<args.length;index++) {
    const arg=args[index];
    if(arg==='--') {if(args.slice(index+1).some(nameOf))ambiguous();break;}
    const name=nameOf(arg);if(!name)continue;
    if(flags.has(name))ambiguous();
    const value=arg===name?args[++index]:arg.slice(name.length+1);
    if(!value||value.startsWith('--'))ambiguous();
    flags.set(name,value);
  }
  return flags;
}

export function processOwnsEndpoint(pid,endpoint) {
  try {
    const prefix='/proc/'+pid,port=Number(endpoint.port).toString(16).toUpperCase().padStart(4,'0');
    const family=endpoint.hostname==='127.0.0.1'?'tcp':'tcp6';
    const address=family==='tcp'?'0100007F':'00000000000000000000000001000000';
    const listeners=readFileSync(prefix+'/net/'+family,'utf8').trim().split('\n').slice(1)
      .map(line=>line.trim().split(/\s+/)).filter(row=>row[1]===address+':'+port&&row[3]==='0A');
    const inodes=new Set(listeners.map(row=>row[9]));
    return readdirSync(prefix+'/fd').some(fd=>{try {const match=/^socket:\[(\d+)\]$/.exec(readlinkSync(prefix+'/fd/'+fd));return match&&inodes.has(match[1]);}catch{return false;}});
  } catch {return false;}
}

export async function dedicatedCookies({approved,cdpUrl,connect=connectStudioCdp,readProcess=processRecord,ownsListener=processOwnsEndpoint,uid=process.getuid()}) {
  if(!approved||approved.profile!=='Default'||approved.source!=='storycraft:dedicated-chrome')throw Error('The approved dedicated Storycraft profile is required');
  const endpoint=studioEndpoint(cdpUrl);
  const browser=await connect(endpoint.origin);
  try {
    const processes=(await browser.send('SystemInfo.getProcessInfo')).processInfo;
    const owners=processes.filter(p=>p.type==='browser');
    if(owners.length!==1||!Number.isSafeInteger(owners[0].id)||owners[0].id<=0)throw Error('Cannot establish the dedicated browser process');
    // Verify the process before reading cookies; a stale port may belong to another profile.
    const owner=readProcess(owners[0].id),flags=browserFlags(owner.argv,approved.root);
    const root=flags.get('--user-data-dir'),profile=flags.get('--profile-directory');
    if(owner.uid!==uid||!root||resolve(root)!==resolve(approved.root)||flags.get('--remote-debugging-port')!==endpoint.port||(profile&&profile!=='Default'))throw Error('CDP belongs to another browser profile; no cookies were read');
    if(!ownsListener(owners[0].id,endpoint))throw Error('The approved browser does not own this loopback listener; no cookies were read');
    if((await browser.send('Target.getBrowserContexts')).browserContextIds.length)throw Error('The dedicated browser context is ambiguous');
    const targets=(await browser.send('Target.getTargets')).targetInfos;
    const target=targets.find(t=>{try{return t.type==='page'&&new URL(t.url).origin===ORIGIN;}catch{return false;}});
    if(!target)throw Error('Open Studio in the dedicated browser first');
    const {sessionId}=await browser.send('Target.attachToTarget',{targetId:target.targetId,flatten:true});
    try {return authCookies((await browser.send('Network.getCookies',{urls:[ORIGIN+'/']},sessionId)).cookies);}
    finally {await browser.send('Target.detachFromTarget',{sessionId});}
  } finally {await browser.close();}
}

export async function importStudioSession({cookies,approved,sessionApi,sealApi,verifyIdentity,checkOnly=false}) {
  if(!approved||approved.source!=='storycraft:dedicated-chrome')throw Error('The approved dedicated Storycraft profile is required');
  cookies=authCookies(cookies);
  const identity=await verifyIdentity(cookies);
  if(!identity?.userId||!identity.workspaceId||identity.mode!=='on'||!['owner','admin','editor'].includes(identity.role))throw Error('Studio has not admitted this profile with library write access');
  if(!checkOnly)sessionApi.withLock(sessionApi.sessionFile(SITE),()=>{
    let sealed=false;
    try {sealed=sealApi?.sealing().sealed===true;}catch{}
    if(!sealed)throw Error('Studio session encryption is unavailable; unlock its existing key store or configure API_ANYTHING_KEY before importing');
    const previous=sessionApi.loadSession(SITE);
    const key=c=>[c.domain,c.path,c.name].join('\0');
    const jar=new Map(previous.cookies.filter(c=>!isAuth(c)).map(c=>[key(c),c]));
    for(const cookie of cookies)jar.set(key(cookie),cookie);
    const imports=[...(previous.imports??[])];
    if(!imports.some(a=>a.domain===SITE&&a.source===approved.source))imports.push({domain:SITE,source:approved.source});
    sessionApi.saveSession(SITE,{...previous,values:{...previous.values,[STUDIO_IDENTITY_STATE]:JSON.stringify({userId:identity.userId,workspaceId:identity.workspaceId})},valueHosts:{...previous.valueHosts,[STUDIO_IDENTITY_STATE]:SITE},kinds:{...previous.kinds,[STUDIO_IDENTITY_STATE]:'credential'},cookies:[...jar.values()],imports,source:approved.source,origins:[...new Set([...(previous.origins??[]),ORIGIN])]});
  });
  return {admitted:true,role:identity.role,mode:identity.mode,auth_cookie_count:cookies.length,session_saved:!checkOnly,generation_posts:0};
}

async function main() {
  const args=process.argv.slice(2);
  if(args.some(arg=>arg!=='--check'))throw Error('Usage: node scripts/studio-bootstrap.mjs [--check]');
  const approved=readApprovedStudioProfile();
  if(!approved)throw Error('The dedicated Storycraft browser record is required');
  const record=JSON.parse(readFileSync(join(homedir(),'.local/state/storycraft/bfl-browser.json')));
  const pkg=apiAnythingDirectory();
  const cookies=await dedicatedCookies({approved,cdpUrl:studioRecordEndpoint(record).origin});
  const sessionApi=await import(pathToFileURL(join(pkg,'dist/session.js')));
  const sealApi=await import(pathToFileURL(join(pkg,'dist/seal.js')));
  const result=await importStudioSession({cookies,approved,sessionApi,sealApi,checkOnly:args.includes('--check'),verifyIdentity:jar=>createStudioLibraryTransport({session:{cookies:jar},cookieHeaderFor:sessionApi.cookieHeaderFor}).identity()});
  console.log(JSON.stringify(result));
}

if(process.argv[1]&&import.meta.url===pathToFileURL(resolve(process.argv[1])).href)main().catch(error=>{console.error(error.message);if(error.next)console.error(error.next);process.exitCode=1;});
