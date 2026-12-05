import {readFileSync,statSync} from 'node:fs';
import {createRequire} from 'node:module';
import {homedir} from 'node:os';
import {join,resolve} from 'node:path';
import {pathToFileURL} from 'node:url';
import {readApprovedStudioProfile} from './bfl-auth.mjs';
import {apiAnythingDirectory} from './runtime-paths.mjs';
import {createStudioLibraryTransport} from './bfl-library.mjs';

const SITE='bfl-studio.preview.bfl.ai',ORIGIN='https://'+SITE;
const ACCESS=/^__Host-studio-access(?:\.\d+)?$/;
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

const processRecord=pid=>({uid:statSync('/proc/'+pid).uid,argv:readFileSync('/proc/'+pid+'/cmdline').toString().split('\0')});
const flag=(args,name)=>{const equal=args.find(a=>a.startsWith(name+'='));if(equal)return equal.slice(name.length+1);const index=args.indexOf(name);return index<0?undefined:args[index+1];};

export async function dedicatedCookies({approved,cdpUrl,connect,readProcess=processRecord,uid=process.getuid()}) {
  if(!approved||approved.profile!=='Default'||approved.source!=='storycraft:dedicated-chrome')throw Error('The approved dedicated Storycraft profile is required');
  const endpoint=studioEndpoint(cdpUrl);
  const browser=await connect(endpoint.origin,{timeout:10000});
  try {
    const cdp=await browser.newBrowserCDPSession();
    let processes;
    try{processes=(await cdp.send('SystemInfo.getProcessInfo')).processInfo;}finally{await cdp.detach();}
    const owners=processes.filter(p=>p.type==='browser');
    if(owners.length!==1||!Number.isSafeInteger(owners[0].id)||owners[0].id<=0)throw Error('Cannot establish the dedicated browser process');
    // Verify the process before reading cookies; a stale port may belong to another profile.
    const owner=readProcess(owners[0].id),args=owner.argv;
    const root=flag(args,'--user-data-dir'),profile=flag(args,'--profile-directory');
    if(owner.uid!==uid||!root||resolve(root)!==resolve(approved.root)||flag(args,'--remote-debugging-port')!==endpoint.port||(profile&&profile!=='Default'))throw Error('CDP belongs to another browser profile; no cookies were read');
    const contexts=browser.contexts();
    if(contexts.length!==1)throw Error('The dedicated browser context is ambiguous');
    return authCookies(await contexts[0].cookies(ORIGIN+'/'));
  } finally {await browser.close();}
}

export async function importStudioSession({cookies,approved,sessionApi,verifyIdentity,checkOnly=false}) {
  if(!approved||approved.source!=='storycraft:dedicated-chrome')throw Error('The approved dedicated Storycraft profile is required');
  cookies=authCookies(cookies);
  const identity=await verifyIdentity(cookies);
  if(!identity?.userId||!identity.workspaceId||identity.mode!=='on'||!['owner','admin','editor'].includes(identity.role))throw Error('Studio has not admitted this profile with library write access');
  if(!checkOnly)sessionApi.withLock(sessionApi.sessionFile(SITE),()=>{
    const previous=sessionApi.loadSession(SITE);
    const key=c=>[c.domain,c.path,c.name].join('\0');
    const jar=new Map(previous.cookies.map(c=>[key(c),c]));
    for(const cookie of cookies)jar.set(key(cookie),cookie);
    const imports=[...(previous.imports??[])];
    if(!imports.some(a=>a.domain===SITE&&a.source===approved.source))imports.push({domain:SITE,source:approved.source});
    sessionApi.saveSession(SITE,{...previous,cookies:[...jar.values()],imports,source:approved.source,origins:[...new Set([...(previous.origins??[]),ORIGIN])]});
  });
  return {admitted:true,role:identity.role,mode:identity.mode,auth_cookie_count:cookies.length,session_saved:!checkOnly,generation_posts:0};
}

async function main() {
  const args=process.argv.slice(2);
  if(args.some(arg=>arg!=='--check'))throw Error('Usage: node scripts/studio-bootstrap.mjs [--check]');
  const approved=readApprovedStudioProfile();
  if(!approved)throw Error('The dedicated Storycraft browser record is required');
  const record=JSON.parse(readFileSync(join(homedir(),'.local/state/storycraft/bfl-browser.json')));
  const pkg=apiAnythingDirectory(),require=createRequire(join(pkg,'package.json'));
  const {chromium}=require('playwright-core');
  const cookies=await dedicatedCookies({approved,cdpUrl:record.cdp_url,connect:chromium.connectOverCDP.bind(chromium)});
  const sessionApi=await import(pathToFileURL(join(pkg,'dist/session.js')));
  const result=await importStudioSession({cookies,approved,sessionApi,checkOnly:args.includes('--check'),verifyIdentity:jar=>createStudioLibraryTransport({session:{cookies:jar},cookieHeaderFor:sessionApi.cookieHeaderFor}).identity()});
  console.log(JSON.stringify(result));
}

if(process.argv[1]&&import.meta.url===pathToFileURL(resolve(process.argv[1])).href)main().catch(error=>{console.error(error.message);if(error.next)console.error(error.next);process.exitCode=1;});
