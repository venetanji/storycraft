import test from 'node:test';
import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import {mkdtempSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {pathToFileURL} from 'node:url';
import {createServer} from 'node:net';
import {apiAnythingDirectory} from './runtime-paths.mjs';
import {STUDIO_IDENTITY_STATE} from './bfl-auth.mjs';
import {studioEndpoint,studioRecordEndpoint,connectStudioCdp,processOwnsEndpoint,dedicatedCookies,importStudioSession} from './studio-bootstrap.mjs';

const site='bfl-studio.preview.bfl.ai';
const approved={root:'/test/dedicated-profile',profile:'Default',source:'storycraft:dedicated-chrome'};
const cookie=name=>({name,value:'synthetic-only',domain:site,path:'/',secure:true,httpOnly:true});
const cookies=[cookie('__Host-studio-access'),cookie('__Host-studio-refresh')];
const sealApi={sealing:()=>({sealed:true})};
function browserFixture() {
  const state={reads:0,closed:0,detached:0,connections:0};
  const browser={send:async(method,params={},session)=>{
    if(method==='SystemInfo.getProcessInfo')return {processInfo:[{type:'browser',id:123}]};
    if(method==='Target.getBrowserContexts')return {browserContextIds:[]};
    if(method==='Target.getTargets')return {targetInfos:[{type:'page',targetId:'studio',url:'https://'+site+'/apps/image'}]};
    if(method==='Target.attachToTarget'){assert.deepEqual(params,{targetId:'studio',flatten:true});return {sessionId:'synthetic-session'};}
    if(method==='Network.getCookies'){assert.deepEqual(params,{urls:['https://'+site+'/']});assert.equal(session,'synthetic-session');state.reads++;return {cookies:[...cookies,{...cookie('__Host-studio-access'),domain:'bfl.ai'},cookie('unrelated'),{...cookie('__Host-studio-refresh'),path:'/other'}]};}
    if(method==='Target.detachFromTarget'){state.detached++;return {};}
    assert.fail('Unexpected browser mutation or instrumentation: '+method);
  },close:async()=>{state.closed++;}};
  return {state,options:{approved,cdpUrl:'http://127.0.0.1:9226',uid:1000,ownsListener:()=>true,connect:async()=>{state.connections++;return browser;},readProcess:()=>({uid:1000,argv:['chrome','--user-data-dir='+approved.root,'--remote-debugging-port=9226']})}};
}
test('bootstrap rejects non-loopback and credential-bearing CDP endpoints',()=>{
  for(const url of ['https://127.0.0.1:9226','http://example.com:9226','http://127.0.0.1:9226/json','http://user@127.0.0.1:9226','http://127.0.0.1:9226/?secret=1'])assert.throws(()=>studioEndpoint(url));
  assert.equal(studioEndpoint('http://127.0.0.1:9226').origin,'http://127.0.0.1:9226');
});
test('legacy debugging_origin records reuse the guarded dedicated-browser cookie reader without mutation',async()=>{
  const record=Object.freeze({profile_root:approved.root,profile:'Default',authorized_site:site,debugging_origin:'http://127.0.0.1:9226',owner:'existing-record'});
  const previous=JSON.stringify(record),f=browserFixture();
  const endpoint=studioRecordEndpoint(record);
  assert.equal(endpoint.origin,'http://127.0.0.1:9226');
  assert.deepEqual(await dedicatedCookies({...f.options,cdpUrl:endpoint.origin}),cookies);
  assert.deepEqual(f.state,{reads:1,closed:1,detached:1,connections:1});
  assert.equal(JSON.stringify(record),previous);
});
test('record compatibility rejects unsafe legacy endpoints and never falls back from an invalid cdp_url',()=>{
  for(const value of ['http://example.com:9226','http://localhost:9226','http://0.0.0.0:9226','https://127.0.0.1:9226','http://user@127.0.0.1:9226','http://127.0.0.1:9226/json','http://127.0.0.1:9226/?secret=1']){
    assert.throws(()=>studioRecordEndpoint({debugging_origin:value}),/loopback/);
    assert.throws(()=>studioRecordEndpoint({cdp_url:value,debugging_origin:'http://127.0.0.1:9226'}),/loopback/);
  }
  assert.throws(()=>studioRecordEndpoint({cdp_url:'',debugging_origin:'http://127.0.0.1:9226'}));
  assert.throws(()=>studioRecordEndpoint({cdp_url:null,debugging_origin:'http://127.0.0.1:9226'}));
  assert.throws(()=>studioRecordEndpoint({cdp_url:'http://127.0.0.1:9226',debugging_origin:'http://example.com:9226'}),/loopback/);
});
test('dual endpoint records must identify the same normalized loopback origin',()=>{
  assert.equal(studioRecordEndpoint({cdp_url:'http://127.0.0.1:9226'}).origin,'http://127.0.0.1:9226');
  assert.equal(studioRecordEndpoint({cdp_url:'http://127.0.0.1:9226/',debugging_origin:'http://127.0.0.1:9226'}).origin,'http://127.0.0.1:9226');
  assert.equal(studioRecordEndpoint({cdp_url:'http://[::1]:9226'}).origin,'http://[::1]:9226');
  for(const debugging_origin of ['http://127.0.0.1:9227','http://[::1]:9226'])assert.throws(()=>studioRecordEndpoint({cdp_url:'http://127.0.0.1:9226',debugging_origin}),/conflict/);
});
test('CDP discovery cannot redirect or open a different WebSocket endpoint',async()=>{
  for(const endpoint of ['ws://other.example:9226/devtools/browser/test','ws://127.0.0.1:9227/devtools/browser/test','wss://127.0.0.1:9226/devtools/browser/test','ws://user@127.0.0.1:9226/devtools/browser/test','ws://127.0.0.1:9226/devtools/browser/test?secret=1']) {
    await assert.rejects(connectStudioCdp('http://127.0.0.1:9226',{
      fetchImpl:async(url,options)=>{assert.equal(url,'http://127.0.0.1:9226/json/version');assert.equal(options.redirect,'error');return {ok:true,json:async()=>({webSocketDebuggerUrl:endpoint})};},
      WebSocketImpl:class {constructor(){assert.fail('Unapproved endpoint connected');}},
    }),/loopback/);
  }
});
test('raw CDP transport bounds reads, redacts errors and disconnects without closing pages',async()=>{
  const commands=[];
  class Socket extends EventTarget {
    constructor(){super();queueMicrotask(()=>this.dispatchEvent(new Event('open')));}
    send(text){const request=JSON.parse(text);commands.push(request);if(request.method==='hang')return;queueMicrotask(()=>this.dispatchEvent(new MessageEvent('message',{data:JSON.stringify({id:request.id,...(request.method==='bad'?{error:{message:'synthetic-private-cookie'}}:{result:{ok:true}})})})));}
    close(){this.dispatchEvent(new Event('close'));}
  }
  const cdp=await connectStudioCdp('http://127.0.0.1:9226',{timeout:20,WebSocketImpl:Socket,fetchImpl:async()=>({ok:true,json:async()=>({webSocketDebuggerUrl:'ws://127.0.0.1:9226/devtools/browser/test'})})});
  assert.deepEqual(await cdp.send('read',{},'session'),{ok:true});
  await assert.rejects(cdp.send('bad'),error=>!error.message.includes('synthetic-private-cookie'));
  await assert.rejects(cdp.send('hang'),/timed out/);
  cdp.close();
  assert.deepEqual(commands.map(c=>c.method),['read','bad','hang']);
  assert.equal(commands[0].sessionId,'session');
});
test('missing approval cannot connect to a browser',async()=>{
  const f=browserFixture();await assert.rejects(dedicatedCookies({...f.options,approved:null}));assert.equal(f.state.connections,0);
});
test('another process owner, profile root, profile name or port cannot expose cookies',async()=>{
  for(const record of [{uid:2000,argv:['chrome','--user-data-dir='+approved.root,'--remote-debugging-port=9226']},{uid:1000,argv:['chrome','--user-data-dir=/test/everyday','--remote-debugging-port=9226']},{uid:1000,argv:['chrome','--user-data-dir='+approved.root,'--remote-debugging-port=9226','--profile-directory=Profile 1']},{uid:1000,argv:['chrome','--user-data-dir='+approved.root,'--remote-debugging-port=9222']}]){
    const f=browserFixture();await assert.rejects(dedicatedCookies({...f.options,readProcess:()=>record}),/another browser profile/);assert.equal(f.state.reads,0);assert.equal(f.state.closed,1);
  }
});
test('a single plain flattened Chrome title still verifies the dedicated process before cookie access',async()=>{
  const command='/opt/google/chrome/chrome --ozone-platform=wayland --user-data-dir='+approved.root+' --profile-directory=Default --remote-debugging-port=9226';
  for(const argv of [[command],[command,'']]){
    const f=browserFixture();
    assert.deepEqual(await dedicatedCookies({...f.options,readProcess:()=>({uid:1000,argv})}),cookies);
    assert.deepEqual(f.state,{reads:1,closed:1,detached:1,connections:1});
  }
});
test('normal NUL-separated security flags retain separate-value argument boundaries',async()=>{
  const f=browserFixture();
  const argv=['chrome','--user-data-dir',approved.root,'--profile-directory','Default','--remote-debugging-port','9226','--user-agent=synthetic spaced value',''];
  assert.deepEqual(await dedicatedCookies({...f.options,readProcess:()=>({uid:1000,argv})}),cookies);
  assert.deepEqual(f.state,{reads:1,closed:1,detached:1,connections:1});
});
test('duplicate security flags and ambiguous flattened titles cannot expose cookies',async()=>{
  const required=['--user-data-dir='+approved.root,'--profile-directory=Default','--remote-debugging-port=9226'];
  const command='chrome '+required.join(' ');
  for(const argv of [
    ['chrome',...required,'--user-data-dir=/test/everyday'],
    ['chrome',...required,'--profile-directory','Default'],
    ['chrome',...required,'--remote-debugging-port','9226'],
    [command+' --user-data-dir='+approved.root,''],
    ['chrome "'+required[0]+'" '+required.slice(1).join(' '),''],
    [command+'\\',''],
    [command+'\n',''],
    [command.replace('chrome ','chrome\t'),''],
    [command.replace('chrome ','chrome  '),''],
    [command,...required],
    ['chrome',...required,'--','--user-data-dir=/test/everyday'],
    ['chrome',...required,'--profile-directory='],
    ['chrome','--user-data-dir','--remote-debugging-port=9226'],
  ]){
    const f=browserFixture();
    await assert.rejects(dedicatedCookies({...f.options,readProcess:()=>({uid:1000,argv})}),/ambiguous/);
    assert.equal(f.state.reads,0);assert.equal(f.state.closed,1);
  }
  for(const command of ['chrome --user-data-dir=/test/everyday --remote-debugging-port=9226','chrome --user-data-dir='+approved.root+' --profile-directory=Other --remote-debugging-port=9226']){
    const f=browserFixture();
    await assert.rejects(dedicatedCookies({...f.options,readProcess:()=>({uid:1000,argv:[command,'']})}),/another browser profile/);
    assert.equal(f.state.reads,0);assert.equal(f.state.closed,1);
  }
});
test('verified dedicated CDP reads only the exact Studio auth cookies and disconnects',async()=>{
  const f=browserFixture();assert.deepEqual(await dedicatedCookies(f.options),cookies);assert.deepEqual(f.state,{reads:1,closed:1,detached:1,connections:1});
});
test('a reported browser PID must actually own the loopback listening socket',async()=>{
  const f=browserFixture();await assert.rejects(dedicatedCookies({...f.options,ownsListener:()=>false}),/listener/);
  assert.equal(f.state.reads,0);assert.equal(f.state.closed,1);
});
test('Linux listener ownership uses actual process socket descriptors',async()=>{
  const server=createServer();
  await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
  try {
    const endpoint=studioEndpoint('http://127.0.0.1:'+server.address().port);
    assert.equal(processOwnsEndpoint(process.pid,endpoint),true);
    assert.equal(processOwnsEndpoint(2147483647,endpoint),false);
  } finally {await new Promise(resolve=>server.close(resolve));}
});
function sessionFixture() {
  const calls=[];const old={cookies:[{name:'keep',domain:'other.example',path:'/',value:'test-setting'}],values:{setting:'preserve'},valueHosts:{setting:'other.example'},kinds:{setting:'credential'},imports:[{domain:'other.example',source:'keep'}],source:'old'};
  let saved;const sessionApi={sessionFile:()=>'/test/sealed-session',withLock:(_path,fn)=>{calls.push('lock');return fn();},loadSession:()=>{calls.push('load');return old;},saveSession:(_site,value)=>{calls.push('save');saved=value;}};
  return {calls,old,sessionApi,get saved(){return saved;}};
}
test('admission failure cannot alter the sealed session',async()=>{
  for(const verifyIdentity of [async()=>{throw Error('HTTP403');},async()=>({userId:'test-user',workspaceId:'test-workspace',mode:'on',role:'viewer'})]){
    const f=sessionFixture();await assert.rejects(importStudioSession({cookies,approved,sessionApi:f.sessionApi,verifyIdentity}));assert.deepEqual(f.calls,[]);assert.equal(f.saved,undefined);
  }
});
test('successful bootstrap verifies before saving and preserves unrelated session state',async()=>{
  const f=sessionFixture();
  const result=await importStudioSession({cookies:[...cookies,cookie('unrelated')],approved,sessionApi:f.sessionApi,sealApi,verifyIdentity:async selected=>{assert.deepEqual(selected,cookies);f.calls.push('verify');return {userId:'test-user',workspaceId:'test-workspace',role:'owner',mode:'on'};}});
  assert.deepEqual(f.calls,['verify','lock','load','save']);
  assert.deepEqual(f.saved.values,{...f.old.values,[STUDIO_IDENTITY_STATE]:JSON.stringify({userId:'test-user',workspaceId:'test-workspace'})});
  assert.deepEqual(f.saved.valueHosts,{...f.old.valueHosts,[STUDIO_IDENTITY_STATE]:site});
  assert.deepEqual(f.saved.kinds,{...f.old.kinds,[STUDIO_IDENTITY_STATE]:'credential'});
  assert.deepEqual(f.old.values,{setting:'preserve'});assert.deepEqual(f.old.valueHosts,{setting:'other.example'});assert.deepEqual(f.old.kinds,{setting:'credential'});
  assert.deepEqual(f.saved.cookies[0],f.old.cookies[0]);assert.equal(f.saved.imports.length,2);assert.equal(f.saved.source,approved.source);assert.equal(result.generation_posts,0);assert.equal(result.session_saved,true);
});
test('encryption failure cannot load or overwrite a previously pinned identity',async()=>{
  const f=sessionFixture();f.old.values[STUDIO_IDENTITY_STATE]=JSON.stringify({userId:'old-user',workspaceId:'old-workspace'});
  const previous=JSON.stringify(f.old);
  await assert.rejects(importStudioSession({cookies,approved,sessionApi:f.sessionApi,sealApi:{sealing:()=>({sealed:false})},verifyIdentity:async()=>{f.calls.push('verify');return {userId:'new-user',workspaceId:'new-workspace',role:'owner',mode:'on'};}}),/encryption/);
  assert.deepEqual(f.calls,['verify','lock']);assert.equal(f.saved,undefined);assert.equal(JSON.stringify(f.old),previous);
});
test('check-only qualification never reads or writes the sealed session',async()=>{
  const f=sessionFixture();const result=await importStudioSession({cookies,approved,sessionApi:f.sessionApi,checkOnly:true,verifyIdentity:async()=>({userId:'test-user',workspaceId:'test-workspace',role:'owner',mode:'on'})});assert.deepEqual(f.calls,[]);assert.equal(result.session_saved,false);
});
test('bootstrap replaces obsolete auth chunks while preserving other cookie scope',async()=>{
  for(const oldNames of [['__Host-studio-access.0','__Host-studio-access.1'],['__Host-studio-access']]) {
    const f=sessionFixture();f.old.cookies.push(...oldNames.map(cookie),{...cookie('__Host-studio-access'),domain:'other.example'});
    const current=oldNames.length===1?[cookie('__Host-studio-access.0'),cookie('__Host-studio-refresh')]:cookies;
    await importStudioSession({cookies:current,approved,sessionApi:f.sessionApi,sealApi,verifyIdentity:async()=>({userId:'u',workspaceId:'w',mode:'on',role:'owner'})});
    assert.deepEqual(f.saved.cookies.filter(c=>c.domain===site),current);
    assert.equal(f.saved.cookies.filter(c=>c.domain==='other.example').length,2);
  }
});
test('bootstrap refuses SDK plaintext fallback and writes only sealed 0600 sessions',()=>{
  const directory=mkdtempSync(join(tmpdir(),'storycraft-bootstrap-'));
  try {
    for(const passphrase of ['', 'synthetic-test-key-only']) {
      const code=`
        import assert from 'node:assert/strict';
        import {existsSync,readFileSync,statSync} from 'node:fs';
        import {importStudioSession} from ${JSON.stringify(import.meta.url.replace('studio-bootstrap.test.mjs','studio-bootstrap.mjs'))};
        import * as sessionApi from ${JSON.stringify(pathToFileURL(join(apiAnythingDirectory(),'dist/session.js')).href)};
        import * as sealApi from ${JSON.stringify(pathToFileURL(join(apiAnythingDirectory(),'dist/seal.js')).href)};
        sealApi.setKeyStore(null);
        const options={cookies:${JSON.stringify(cookies)},approved:${JSON.stringify(approved)},sessionApi,sealApi,verifyIdentity:async()=>({userId:'u',workspaceId:'w',role:'owner',mode:'on'})};
        const file=sessionApi.sessionFile(${JSON.stringify(site)});
        if(!process.env.API_ANYTHING_KEY) {
          await assert.rejects(importStudioSession(options),/encrypt|seal/i);
          assert.equal(existsSync(file),false);
        } else {
          assert.equal((await importStudioSession(options)).session_saved,true);
          assert.ok(sealApi.isSealedText(readFileSync(file,'utf8')));
          assert.equal(statSync(file).mode&0o777,0o600);
          const stored=sessionApi.loadSession(${JSON.stringify(site)}),identityKey=${JSON.stringify(STUDIO_IDENTITY_STATE)};
          assert.deepEqual(stored.cookies,options.cookies);
          assert.deepEqual(JSON.parse(stored.values[identityKey]),{userId:'u',workspaceId:'w'});
          assert.equal(stored.valueHosts[identityKey],${JSON.stringify(site)});
          assert.equal(stored.kinds[identityKey],'credential');
        }
      `;
      const run=spawnSync(process.execPath,['--input-type=module','--eval',code],{encoding:'utf8',env:{...process.env,API_ANYTHING_HOME:join(directory,passphrase?'sealed':'unsealed'),API_ANYTHING_KEY:passphrase,API_ANYTHING_PLAINTEXT:'1'}});
      assert.equal(run.status,0,run.stderr);
    }
  } finally {rmSync(directory,{recursive:true,force:true});}
});
