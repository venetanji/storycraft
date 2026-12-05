import test from 'node:test';
import assert from 'node:assert/strict';
import {mkdtempSync,readFileSync,writeFileSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import path from 'node:path';
import {spawn} from 'node:child_process';
import {homedir} from 'node:os';
import {pathToFileURL} from 'node:url';
import {apiAnythingDirectory} from './runtime-paths.mjs';
const {parseSetCookie}=await import(pathToFileURL(path.join(apiAnythingDirectory(),'dist/session.js')));
import * as auth from './bfl-auth.mjs';

const site='bfl-studio.preview.bfl.ai',now=()=>Date.now();
const cookie=(name,value,seconds)=>({name,value,domain:site,path:'/',secure:true,httpOnly:true,expires:now()/1000+seconds});
const identity=()=>new Response(JSON.stringify({userId:'user',workspaceId:'workspace',role:'owner',mode:'on'}),{status:200});
function fixture() {
  let state={cookies:[cookie('__Host-studio-access','old-access',-1),cookie('__Host-studio-refresh','old-refresh',86400),{...cookie('unrelated','preserved',86400),domain:'other.example'}],values:{setting:'keep'},source:'window',origins:['https://'+site],pages:['https://'+site+'/images'],guestCookies:['consent']};
  let writes=0,releases=0;
  const sessionApi={loadSession:()=>structuredClone(state),saveSession:(_site,value)=>{writes++;state=structuredClone(value);return value;},sessionFile:()=>'/fake/session',cookieHeaderFor:(cookies,url)=>cookies.filter(c=>c.domain===new URL(url).hostname&&c.expires*1000>now()).map(c=>c.name+'='+c.value).join('; '),parseSetCookie};
  return {sessionApi,claim:async()=>()=>{releases++;},get state(){return state;},set state(value){state=value;},get writes(){return writes;},get releases(){return releases;}};
}
function rotated() {return new Response('',{status:200,headers:[['set-cookie','__Host-studio-access=new-access; Path=/; Secure; HttpOnly; Max-Age=3600'],['set-cookie','__Host-studio-refresh=new-refresh; Path=/; Secure; HttpOnly; Max-Age=604800']]});}

test('expired access refreshes by the observed middleware GET and preserves unrelated session fields',async()=>{
  const f=fixture();let refreshes=0;
  const fetchImpl=async(url,init)=>{
    if(new URL(url).pathname==='/') {refreshes++;assert.equal(init.method,'GET');assert.equal(init.redirect,'manual');assert.equal(init.body,undefined);assert.equal(init.headers.cookie.includes('old-access'),false);assert.equal(init.headers.cookie.includes('old-refresh'),true);return rotated();}
    return init.headers.cookie.includes('new-access')?identity():new Response('{}',{status:401});
  };
  const result=await auth.ensureFreshStudioSession({...f,fetchImpl});
  assert.equal(result.refreshed,true);assert.equal(refreshes,1);assert.equal(result.identity.role,'owner');assert.equal(f.state.cookies.find(c=>c.name==='unrelated').value,'preserved');assert.equal(f.state.cookies.find(c=>c.name==='__Host-studio-refresh').value,'new-refresh');assert.equal(f.state.values.setting,'keep');assert.deepEqual(f.state.pages,['https://'+site+'/images']);assert.equal(f.releases,1);
});
test('a valid access cookie is checked without a refresh or sealed-session mutation',async()=>{
  const f=fixture();f.state.cookies[0].expires=now()/1000+3600;
  const result=await auth.ensureFreshStudioSession({...f,fetchImpl:async url=>{assert.equal(new URL(url).pathname,'/api/cloud/session');return identity();}});
  assert.equal(result.refreshed,false);assert.equal(f.writes,0);assert.equal(f.releases,1);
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
test('browser import reads only the previously approved pinned BFL profile',async()=>{
  let reads=0,passwordReads=0;
  const reader=auth.createApprovedChromeCookieReader({readApprovedProfile:()=>null,readPassword:()=>{passwordReads++;return 'fake-safe-storage';},chooseProfile:options=>{reads++;assert.deepEqual(options.pin,{browser:'Chrome',profile:'Default'});return {read:()=>[cookie('__Host-studio-access','new-access',3600),{...cookie('foreign','private',3600),domain:'foreign.example'}]};}});
  assert.equal(await reader({imports:[]}),null);assert.equal(reads,0);assert.equal(passwordReads,0);
  const before=process.env.API_ANYTHING_BROWSER_ROOTS;
  const result=await reader({imports:[{domain:'bfl.ai',source:'chrome:Default'}]});assert.equal(result.length,1);assert.equal(result[0].name,'__Host-studio-access');assert.equal(reads,1);assert.equal(process.env.API_ANYTHING_BROWSER_ROOTS,before);
});

test('the authorized dedicated profile is exclusive and never falls back to everyday Chrome',async()=>{
  let reads=0;const root=path.join(homedir(),'.api-anything/profile');
  const reader=auth.createApprovedChromeCookieReader({readApprovedProfile:()=>({root,profile:'Default',source:'storycraft:dedicated-chrome'}),readPassword:()=> 'fake-safe-storage',chooseProfile:options=>{
    reads++;assert.equal(JSON.parse(process.env.API_ANYTHING_BROWSER_ROOTS)[0].root,root);assert.deepEqual(options.pin,{browser:'Chrome',profile:'Default'});
    return {read:()=>[cookie('__Host-studio-access','dedicated-access',3600)]};
  }});
  assert.equal(await reader({imports:[{domain:'bfl.ai',source:'chrome:Default'}]}),null);assert.equal(reads,0);
  const result=await reader({imports:[{domain:site,source:'storycraft:dedicated-chrome'}]});assert.equal(reads,1);assert.equal(result[0].value,'dedicated-access');
});
test('an approved fresh-cookie import can recover expired refresh without a refresh request',async()=>{
  const f=fixture();f.state.cookies[1].expires=now()/1000-1;let refreshes=0;
  const result=await auth.ensureFreshStudioSession({...f,importCookies:async()=>[cookie('__Host-studio-access','new-access',3600),cookie('__Host-studio-refresh','new-refresh',86400)],fetchImpl:async(url,init)=>{if(new URL(url).pathname==='/')refreshes++;return init.headers.cookie.includes('new-access')?identity():new Response('{}',{status:401});}});
  assert.equal(result.identity.role,'owner');assert.equal(refreshes,0);assert.equal(f.state.cookies.find(c=>c.name==='unrelated').value,'preserved');assert.equal(f.state.values.setting,'keep');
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
