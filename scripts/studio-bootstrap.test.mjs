import test from 'node:test';
import assert from 'node:assert/strict';
import {studioEndpoint,dedicatedCookies,importStudioSession} from './studio-bootstrap.mjs';

const site='bfl-studio.preview.bfl.ai';
const approved={root:'/test/dedicated-profile',profile:'Default',source:'storycraft:dedicated-chrome'};
const cookie=name=>({name,value:'synthetic-only',domain:site,path:'/',secure:true,httpOnly:true});
const cookies=[cookie('__Host-studio-access'),cookie('__Host-studio-refresh')];
function browserFixture() {
  const state={reads:0,closed:0,detached:0,connections:0};
  const browser={newBrowserCDPSession:async()=>({send:async()=>({processInfo:[{type:'browser',id:123}]}),detach:async()=>{state.detached++;}}),contexts:()=>[{cookies:async url=>{assert.equal(url,'https://'+site+'/');state.reads++;return [...cookies,{...cookie('__Host-studio-access'),domain:'bfl.ai'},cookie('unrelated'),{...cookie('__Host-studio-refresh'),path:'/other'}];}}],close:async()=>{state.closed++;}};
  return {state,options:{approved,cdpUrl:'http://127.0.0.1:9226',uid:1000,connect:async()=>{state.connections++;return browser;},readProcess:()=>({uid:1000,argv:['chrome','--user-data-dir='+approved.root,'--remote-debugging-port=9226']})}};
}
test('bootstrap rejects non-loopback and credential-bearing CDP endpoints',()=>{
  for(const url of ['https://127.0.0.1:9226','http://example.com:9226','http://127.0.0.1:9226/json','http://user@127.0.0.1:9226','http://127.0.0.1:9226/?secret=1'])assert.throws(()=>studioEndpoint(url));
  assert.equal(studioEndpoint('http://127.0.0.1:9226').origin,'http://127.0.0.1:9226');
});
test('missing approval cannot connect to a browser',async()=>{
  const f=browserFixture();await assert.rejects(dedicatedCookies({...f.options,approved:null}));assert.equal(f.state.connections,0);
});
test('another process owner, profile root, profile name or port cannot expose cookies',async()=>{
  for(const record of [{uid:2000,argv:['chrome','--user-data-dir='+approved.root,'--remote-debugging-port=9226']},{uid:1000,argv:['chrome','--user-data-dir=/test/everyday','--remote-debugging-port=9226']},{uid:1000,argv:['chrome','--user-data-dir='+approved.root,'--remote-debugging-port=9226','--profile-directory=Profile 1']},{uid:1000,argv:['chrome','--user-data-dir='+approved.root,'--remote-debugging-port=9222']}]){
    const f=browserFixture();await assert.rejects(dedicatedCookies({...f.options,readProcess:()=>record}),/another browser profile/);assert.equal(f.state.reads,0);assert.equal(f.state.closed,1);
  }
});
test('verified dedicated CDP reads only the exact Studio auth cookies and disconnects',async()=>{
  const f=browserFixture();assert.deepEqual(await dedicatedCookies(f.options),cookies);assert.deepEqual(f.state,{reads:1,closed:1,detached:1,connections:1});
});
function sessionFixture() {
  const calls=[];const old={cookies:[{name:'keep',domain:'other.example',path:'/',value:'test-setting'}],values:{setting:'preserve'},imports:[{domain:'other.example',source:'keep'}],source:'old'};
  let saved;const sessionApi={sessionFile:()=>'/test/sealed-session',withLock:(_path,fn)=>{calls.push('lock');return fn();},loadSession:()=>old,saveSession:(_site,value)=>{calls.push('save');saved=value;}};
  return {calls,old,sessionApi,get saved(){return saved;}};
}
test('admission failure cannot alter the sealed session',async()=>{
  for(const verifyIdentity of [async()=>{throw Error('HTTP403');},async()=>({userId:'test-user',workspaceId:'test-workspace',mode:'on',role:'viewer'})]){
    const f=sessionFixture();await assert.rejects(importStudioSession({cookies,approved,sessionApi:f.sessionApi,verifyIdentity}));assert.deepEqual(f.calls,[]);assert.equal(f.saved,undefined);
  }
});
test('successful bootstrap verifies before saving and preserves unrelated session state',async()=>{
  const f=sessionFixture();
  const result=await importStudioSession({cookies:[...cookies,cookie('unrelated')],approved,sessionApi:f.sessionApi,verifyIdentity:async selected=>{assert.deepEqual(selected,cookies);f.calls.push('verify');return {userId:'test-user',workspaceId:'test-workspace',role:'owner',mode:'on'};}});
  assert.deepEqual(f.calls,['verify','lock','save']);assert.deepEqual(f.saved.values,f.old.values);assert.deepEqual(f.saved.cookies[0],f.old.cookies[0]);assert.equal(f.saved.imports.length,2);assert.equal(f.saved.source,approved.source);assert.equal(result.generation_posts,0);assert.equal(result.session_saved,true);
});
test('check-only qualification never reads or writes the sealed session',async()=>{
  const f=sessionFixture();const result=await importStudioSession({cookies,approved,sessionApi:f.sessionApi,checkOnly:true,verifyIdentity:async()=>({userId:'test-user',workspaceId:'test-workspace',role:'owner',mode:'on'})});assert.deepEqual(f.calls,[]);assert.equal(result.session_saved,false);
});
