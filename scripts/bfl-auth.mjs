// Qualified live: GET / with the existing refresh cookie rotates access/refresh.
// Evidence: media/storycraft/bfl-auth-20261205/receipt.json. Never retry generation.
import {createHash} from 'node:crypto';
import {existsSync,readFileSync,openSync,fsyncSync,closeSync} from 'node:fs';
import {execFileSync} from 'node:child_process';
import {homedir} from 'node:os';
import path from 'node:path';

const SITE='bfl-studio.preview.bfl.ai',ORIGIN='https://'+SITE;
const STATE='__storycraft_studio_auth_refresh';
export const STUDIO_IDENTITY_STATE='__storycraft_studio_identity';
const ACCESS=/^__Host-studio-access(?:\.\d+)?$/;
const fingerprint=cookie=>cookie?createHash('sha256').update(cookie.value).digest('hex'):null;
const cookieKey=cookie=>[cookie.name,cookie.domain.toLowerCase(),cookie.path].join('\0');
const authScope=cookie=>cookie?.domain===SITE&&cookie.path==='/'&&(ACCESS.test(cookie.name)||cookie.name==='__Host-studio-refresh');
const secureAuth=cookie=>authScope(cookie)&&cookie.secure===true&&cookie.httpOnly===true&&typeof cookie.value==='string'&&cookie.value.length>0;

function freshAuthCookies(cookies,time,minValidityMs) {
  if(!Array.isArray(cookies))return null;
  const selected=cookies.filter(secureAuth),access=selected.filter(c=>ACCESS.test(c.name)),refresh=selected.filter(c=>c.name==='__Host-studio-refresh');
  if(!access.length||refresh.length!==1||!(refresh[0].expires*1000>time)||access.some(c=>!(c.expires*1000>time)||!(c.expires*1000-time>=minValidityMs)))return null;
  const names=access.map(c=>c.name);
  if(names.includes('__Host-studio-access')) {if(names.length!==1)return null;}
  else if(names.map(name=>name.slice('__Host-studio-access.'.length)).sort((a,b)=>Number(a)-Number(b)).some((number,index)=>number!==String(index)))return null;
  return selected;
}

export function readApprovedStudioProfile() {
  const file=path.join(homedir(),'.local/state/storycraft/bfl-browser.json');
  if(!existsSync(file))return null;
  let value;try{value=JSON.parse(readFileSync(file,'utf8'));}catch{throw Error('The approved Storycraft browser profile record is invalid');}
  const root=path.join(homedir(),'.api-anything/profile');
  if(value.profile_root!==root||value.profile!=='Default'||value.authorized_site!==SITE)throw Error('The Storycraft browser profile does not match the approved production profile');
  return {root,profile:'Default',source:'storycraft:dedicated-chrome',...(Object.hasOwn(value,'cdp_url')?{cdp_url:value.cdp_url}:{}),...(Object.hasOwn(value,'debugging_origin')?{debugging_origin:value.debugging_origin}:{})};
}

export function createApprovedChromeCookieReader({chooseProfile,readApprovedProfile=readApprovedStudioProfile,readPassword=()=>execFileSync('secret-tool',['lookup','application','chrome'],{encoding:'utf8',stdio:['ignore','pipe','pipe'],timeout:15000}).trim(),readDedicatedCookies,now=Date.now,minValidityMs=0}) {
  return async session=>{
    const approved=readApprovedProfile();
    if(!approved||approved.profile!=='Default'||approved.source!=='storycraft:dedicated-chrome'||!session.imports?.some(a=>a.domain===SITE&&a.source==='storycraft:dedicated-chrome'))return null;
    const previous=process.env.API_ANYTHING_BROWSER_ROOTS;
    let cookies;
    try {
      const password=readPassword();
      if(password) {
        // Adapt the SDK's existing importer: Linux Chrome v11 uses Safe Storage, not v10's fixed key.
        process.env.API_ANYTHING_BROWSER_ROOTS=JSON.stringify([{name:'Chrome',family:'chromium',root:approved.root,password,iterations:1}]);
        const profile=chooseProfile({url:ORIGIN+'/',pin:{browser:'Chrome',profile:'Default'},loginCookies:['__Host-studio-access','__Host-studio-refresh']});
        cookies=freshAuthCookies(profile?.read(),now(),minValidityMs);
      }
    } catch {}
    finally {if(previous===undefined)delete process.env.API_ANYTHING_BROWSER_ROOTS;else process.env.API_ANYTHING_BROWSER_ROOTS=previous;}
    if(cookies)return cookies;
    try {
      // Bootstrap imports this module; load its guarded CDP reader only during recovery.
      const {dedicatedCookies,studioRecordEndpoint}=await import('./studio-bootstrap.mjs');
      return freshAuthCookies(await (readDedicatedCookies??dedicatedCookies)({approved,cdpUrl:studioRecordEndpoint(approved).origin}),now(),minValidityMs);
    } catch {return null;}
  };
}

export async function ensureFreshStudioSession({sessionApi,claim,fetchImpl=fetch,now=Date.now,minValidityMs=10*60*1000,importCookies}) {
  const file=sessionApi.sessionFile(SITE),release=await claim(file,30000);
  if(!release)throw Error('Studio authentication is being refreshed by another process; nothing was sent');
  try {
    let session=sessionApi.loadSession(SITE),refreshed=false;
    let pinnedIdentity=null;
    if(session.values?.[STUDIO_IDENTITY_STATE]!==undefined) {
      try {pinnedIdentity=JSON.parse(session.values[STUDIO_IDENTITY_STATE]);}catch{}
      if(!pinnedIdentity||typeof pinnedIdentity.userId!=='string'||!pinnedIdentity.userId.trim()||typeof pinnedIdentity.workspaceId!=='string'||!pinnedIdentity.workspaceId.trim()||session.valueHosts?.[STUDIO_IDENTITY_STATE]!==SITE||session.kinds?.[STUDIO_IDENTITY_STATE]!=='credential')throw Error('Studio identity pin is invalid; complete the dedicated Studio login with scripts/studio-bootstrap.mjs before automatic recovery');
    }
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
    const mergedCookies=(previous,cookies)=>{
      // Expired chunks must not block a middleware rotation to one access cookie.
      const jar=new Map(previous.filter(c=>!authScope(c)||!(c.expires>0&&c.expires*1000<=now())).map(c=>[cookieKey(c),c]));
      for(const cookie of cookies)if(cookie.expires>0&&cookie.expires*1000<=now())jar.delete(cookieKey(cookie));else jar.set(cookieKey(cookie),cookie);
      return [...jar.values()];
    };
    const merge=cookies=>{
      const next=mergedCookies(session.cookies,cookies);
      const unchanged=next.length===session.cookies.length&&next.every((cookie,index)=>{
        const previous=session.cookies[index],keys=Object.keys(cookie);
        return keys.length===Object.keys(previous).length&&keys.every(key=>cookie[key]===previous[key]);
      });
      if(!unchanged)save({...session,cookies:next});
    };
    const responseCookies=(response,url)=>{
      const cookies=(response.headers.getSetCookie?.()??[]).map(line=>sessionApi.parseSetCookie(line,url,now())).filter(Boolean);
      if(cookies.some(c=>/^__Host-studio-/.test(c.name)&&(c.domain!==SITE||c.path!=='/'||!c.secure||!c.httpOnly)))throw Error('Studio refresh returned invalid authentication cookie scope');
      return cookies;
    };
    const takeCookies=(response,url)=>{
      const cookies=responseCookies(response,url);
      if(cookies.length)merge(cookies);
    };
    const readIdentity=async(cookies)=>{
      let response;
      const url=ORIGIN+'/api/cloud/session';
      try {response=await fetchImpl(url,{method:'GET',headers:{cookie:sessionApi.cookieHeaderFor(cookies,url),accept:'application/json'},redirect:'manual',signal:AbortSignal.timeout(45000)});}
      catch {throw Error('Studio authentication identity read failed; no private diagnostic was logged');}
      const updates=responseCookies(response,url);
      if(response.status===401){await response.body?.cancel();return {value:null,updates,cookies:mergedCookies(cookies,updates)};}
      if(response.status===403) {
        const denied=await response.json().catch(()=>null);
        if(denied?.code==='not_admitted')throw Error('BFL Studio has not admitted this signed-in account (not_admitted). Use the admitted Studio account; no generation was sent.');
        throw Error('Studio authentication identity HTTP 403');
      }
      if(response.status!==200){await response.body?.cancel();throw Error('Studio authentication identity HTTP '+response.status);}
      const value=await response.json().catch(()=>null);
      if(!value||typeof value.userId!=='string'||typeof value.workspaceId!=='string')throw Error('Studio authentication identity is invalid');
      if(pinnedIdentity&&(value.userId!==pinnedIdentity.userId||value.workspaceId!==pinnedIdentity.workspaceId))throw Error('Studio identity does not match the saved user and workspace; complete an explicit dedicated Studio login before changing accounts');
      return {value,updates,cookies:mergedCookies(cookies,updates)};
    };
    const identity=async()=>{
      const result=await readIdentity(session.cookies);
      if(result.updates.length)merge(result.updates);
      return result.value;
    };
    const importedIdentity=async()=>{
      if(!importCookies)return null;
      if(!pinnedIdentity)throw Error('Studio identity pin is missing; complete the dedicated Studio login with scripts/studio-bootstrap.mjs before automatic recovery');
      let cookies;try{cookies=await importCookies(session);}catch{return null;}
      // The ten-minute lead schedules rotation; browser recovery needs live cookies and a pinned identity check.
      cookies=freshAuthCookies(cookies,now(),0);
      if(!cookies)return null;
      const candidate=[...session.cookies.filter(c=>!authScope(c)),...cookies];
      const result=await readIdentity(candidate);
      if(result.value&&freshAuthCookies(result.cookies,now(),0)) {
        save({...session,cookies:result.cookies});
        if(state()?.fingerprint!==fingerprint(refreshCookie()))clearState();
        return result.value;
      }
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
