import test from 'node:test';
import assert from 'node:assert/strict';
import {spawn,spawnSync} from 'node:child_process';
import {once} from 'node:events';
import {mkdtempSync,mkdirSync,copyFileSync,writeFileSync,readFileSync,rmSync,existsSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {fileURLToPath} from 'node:url';

async function fixture(held=false,windows=[]) {
  const root=mkdtempSync(join(tmpdir(),'storycraft-launch-'));
  const app=join(root,'app with spaces'),bin=join(root,'bin'),runtime=join(root,'run');
  for(const path of [join(app,'scripts'),bin,runtime])mkdirSync(path,{recursive:true});
  const launcher=join(app,'scripts/launch-storycraft'),calls=join(root,'calls.jsonl');
  copyFileSync(fileURLToPath(new URL('./launch-storycraft',import.meta.url)),launcher);
  const stub=`#!/usr/bin/env node
import fs from 'node:fs';
import path from 'node:path';
const tool=path.basename(process.argv[1]),args=process.argv.slice(2);
fs.appendFileSync(process.env.STORYCRAFT_TEST_CALLS,JSON.stringify({tool,args,cwd:process.cwd(),data:process.env.STORYCRAFT_DATA_DIR})+'\\n');
if(tool==='hyprctl') {
  if(args.includes('clients'))process.stdout.write(process.env.STORYCRAFT_TEST_WINDOWS);
  else if(process.env.STORYCRAFT_TEST_FOCUS_FAIL==='1')process.exitCode=1;
} else if(tool==='cargo-stub'&&process.env.STORYCRAFT_TEST_CARGO_FAIL==='1') {console.error('Synthetic build failure');process.exitCode=1;}
`;
  for(const name of ['hyprctl','notify-send','cargo-stub'])writeFileSync(join(bin,name),stub,{mode:0o755});
  const env={...process.env,PATH:bin+':'+process.env.PATH,XDG_RUNTIME_DIR:runtime,XDG_STATE_HOME:join(root,'state'),STORYCRAFT_DATA_DIR:join(root,'workspace'),STORYCRAFT_CARGO:join(bin,'cargo-stub'),STORYCRAFT_TEST_CALLS:calls,STORYCRAFT_TEST_WINDOWS:JSON.stringify(windows)};
  let owner;
  if(held) {
    owner=spawn('bash',['-c','exec 9>"$XDG_RUNTIME_DIR/storycraft.lock"; flock -n 9 || exit 1; printf "held\\n"; read -r release'],{env,stdio:['pipe','pipe','pipe']});
    await once(owner.stdout,'data');
  }
  return {app,root,env,run(args=[]) {return spawnSync('bash',[launcher,...args],{env,encoding:'utf8',timeout:5000});},calls(){return existsSync(calls)?readFileSync(calls,'utf8').trim().split('\n').filter(Boolean).map(JSON.parse):[];},async close(){if(owner){const ended=once(owner,'exit');owner.stdin.end('release\n');await ended;}rmSync(root,{recursive:true,force:true});}};
}

test('a second launch focuses the existing exact Storycraft window without building or alerting',async()=>{
  const f=await fixture(true,[{class:'storycraft-qa',mapped:true,address:'0x111'},{class:'storycraft',mapped:true,address:'0xabc123'}]);
  try {const result=f.run();assert.equal(result.status,0,result.stderr);const calls=f.calls();assert.equal(calls.filter(c=>c.tool==='cargo-stub').length,0);assert.equal(calls.filter(c=>c.tool==='notify-send').length,0);assert.ok(calls.some(c=>c.tool==='hyprctl'&&c.args[0]==='dispatch'&&c.args[1]==='hl.dsp.focus({ window = "address:0xabc123" })'));}finally{await f.close();}
});

test('a starting owner with no mapped window never launches a duplicate process',async()=>{
  const f=await fixture(true,[]);
  try {const result=f.run();assert.equal(result.status,0,result.stderr);assert.equal(f.calls().filter(c=>c.tool==='cargo-stub').length,0);assert.equal(f.calls().filter(c=>c.tool==='hyprctl'&&c.args[0]==='dispatch').length,0);assert.ok(f.calls().some(c=>c.tool==='notify-send'));}finally{await f.close();}
});

test('invalid compositor addresses cannot become dispatcher expressions',async()=>{
  const f=await fixture(true,[{class:'storycraft',mapped:true,address:'0xabc" }); unsafe()'}]);
  try {const result=f.run();assert.equal(result.status,0,result.stderr);assert.equal(f.calls().filter(c=>c.tool==='hyprctl'&&c.args[0]==='dispatch').length,0);assert.equal(f.calls().filter(c=>c.tool==='cargo-stub').length,0);}finally{await f.close();}
});

test('a first launch retains fresh-source Cargo invocation, workspace and literal arguments',async()=>{
  const f=await fixture();
  try {const result=f.run(['--check-project','/tmp/project with spaces.json']);assert.equal(result.status,0,result.stderr);const cargo=f.calls().find(c=>c.tool==='cargo-stub');assert.ok(cargo);assert.equal(cargo.cwd,f.app);assert.equal(cargo.data,f.env.STORYCRAFT_DATA_DIR);assert.deepEqual(cargo.args,['run','--locked','--quiet','--target-dir',join(f.app,'target'),'--bin','storycraft','--','--check-project','/tmp/project with spaces.json']);}finally{await f.close();}
});

test('command arguments while busy cannot be mistaken for a successful document operation',async()=>{
  const f=await fixture(true,[{class:'storycraft',mapped:true,address:'0xabc'}]);
  try {const result=f.run(['--import-project','project.json']);assert.equal(result.status,1);assert.match(result.stderr,/already running.*MCP/);assert.equal(f.calls().length,0);}finally{await f.close();}
});

test('focus failure preserves the owner and reports why no window appeared',async()=>{
  const f=await fixture(true,[{class:'storycraft',mapped:true,address:'0xabc'}]);f.env.STORYCRAFT_TEST_FOCUS_FAIL='1';
  try {const result=f.run();assert.equal(result.status,0);assert.equal(f.calls().filter(c=>c.tool==='cargo-stub').length,0);assert.ok(f.calls().some(c=>c.tool==='notify-send'&&c.args.some(a=>a.includes('could not be focused'))));}finally{await f.close();}
});

test('a failed build still reports its log and returns failure',async()=>{
  const f=await fixture();f.env.STORYCRAFT_TEST_CARGO_FAIL='1';
  try {const result=f.run();assert.equal(result.status,1);const notification=f.calls().find(c=>c.tool==='notify-send');assert.ok(notification.args.includes('--urgency=critical'));assert.ok(notification.args.some(a=>a.includes('launcher.log')));assert.match(readFileSync(join(f.root,'state/storycraft/launcher.log'),'utf8'),/Synthetic build failure/);}finally{await f.close();}
});
