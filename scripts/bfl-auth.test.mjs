import test from 'node:test';
import assert from 'node:assert/strict';
import {mkdtempSync,readFileSync,writeFileSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import path from 'node:path';
import {spawn} from 'node:child_process';
import {createHash} from 'node:crypto';
import {homedir} from 'node:os';
import {pathToFileURL} from 'node:url';
import {apiAnythingDirectory} from './runtime-paths.mjs';
const {parseSetCookie}=await import(pathToFileURL(path.join(apiAnythingDirectory(),'dist/session.js')));
import * as auth from './bfl-auth.mjs';

const site='bfl-studio.preview.bfl.ai',now=()=>Date.now();
const cookie=(name,value,seconds)=>({name,value,domain:site,path:'/',secure:true,httpOnly:true,expires:now()/1000+seconds});
const identity=()=>new Response(JSON.stringify({userId:'user',workspaceId:'workspace',role:'owner',mode:'on'}),{status:200});
function pinIdentity(f,value={userId:'user',workspaceId:'workspace'}) {
  const key='__storycraft_studio_identity';
  f.state.values[key]=JSON.stringify(value);f.state.valueHosts={...f.state.valueHosts,[key]:site};f.state.kinds={...f.state.kinds,[key]:'credential'};
}
function fixture() {
  let state={cookies:[cookie('__Host-studio-access','old-access',-1),cookie('__Host-studio-refresh','old-refresh',86400),{...cookie('unrelated','preserved',86400),domain:'other.example'}],values:{setting:'keep'},valueHosts:{setting:'other.example'},kinds:{setting:'state'},source:'window',origins:['https://'+site],pages:['https://'+site+'/images'],guestCookies:['consent']};
  let writes=0,releases=0;
  const sessionApi={loadSession:()=>structuredClone(state),saveSession:(_site,value)=>{writes++;state=structuredClone(value);return value;},sessionFile:()=>'/fake/session',cookieHeaderFor:(cookies,url)=>cookies.filter(c=>c.domain===new URL(url).hostname&&c.expires*1000>now()).map(c=>c.name+'='+c.value).join('; '),parseSetCookie};
  return {sessionApi,claim:async()=>()=>{releases++;},get state(){return state;},set state(value){state=value;},get writes(){return writes;},get releases(){return releases;}};
}
function rotated() {return new Response('',{status:200,headers:[['set-cookie','__Host-studio-access=new-access; Path=/; Secure; HttpOnly; Max-Age=3600'],['set-cookie','__Host-studio-refresh=new-refresh; Path=/; Secure; HttpOnly; Max-Age=604800']]});}
const freshCookies=()=>[cookie('__Host-studio-access','new-access',3600),cookie('__Host-studio-refresh','new-refresh',86400)];
const approvedProfile=()=>({root:path.join(homedir(),'.api-anything/profile'),profile:'Default',source:'storycraft:dedicated-chrome',debugging_origin:'http://127.0.0.1:9226'});
const dedicatedImports=[{domain:site,source:'storycraft:dedicated-chrome'}];

for(const source of ['safe-storage','cdp'])test('approved '+source+' cookies with less than ten minutes of access remain eligible for identity verification',async()=>{
  const cookies=[cookie('__Host-studio-access','browser-access',484),cookie('__Host-studio-refresh','browser-refresh',601684)];let cdpReads=0;
  const reader=auth.createApprovedChromeCookieReader({readApprovedProfile:approvedProfile,readPassword:()=>source==='safe-storage'?'fake-safe-storage':'',chooseProfile:()=>({read:()=>cookies}),readDedicatedCookies:async()=>{cdpReads++;return cookies;}});
  assert.deepEqual(await reader({imports:dedicatedImports}),cookies);
  assert.equal(cdpReads,source==='cdp'?1:0);
});

test('rejected refresh recovers short-lived browser cookies and retains the same sent refresh fingerprint',async()=>{
  const f=fixture();pinIdentity(f);f.state.imports=dedicatedImports;let refreshes=0,imports=0;
  const browser=[cookie('__Host-studio-access','browser-access',484),cookie('__Host-studio-refresh','old-refresh',601684)];
  const reader=auth.createApprovedChromeCookieReader({readApprovedProfile:approvedProfile,readPassword:()=>'',chooseProfile:()=>{throw Error('unexpected');},readDedicatedCookies:async()=>{imports++;return browser;}});
  const fetchImpl=async(url,init)=>{
    assert.equal(init.method,'GET');
    if(new URL(url).pathname==='/') {refreshes++;return new Response('',{status:307,headers:[['set-cookie','__Host-studio-refresh=; Path=/; Secure; HttpOnly; Max-Age=0'],['set-cookie','__Host-studio-access=; Path=/; Secure; HttpOnly; Max-Age=0']]});}
    return init.headers.cookie.includes('browser-access')?identity():new Response('{}',{status:401});
  };
  const result=await auth.ensureFreshStudioSession({...f,fetchImpl,importCookies:reader});
  assert.equal(result.identity.userId,'user');assert.equal(refreshes,1);assert.equal(imports,1);
  const journal=f.state.values.__storycraft_studio_auth_refresh;
  assert.equal(JSON.parse(journal).fingerprint,createHash('sha256').update('old-refresh').digest('hex'));
  await auth.ensureFreshStudioSession({...f,fetchImpl,importCookies:reader});
  assert.equal(refreshes,1);assert.equal(imports,2);assert.equal(f.state.values.__storycraft_studio_auth_refresh,journal);
  assert.equal(f.state.valueHosts.__storycraft_studio_auth_refresh,site);assert.equal(f.state.kinds.__storycraft_studio_auth_refresh,'credential');
  assert.equal(f.state.cookies.find(c=>c.name==='unrelated').value,'preserved');assert.equal(f.state.values.setting,'keep');
});

test('bootstrapped short-lived access with a matching sent journal can be verified without replaying refresh',async()=>{
  const f=fixture();pinIdentity(f);f.state.cookies[0]=cookie('__Host-studio-access','browser-access',484);
  const journal=JSON.stringify({status:'sent',fingerprint:createHash('sha256').update('old-refresh').digest('hex'),startedAt:123});
  f.state.values.__storycraft_studio_auth_refresh=journal;f.state.valueHosts.__storycraft_studio_auth_refresh=site;f.state.kinds.__storycraft_studio_auth_refresh='credential';
  let reads=0,imports=0;
  const result=await auth.ensureFreshStudioSession({...f,importCookies:async()=>{imports++;return f.state.cookies;},fetchImpl:async(url,init)=>{assert.equal(init.method,'GET');assert.equal(new URL(url).pathname,'/api/cloud/session');reads++;return identity();}});
  assert.equal(result.identity.userId,'user');assert.equal(result.refreshed,false);assert.equal(reads,2);assert.equal(imports,1);assert.equal(f.state.values.__storycraft_studio_auth_refresh,journal);
});

for(const phase of ['before','during'])test('browser access expiring '+phase+' identity verification is rejected without persisting it',async()=>{
  const f=fixture();pinIdentity(f);f.state.cookies[1].expires=now()/1000-1;
  const at=now();let clock=at,checks=0;
  const browser=[{...cookie('__Host-studio-access','browser-access',484),expires:(at+(phase==='before'?0:484000))/1000},cookie('__Host-studio-refresh','browser-refresh',601684)];
  const before=structuredClone(f.state);
  await assert.rejects(auth.ensureFreshStudioSession({...f,now:()=>clock,importCookies:async()=>browser,fetchImpl:async(url,init)=>{
    assert.equal(new URL(url).pathname,'/api/cloud/session');
    if(!init.headers.cookie.includes('browser-access'))return new Response('{}',{status:401});
    checks++;clock=at+484000;return identity();
  }}),/authentication|refresh/i);
  assert.equal(checks,phase==='before'?0:1);assert.equal(f.writes,0);assert.deepEqual(f.state,before);
});

test('short-lived browser access still requires the pinned user and workspace',async()=>{
  const f=fixture();pinIdentity(f);f.state.cookies[1].expires=now()/1000-1;const before=structuredClone(f.state);let checks=0;
  await assert.rejects(auth.ensureFreshStudioSession({...f,importCookies:async()=>[cookie('__Host-studio-access','browser-access',484),cookie('__Host-studio-refresh','browser-refresh',601684)],fetchImpl:async(_url,init)=>{
    if(!init.headers.cookie.includes('browser-access'))return new Response('{}',{status:401});
    checks++;return new Response(JSON.stringify({userId:'another-user',workspaceId:'workspace'}));
  }}),/identity|account|workspace/i);
  assert.equal(checks,1);assert.equal(f.writes,0);assert.deepEqual(f.state,before);
});

test('expired access refreshes by the observed middleware GET and preserves unrelated session fields',async()=>{
  const f=fixture();let refreshes=0;
  const fetchImpl=async(url,init)=>{
    if(new URL(url).pathname==='/') {refreshes++;assert.equal(init.method,'GET');assert.equal(init.redirect,'manual');assert.equal(init.body,undefined);assert.equal(init.headers.cookie.includes('old-access'),false);assert.equal(init.headers.cookie.includes('old-refresh'),true);return rotated();}
    return init.headers.cookie.includes('new-access')?identity():new Response('{}',{status:401});
  };
  const result=await auth.ensureFreshStudioSession({...f,fetchImpl});
  assert.equal(result.refreshed,true);assert.equal(refreshes,1);assert.equal(result.identity.role,'owner');assert.equal(f.state.cookies.find(c=>c.name==='unrelated').value,'preserved');assert.equal(f.state.cookies.find(c=>c.name==='__Host-studio-refresh').value,'new-refresh');assert.equal(f.state.values.setting,'keep');assert.deepEqual(f.state.pages,['https://'+site+'/images']);assert.equal(f.releases,1);
});
test('middleware rotation from expired access chunks to one access cookie prunes only expired Studio auth cookies',async()=>{
  const f=fixture();pinIdentity(f);let refreshes=0,imports=0;
  const unrelated=[cookie('studio-preference','preserved',-60),{...cookie('__Host-studio-access.0','other-host',-60),domain:'other.example'},{...cookie('__Host-studio-access.1','other-path',-60),path:'/other'}];
  f.state.cookies=[cookie('__Host-studio-access.0','expired-zero',-60),cookie('__Host-studio-access.1','expired-one',-60),cookie('__Host-studio-refresh','old-refresh',86400),...unrelated];
  const before=structuredClone(f.state);
  const result=await auth.ensureFreshStudioSession({...f,importCookies:async()=>{imports++;return null;},fetchImpl:async(url,init)=>{
    if(new URL(url).pathname==='/') {refreshes++;assert.equal(init.headers.cookie,'__Host-studio-refresh=old-refresh');return rotated();}
    return init.headers.cookie.includes('new-access')?identity():new Response('{}',{status:401});
  }});
  assert.equal(result.refreshed,true);assert.equal(refreshes,1);assert.equal(imports,0);
  assert.deepEqual(f.state.cookies.filter(c=>c.domain===site&&c.path==='/'&&/^__Host-studio-access/.test(c.name)).map(c=>c.name),['__Host-studio-access']);
  assert.deepEqual(f.state.cookies.filter(c=>c.name==='studio-preference'||c.domain==='other.example'||c.path==='/other'),unrelated);
  assert.deepEqual(f.state.values,before.values);assert.deepEqual(f.state.valueHosts,before.valueHosts);assert.deepEqual(f.state.kinds,before.kinds);assert.deepEqual(f.state.pages,before.pages);
});
test('a valid access cookie is checked without a refresh or sealed-session mutation',async()=>{
  const f=fixture();f.state.cookies[0].expires=now()/1000+3600;let imports=0;
  const result=await auth.ensureFreshStudioSession({...f,importCookies:async()=>{imports++;return freshCookies();},fetchImpl:async url=>{assert.equal(new URL(url).pathname,'/api/cloud/session');return identity();}});
  assert.equal(result.refreshed,false);assert.equal(f.writes,0);assert.equal(f.releases,1);assert.equal(imports,0);
});

test('the initial identity must match the saved user and workspace before saving response cookies',async()=>{
  const f=fixture();pinIdentity(f,{userId:'pinned-user',workspaceId:'workspace'});f.state.cookies[0].expires=now()/1000+3600;
  const before=structuredClone(f.state);
  await assert.rejects(auth.ensureFreshStudioSession({...f,fetchImpl:async()=>new Response(JSON.stringify({userId:'user',workspaceId:'workspace'}),{headers:[['set-cookie','__Host-studio-access=wrong-account; Path=/; Secure; HttpOnly; Max-Age=3600']]})}),/identity|account|workspace/i);
  assert.equal(f.writes,0);assert.deepEqual(f.state,before);assert.equal(f.releases,1);
});

test('an unchanged identity response cookie keeps a pinned valid session read-only',async()=>{
  const f=fixture();pinIdentity(f);const line='__Host-studio-access=unchanged; Path=/; Secure; HttpOnly; Expires=Thu, 01 Jan 2099 00:00:00 GMT';
  f.state.cookies[0]=parseSetCookie(line,'https://'+site+'/',now());const before=structuredClone(f.state);
  await auth.ensureFreshStudioSession({...f,fetchImpl:async()=>new Response(JSON.stringify({userId:'user',workspaceId:'workspace'}),{headers:[['set-cookie',line]]})});
  assert.equal(f.writes,0);assert.deepEqual(f.state,before);
});

test('an admission denial remains an explicit account error without refresh or profile switching',async()=>{
  const f=fixture();let reads=0,imports=0;
  await assert.rejects(auth.ensureFreshStudioSession({...f,importCookies:async()=>{imports++;return [];},fetchImpl:async url=>{
    reads++;assert.equal(new URL(url).pathname,'/api/cloud/session');
    return new Response(JSON.stringify({error:'This account does not have access to the studio.',code:'not_admitted'}),{status:403});
  }}),/not_admitted|not admitted/i);
  assert.equal(reads,1);assert.equal(imports,0);assert.equal(f.writes,0);
});
test('near-expiry access refreshes even while identity remains valid',async()=>{
  const f=fixture();f.state.cookies[0].expires=now()/1000+120;let refreshes=0;
  const result=await auth.ensureFreshStudioSession({...f,fetchImpl:async url=>{if(new URL(url).pathname==='/'){refreshes++;return rotated();}return identity();}});
  assert.equal(result.refreshed,true);assert.equal(refreshes,1);
});
test('an ambiguous rotation is sealed before send and cannot repeat its refresh request',async()=>{
  const f=fixture();let refreshes=0;
  const fetchImpl=async url=>{if(new URL(url).pathname==='/'){refreshes++;assert.ok(Object.keys(f.state.values).some(k=>k.includes('storycraft')));throw Error('private-cookie-do-not-log');}return new Response('{}',{status:401});};
  for(let i=0;i<2;i++)await assert.rejects(auth.ensureFreshStudioSession({...f,fetchImpl}),error=>/unconfirmed|ambiguous/i.test(error.message)&&!error.message.includes('private-cookie'));
  assert.equal(refreshes,1);assert.equal(f.releases,2);
});
test('expired refresh credentials never cause a refresh request',async()=>{
  const f=fixture();f.state.cookies[1].expires=now()/1000-1;let refreshes=0;
  await assert.rejects(auth.ensureFreshStudioSession({...f,fetchImpl:async url=>{if(new URL(url).pathname==='/')refreshes++;return new Response('{}',{status:401});}}),/refresh|authentication/i);assert.equal(refreshes,0);
});
test('a server deletion is saved without resurrecting an invalid refresh cookie',async()=>{
  const f=fixture();
  await assert.rejects(auth.ensureFreshStudioSession({...f,fetchImpl:async url=>new URL(url).pathname==='/'?new Response('',{status:307,headers:[['location','/signin'],['set-cookie','__Host-studio-refresh=; Path=/; Secure; HttpOnly; Max-Age=0'],['set-cookie','__Host-studio-access=; Path=/; Secure; HttpOnly; Max-Age=0']]}):new Response('{}',{status:401})}),/authentication|refresh/i);
  assert.equal(f.state.cookies.some(c=>c.name==='__Host-studio-refresh'),false);assert.equal(f.state.cookies.find(c=>c.name==='unrelated').value,'preserved');
});
test('a legacy everyday Chrome marker cannot authorize browser cookie reads',async()=>{
  let reads=0,passwordReads=0,cdpReads=0;
  const reader=auth.createApprovedChromeCookieReader({readApprovedProfile:()=>null,readPassword:()=>{passwordReads++;return 'fake-safe-storage';},chooseProfile:()=>{reads++;return {read:freshCookies};},readDedicatedCookies:async()=>{cdpReads++;return freshCookies();}});
  assert.equal(await reader({imports:[{domain:'bfl.ai',source:'chrome:Default'}]}),null);
  assert.equal(reads,0);assert.equal(passwordReads,0);assert.equal(cdpReads,0);
});

test('the authorized dedicated profile is exclusive and never falls back to everyday Chrome',async()=>{
  let reads=0,passwordReads=0,cdpReads=0;const root=path.join(homedir(),'.api-anything/profile');
  const reader=auth.createApprovedChromeCookieReader({readApprovedProfile:approvedProfile,readPassword:()=>{passwordReads++;return 'fake-safe-storage';},readDedicatedCookies:async()=>{cdpReads++;return freshCookies();},chooseProfile:options=>{
    reads++;assert.equal(JSON.parse(process.env.API_ANYTHING_BROWSER_ROOTS)[0].root,root);assert.deepEqual(options.pin,{browser:'Chrome',profile:'Default'});
    return {read:()=>[...freshCookies(),{...cookie('foreign','private',3600),domain:'foreign.example'},cookie('unrelated','ignored',3600)]};
  }});
  for(const imports of [[],[{domain:'bfl.ai',source:'chrome:Default'}],[{domain:site,source:'chrome:Default'}],[{domain:'bfl.ai',source:'storycraft:dedicated-chrome'}]])assert.equal(await reader({imports}),null);
  assert.equal(reads,0);assert.equal(passwordReads,0);assert.equal(cdpReads,0);
  const before=process.env.API_ANYTHING_BROWSER_ROOTS;
  const result=await reader({imports:dedicatedImports});assert.deepEqual(result.map(c=>c.name),['__Host-studio-access','__Host-studio-refresh']);assert.equal(reads,1);assert.equal(cdpReads,0);assert.equal(process.env.API_ANYTHING_BROWSER_ROOTS,before);
});

for(const failure of ['password failure','empty password','profile failure','cookie read failure','incomplete family','stale access','stale refresh','missing chunk','noncanonical chunk'])test('dedicated CDP recovery is used after Safe Storage '+failure,async()=>{
  let cdpReads=0;
  const reader=auth.createApprovedChromeCookieReader({readApprovedProfile:approvedProfile,readPassword:()=>{if(failure==='password failure')throw Error('private');return failure==='empty password'?'':'fake-safe-storage';},chooseProfile:()=>{if(failure==='profile failure')throw Error('private');return {read:()=>{
    if(failure==='cookie read failure')throw Error('private');
    if(failure==='incomplete family')return [cookie('__Host-studio-access','partial',3600)];
    if(failure==='stale access')return [cookie('__Host-studio-access','stale',-1),cookie('__Host-studio-refresh','refresh',86400)];
    if(failure==='stale refresh')return [cookie('__Host-studio-access','access',3600),cookie('__Host-studio-refresh','stale',-1)];
    if(failure==='missing chunk')return [cookie('__Host-studio-access.1','partial',3600),cookie('__Host-studio-refresh','refresh',86400)];
    if(failure==='noncanonical chunk')return [cookie('__Host-studio-access.00','partial',3600),cookie('__Host-studio-refresh','refresh',86400)];
    return freshCookies();
  }};},readDedicatedCookies:async options=>{cdpReads++;assert.equal(options.cdpUrl,'http://127.0.0.1:9226');assert.equal(options.approved.root,approvedProfile().root);return freshCookies();}});
  const result=await reader({imports:dedicatedImports});assert.ok(Array.isArray(result));assert.deepEqual(result.map(c=>c.value),['new-access','new-refresh']);assert.equal(cdpReads,1);
});

test('dedicated recovery rejects unsafe or incomplete cookies returned through CDP',async()=>{
  const reader=auth.createApprovedChromeCookieReader({readApprovedProfile:approvedProfile,readPassword:()=>{throw Error('private');},chooseProfile:()=>{throw Error('unexpected');},readDedicatedCookies:async()=>[cookie('__Host-studio-access','access',3600),{...cookie('__Host-studio-refresh','refresh',86400),httpOnly:false}]});
  assert.equal(await reader({imports:dedicatedImports}),null);
});

test('an approved fresh-cookie import can recover expired refresh without a refresh request',async()=>{
  const f=fixture();pinIdentity(f);f.state.cookies[1].expires=now()/1000-1;let refreshes=0;
  const result=await auth.ensureFreshStudioSession({...f,importCookies:async()=>freshCookies(),fetchImpl:async(url,init)=>{if(new URL(url).pathname==='/')refreshes++;return init.headers.cookie.includes('new-access')?identity():new Response('{}',{status:401});}});
  assert.equal(result.identity.role,'owner');assert.equal(refreshes,0);assert.equal(f.state.cookies.find(c=>c.name==='unrelated').value,'preserved');assert.equal(f.state.values.setting,'keep');
});

test('automatic browser recovery requires a valid saved identity pin before reading cookies',async()=>{
  for(const invalid of [undefined,'not-json',JSON.stringify({userId:'',workspaceId:'workspace'}),JSON.stringify({userId:'user',workspaceId:'workspace'})]) {
    const f=fixture();f.state.cookies[1].expires=now()/1000-1;if(invalid!==undefined)f.state.values.__storycraft_studio_identity=invalid;
    const before=structuredClone(f.state);let imports=0;
    await assert.rejects(auth.ensureFreshStudioSession({...f,importCookies:async()=>{imports++;return freshCookies();},fetchImpl:async()=>new Response('{}',{status:401})}),/identity|sign.in|bootstrap/i);
    assert.equal(imports,0);assert.equal(f.writes,0);assert.deepEqual(f.state,before);
  }
});

test('identity pins require both the Studio host and credential metadata',async()=>{
  for(const field of ['valueHosts','kinds']) {
    const f=fixture();pinIdentity(f);f.state[field].__storycraft_studio_identity=field==='valueHosts'?'other.example':'state';let imports=0;
    const before=structuredClone(f.state);
    await assert.rejects(auth.ensureFreshStudioSession({...f,importCookies:async()=>{imports++;return freshCookies();},fetchImpl:async()=>identity()}),/identity pin/i);
    assert.equal(imports,0);assert.equal(f.writes,0);assert.deepEqual(f.state,before);
  }
});

for(const wrong of [{userId:'other-user',workspaceId:'workspace'},{userId:'user',workspaceId:'other-workspace'}])test('browser recovery rejects a changed '+(wrong.userId==='user'?'workspace':'user')+' without persisting candidate cookies',async()=>{
  const f=fixture();pinIdentity(f);f.state.cookies[1].expires=now()/1000-1;f.state.values.__storycraft_studio_auth_refresh=JSON.stringify({status:'sent',fingerprint:'previous-ambiguous-refresh',startedAt:123});const before=structuredClone(f.state);let checked=0;
  await assert.rejects(auth.ensureFreshStudioSession({...f,importCookies:async()=>freshCookies(),fetchImpl:async(_url,init)=>{
    if(!init.headers.cookie.includes('new-access'))return new Response('{}',{status:401});
    checked++;assert.equal(f.writes,0);assert.deepEqual(f.state,before);
    return new Response(JSON.stringify(wrong),{headers:[['set-cookie','__Host-studio-refresh=wrong-account; Path=/; Secure; HttpOnly; Max-Age=604800']]});
  }}),/identity|account|workspace/i);
  assert.equal(checked,1);assert.equal(f.writes,0);assert.deepEqual(f.state,before);
});

test('a candidate admission denial does not persist any candidate or returned cookies',async()=>{
  const f=fixture();pinIdentity(f);f.state.cookies[1].expires=now()/1000-1;const before=structuredClone(f.state);
  await assert.rejects(auth.ensureFreshStudioSession({...f,importCookies:async()=>freshCookies(),fetchImpl:async(_url,init)=>init.headers.cookie.includes('new-access')?new Response(JSON.stringify({code:'not_admitted'}),{status:403,headers:[['set-cookie','__Host-studio-refresh=denied; Path=/; Secure; HttpOnly; Max-Age=3600']]}):new Response('{}',{status:401})}),/not_admitted|not admitted/i);
  assert.equal(f.writes,0);assert.deepEqual(f.state,before);
});

test('an ambiguous refresh can recover from pinned browser cookies without replaying middleware',async()=>{
  const f=fixture();pinIdentity(f);let refreshes=0;
  const fetchImpl=async(url,init)=>{if(new URL(url).pathname==='/'){refreshes++;throw Error('unconfirmed');}return init.headers.cookie.includes('new-access')?identity():new Response('{}',{status:401});};
  await assert.rejects(auth.ensureFreshStudioSession({...f,fetchImpl}),/unconfirmed/);
  await auth.ensureFreshStudioSession({...f,fetchImpl,importCookies:async()=>freshCookies()});
  assert.equal(refreshes,1);assert.equal(f.state.cookies.find(c=>c.name==='__Host-studio-refresh').value,'new-refresh');assert.equal(f.state.values.__storycraft_studio_auth_refresh,undefined);
});

test('browser recovery preserves the sent journal when its refresh credential has not changed',async()=>{
  const f=fixture();pinIdentity(f);let refreshes=0;
  const fetchImpl=async(url,init)=>{if(new URL(url).pathname==='/'){refreshes++;throw Error('unconfirmed');}return init.headers.cookie.includes('new-access')?identity():new Response('{}',{status:401});};
  await assert.rejects(auth.ensureFreshStudioSession({...f,fetchImpl}),/unconfirmed/);
  const journal=f.state.values.__storycraft_studio_auth_refresh;
  await auth.ensureFreshStudioSession({...f,fetchImpl,importCookies:async()=>[cookie('__Host-studio-access','new-access',3600),cookie('__Host-studio-refresh','old-refresh',86400)]});
  assert.equal(refreshes,1);assert.equal(f.state.values.__storycraft_studio_auth_refresh,journal);assert.equal(f.state.valueHosts.__storycraft_studio_auth_refresh,site);assert.equal(f.state.kinds.__storycraft_studio_auth_refresh,'credential');
});

for(const [oldNames,newNames] of [[['__Host-studio-access.0','__Host-studio-access.1'],['__Host-studio-access']],[['__Host-studio-access'],['__Host-studio-access.0','__Host-studio-access.1']],[['__Host-studio-access.0','__Host-studio-access.1','__Host-studio-access.2'],['__Host-studio-access.0','__Host-studio-access.1']]])test('verified browser replacement removes obsolete access chunks for '+oldNames.length+' to '+newNames.length+' cookies',async()=>{
  const f=fixture();pinIdentity(f);f.state.cookies=[...oldNames.map((name,index)=>cookie(name,'old-'+index,-1)),cookie('__Host-studio-refresh','old-refresh',-1),cookie('studio-preference','keep',86400),{...cookie('__Host-studio-access','other-host',86400),domain:'other.example'}];
  const imported=[...newNames.map((name,index)=>cookie(name,'new-'+index,3600)),cookie('__Host-studio-refresh','new-refresh',86400),cookie('studio-preference','overwrite',86400),{...cookie('__Host-studio-access','wrong-path',3600),path:'/other'},{...cookie('__Host-studio-access','wrong-host',3600),domain:'.'+site}];
  const before=structuredClone(f.state);
  await auth.ensureFreshStudioSession({...f,importCookies:async()=>imported,fetchImpl:async(_url,init)=>{
    if(!init.headers.cookie.includes('new-0'))return new Response('{}',{status:401});
    assert.equal(f.writes,0);assert.deepEqual(f.state,before);assert.equal(init.headers.cookie.includes('wrong-host'),false);assert.equal(init.headers.cookie.includes('wrong-path'),false);assert.equal(init.headers.cookie.includes('old-'),false);return identity();
  }});
  assert.deepEqual(f.state.cookies.filter(c=>c.domain===site&&/^__Host-studio-access/.test(c.name)).map(c=>c.name),newNames);
  assert.equal(f.state.cookies.find(c=>c.name==='studio-preference').value,'keep');assert.equal(f.state.cookies.find(c=>c.domain==='other.example').value,'other-host');
});
test('parallel processes serialize rotation using the installed SDK OS lock',async t=>{
  const root=mkdtempSync(path.join(tmpdir(),'storycraft-auth-'));t.after(()=>rmSync(root,{recursive:true,force:true}));
  const state=fixture().state,file=path.join(root,'session.json'),counter=path.join(root,'refresh-count');writeFileSync(file,JSON.stringify(state));writeFileSync(counter,'0');
  const script=`import {readFileSync,writeFileSync} from 'node:fs';
import {claim} from ${JSON.stringify(pathToFileURL(path.join(apiAnythingDirectory(),'dist/lock.js')).href)};
import {parseSetCookie} from ${JSON.stringify(pathToFileURL(path.join(apiAnythingDirectory(),'dist/session.js')).href)};
import {ensureFreshStudioSession} from ${JSON.stringify(pathToFileURL(path.resolve('scripts/bfl-auth.mjs')).href)};
const file=${JSON.stringify(file)},counter=${JSON.stringify(counter)};
const sessionApi={sessionFile:()=>file,loadSession:()=>JSON.parse(readFileSync(file)),saveSession:(_s,v)=>{writeFileSync(file,JSON.stringify(v));return v;},parseSetCookie,cookieHeaderFor:c=>c.filter(c=>c.domain==='${site}'&&c.expires*1000>Date.now()).map(c=>c.name+'='+c.value).join('; ')};
const result=await ensureFreshStudioSession({sessionApi,claim,fetchImpl:async(url,init)=>{if(new URL(url).pathname==='/'){writeFileSync(counter,String(Number(readFileSync(counter))+1));await new Promise(r=>setTimeout(r,150));return new Response('',{status:200,headers:[['set-cookie','__Host-studio-access=new-access; Path=/; Secure; HttpOnly; Max-Age=3600'],['set-cookie','__Host-studio-refresh=new-refresh; Path=/; Secure; HttpOnly; Max-Age=604800']]});}return init.headers.cookie.includes('new-access')?new Response(JSON.stringify({userId:'user',workspaceId:'workspace',role:'owner',mode:'on'})):new Response('{}',{status:401});}});console.log(JSON.stringify({refreshed:result.refreshed}));`;
  const run=()=>new Promise((resolve,reject)=>{const child=spawn(process.execPath,['--input-type=module','-e',script],{stdio:['ignore','pipe','pipe']});let output='',errors='';child.stdout.on('data',c=>output+=c);child.stderr.on('data',c=>errors+=c);child.on('error',reject);child.on('exit',code=>code===0?resolve(JSON.parse(output)):reject(Error(errors)));});
  const results=await Promise.all([run(),run()]);assert.equal(readFileSync(counter,'utf8'),'1');assert.equal(results.filter(r=>r.refreshed).length,1);
});
