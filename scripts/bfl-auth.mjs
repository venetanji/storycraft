// Qualified live: GET / with the existing refresh cookie rotates access/refresh.
// Evidence: media/storycraft/bfl-auth-20261205/receipt.json. Never retry generation.
import {createHash} from 'node:crypto';
import {existsSync,readFileSync,openSync,fsyncSync,closeSync} from 'node:fs';
import {execFileSync} from 'node:child_process';
import {homedir} from 'node:os';
import path from 'node:path';

const SITE='bfl-studio.preview.bfl.ai',ORIGIN='https://'+SITE;
const STATE='__storycraft_studio_auth_refresh';
const ACCESS=/^__Host-studio-access(?:\.\d+)?$/;
const fingerprint=cookie=>cookie?createHash('sha256').update(cookie.value).digest('hex'):null;
const cookieKey=cookie=>[cookie.name,cookie.domain.toLowerCase(),cookie.path].join('\0');

export function readApprovedStudioProfile() {
  const file=path.join(homedir(),'.local/state/storycraft/bfl-browser.json');
  if(!existsSync(file))return null;
  let value;try{value=JSON.parse(readFileSync(file,'utf8'));}catch{throw Error('The approved Storycraft browser profile record is invalid');}
  const root=path.join(homedir(),'.api-anything/profile');
  if(value.profile_root!==root||value.profile!=='Default'||value.authorized_site!==SITE)throw Error('The Storycraft browser profile does not match the approved production profile');
  return {root,profile:'Default',source:'storycraft:dedicated-chrome'};
}

export function createApprovedChromeCookieReader({chooseProfile,readApprovedProfile=readApprovedStudioProfile,readPassword=()=>execFileSync('secret-tool',['lookup','application','chrome'],{encoding:'utf8',stdio:['ignore','pipe','pipe'],timeout:15000}).trim()}) {
  return async session=>{
    const approved=readApprovedProfile();
    if(approved?!session.imports?.some(a=>a.domain===SITE&&a.source===approved.source):!session.imports?.some(a=>a.domain==='bfl.ai'&&a.source==='chrome:Default'))return null;
    const previous=process.env.API_ANYTHING_BROWSER_ROOTS;
    try {
      const password=readPassword();if(!password)return null;
      // Adapt the SDK's existing importer: Linux Chrome v11 uses Safe Storage, not v10's fixed key.
      process.env.API_ANYTHING_BROWSER_ROOTS=JSON.stringify([{name:'Chrome',family:'chromium',root:approved?.root??path.join(homedir(),'.config/google-chrome'),password,iterations:1}]);
      const profile=chooseProfile({url:ORIGIN+'/',pin:{browser:'Chrome',profile:'Default'},loginCookies:['__Host-studio-access','__Host-studio-refresh']});
      return profile?.read().filter(c=>c.domain.replace(/^\./,'')===SITE)??null;
    } catch {return null;}
    finally {if(previous===undefined)delete process.env.API_ANYTHING_BROWSER_ROOTS;else process.env.API_ANYTHING_BROWSER_ROOTS=previous;}
  };
}

export async function ensureFreshStudioSession({sessionApi,claim,fetchImpl=fetch,now=Date.now,minValidityMs=10*60*1000,importCookies}) {
  const file=sessionApi.sessionFile(SITE),release=await claim(file,30000);
  if(!release)throw Error('Studio authentication is being refreshed by another process; nothing was sent');
  try {
    let session=sessionApi.loadSession(SITE),refreshed=false;
    const save=next=>{
      try {
        session=sessionApi.saveSession(SITE,next);
        if(existsSync(file))for(const target of [file,path.dirname(file)]) {const fd=openSync(target,'r');try{fsyncSync(fd);}finally{closeSync(fd);}}
      } catch {throw Error('Studio authentication could not be saved securely; no refresh will be retried automatically');}
    };
    const refreshCookie=()=>session.cookies.find(c=>c.name==='__Host-studio-refresh'&&c.domain===SITE&&c.path==='/'&&c.secure&&c.value&&c.expires*1000>now());
    const accessFresh=()=>{
      const cookies=session.cookies.filter(c=>ACCESS.test(c.name)&&c.domain===SITE&&c.path==='/'&&c.value);
      return cookies.length>0&&cookies.every(c=>c.expires*1000-now()>=minValidityMs);
    };
    const state=()=>{try{return JSON.parse(session.values?.[STATE]??'null');}catch{throw Error('Studio refresh journal is invalid; inspect authentication before continuing');}};
    const clearState=()=>{
      if(session.values?.[STATE]===undefined)return;
      const values={...session.values},valueHosts={...session.valueHosts},kinds={...session.kinds};delete values[STATE];delete valueHosts[STATE];delete kinds[STATE];save({...session,values,valueHosts,kinds});
    };
    const merge=cookies=>{
      const jar=new Map(session.cookies.map(c=>[cookieKey(c),c]));
      for(const cookie of cookies)jar.set(cookieKey(cookie),cookie);
      save({...session,cookies:[...jar.values()].filter(c=>!(c.expires>0&&c.expires*1000<=now()))});
    };
    const takeCookies=(response,url)=>{
      const cookies=(response.headers.getSetCookie?.()??[]).map(line=>sessionApi.parseSetCookie(line,url,now())).filter(Boolean);
      if(cookies.some(c=>/^__Host-studio-/.test(c.name)&&(c.domain!==SITE||c.path!=='/'||!c.secure||!c.httpOnly)))throw Error('Studio refresh returned invalid authentication cookie scope');
      if(cookies.length)merge(cookies);
    };
    const identity=async()=>{
      let response;
      try {const url=ORIGIN+'/api/cloud/session';response=await fetchImpl(url,{method:'GET',headers:{cookie:sessionApi.cookieHeaderFor(session.cookies,url),accept:'application/json'},redirect:'manual',signal:AbortSignal.timeout(45000)});takeCookies(response,url);}
      catch {throw Error('Studio authentication identity read failed; no private diagnostic was logged');}
      if(response.status===401){await response.body?.cancel();return null;}
      if(response.status===403) {
        const denied=await response.json().catch(()=>null);
        if(denied?.code==='not_admitted')throw Error('BFL Studio has not admitted this signed-in account (not_admitted). Use the admitted Studio account; no generation was sent.');
        throw Error('Studio authentication identity HTTP 403');
      }
      if(response.status!==200){await response.body?.cancel();throw Error('Studio authentication identity HTTP '+response.status);}
      const value=await response.json().catch(()=>null);
      if(!value||typeof value.userId!=='string'||typeof value.workspaceId!=='string')throw Error('Studio authentication identity is invalid');
      return value;
    };
    const importedIdentity=async()=>{
      if(!importCookies)return null;
      let cookies;try{cookies=await importCookies(session);}catch{return null;}
      if(!Array.isArray(cookies)||!cookies.length)return null;
      const before=sessionApi.cookieHeaderFor(session.cookies,ORIGIN+'/');
      const jar=new Map(session.cookies.map(c=>[cookieKey(c),c]));for(const cookie of cookies)jar.set(cookieKey(cookie),cookie);
      if(sessionApi.cookieHeaderFor([...jar.values()],ORIGIN+'/')===before)return null;
      merge(cookies);
      const value=await identity();
      if(value&&accessFresh()){if(state()?.fingerprint!==fingerprint(refreshCookie()))clearState();return value;}
      return null;
    };
    let verified=await identity();
    if(verified&&accessFresh()) {
      if(state()&&state().fingerprint!==fingerprint(refreshCookie()))clearState();
      return {session,identity:verified,refreshed};
    }
    let refresh=refreshCookie(),pending=state();
    if(!refresh||(pending?.status==='sent'&&pending.fingerprint===fingerprint(refresh))) {
      const imported=await importedIdentity();
      if(imported)return {session,identity:imported,refreshed};
      refresh=refreshCookie();pending=state();
      if(pending?.status==='sent'&&pending.fingerprint===fingerprint(refresh))throw Error('Studio refresh outcome is unconfirmed; no refresh request is repeated');
      if(!refresh)throw Error('Studio authentication has no valid refresh credential');
    }
    const sentFingerprint=fingerprint(refresh);
    save({...session,values:{...session.values,[STATE]:JSON.stringify({status:'sent',fingerprint:sentFingerprint,startedAt:now()})},valueHosts:{...session.valueHosts,[STATE]:SITE},kinds:{...session.kinds,[STATE]:'credential'}});
    let response;
    try {
      // Omitting expired/near-expiry access invokes the site's existing refresh middleware.
      response=await fetchImpl(ORIGIN+'/',{method:'GET',headers:{cookie:sessionApi.cookieHeaderFor(session.cookies.filter(c=>!ACCESS.test(c.name)),ORIGIN+'/'),accept:'text/html'},redirect:'manual',signal:AbortSignal.timeout(45000)});
      takeCookies(response,ORIGIN+'/');await response.body?.cancel();
    } catch {
      session=sessionApi.loadSession(SITE);
      const recovered=await identity().catch(()=>null);
      if(recovered&&accessFresh()&&fingerprint(refreshCookie())!==sentFingerprint){clearState();return {session,identity:recovered,refreshed:true};}
      throw Error('Studio refresh outcome is unconfirmed; no refresh request is repeated');
    }
    verified=await identity();
    if(verified&&accessFresh()){clearState();refreshed=true;return {session,identity:verified,refreshed};}
    const imported=await importedIdentity();
    if(imported)return {session,identity:imported,refreshed};
    throw Error('Studio authentication refresh was rejected; existing session state was preserved securely');
  } finally {release();}
}
