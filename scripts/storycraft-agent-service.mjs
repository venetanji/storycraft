import {createServer,createConnection} from 'node:net';
import {dataRoot,mcpSdkDirectory} from './runtime-paths.mjs';
import {lstat,chmod,unlink,mkdir,readFile} from 'node:fs/promises';
import {pathToFileURL,fileURLToPath} from 'node:url';
import {dirname,join} from 'node:path';

const app=dirname(dirname(fileURLToPath(import.meta.url)));
const args=process.argv.slice(2);
const option=name=>{const at=args.indexOf(name);return at>=0?args[at+1]:undefined;};
const root=option('--root')??dataRoot();
const socket=join(root,'agent-mcp.sock');
const LIMIT=8*1024*1024;

async function request(message) {
  return new Promise((resolve,reject)=>{
    const connection=createConnection(socket);let bytes=Buffer.alloc(0);
    connection.setTimeout(300000,()=>connection.destroy(Error('MCP call timed out; inspect its operation_id before repeating')));
    connection.on('connect',()=>connection.write(JSON.stringify(message)+'\n'));
    connection.on('data',chunk=>{
      bytes=Buffer.concat([bytes,chunk]);
      if(bytes.length>LIMIT){connection.destroy(Error('MCP response exceeds limit'));return;}
      const end=bytes.indexOf(10);if(end<0)return;
      try{resolve(JSON.parse(bytes.subarray(0,end).toString()));connection.end();}catch(error){connection.destroy(error);}
    });
    connection.on('error',reject);
  });
}

async function serve() {
  const sdk=mcpSdkDirectory();
  const {Client}=await import(pathToFileURL(join(sdk,'client/index.js')).href);
  const {StdioClientTransport}=await import(pathToFileURL(join(sdk,'client/stdio.js')).href);
  await mkdir(root,{recursive:true,mode:0o700});
  try {
    const info=await lstat(socket);
    if(!info.isSocket()||info.uid!==process.getuid())throw Error('Unexpected agent MCP endpoint owner or type');
    let connected=false;
    await new Promise(resolve=>{const c=createConnection(socket);c.on('connect',()=>{connected=true;c.destroy();resolve();});c.on('error',resolve);});
    if(connected)throw Error('Agent MCP service is already running');
    await unlink(socket);
  } catch(error){if(error.code!=='ENOENT')throw error;}
  const client=new Client({name:'storycraft-production-owner',version:'1.0.0'});
  const transport=new StdioClientTransport({command:process.execPath,args:[join(app,'scripts/storycraft-mcp.mjs')],env:{...process.env,STORYCRAFT_DATA_DIR:root},stderr:'pipe'});
  transport.stderr?.on('data',()=>{});
  await client.connect(transport);
  await client.listTools();
  let active=0;
  const server=createServer(connection=>{
    let bytes=Buffer.alloc(0),handled=false;
    connection.setTimeout(300000,()=>connection.destroy());
    connection.on('error',()=>{});
    connection.on('data',async chunk=>{
      if(handled)return;
      bytes=Buffer.concat([bytes,chunk]);
      if(bytes.length>LIMIT){handled=true;connection.end(JSON.stringify({error:'Request exceeds limit'})+'\n');return;}
      const end=bytes.indexOf(10);if(end<0)return;handled=true;
      if(active>=16){connection.end(JSON.stringify({error:'MCP service is busy'})+'\n');return;}
      active++;
      try{
        const message=JSON.parse(bytes.subarray(0,end).toString());
        let result;
        if(message.method==='tools/list')result=await client.listTools();
        else if(message.method==='tools/call'&&typeof message.name==='string')result=await client.callTool({name:message.name,arguments:message.arguments??{}},undefined,{timeout:290000});
        else throw Error('Use tools/list or tools/call');
        connection.end(JSON.stringify({result})+'\n');
      }catch(error){connection.end(JSON.stringify({error:error.message})+'\n');}
      finally{active--;}
    });
  });
  await new Promise((resolve,reject)=>{server.once('error',reject);server.listen(socket,resolve);});
  await chmod(socket,0o600);
  const heartbeat=setInterval(()=>client.ping().catch(()=>process.exit(1)),30000);
  let stopping=false;
  async function stop(){if(stopping)return;stopping=true;clearInterval(heartbeat);server.close();await client.close();await unlink(socket).catch(()=>{});process.exit(0);}
  process.on('SIGTERM',()=>void stop());process.on('SIGINT',()=>void stop());
  process.stdout.write('Storycraft MCP client service ready\n');
}

try {
  if(args.includes('--serve'))await serve();
  else {
    let message;
    if(args.includes('--tools'))message={method:'tools/list'};
    else if(option('--call'))message={method:'tools/call',name:option('--call'),arguments:option('--args-file')?JSON.parse(await readFile(option('--args-file'),'utf8')):JSON.parse(option('--args')??'{}')};
    else throw Error('Use --serve, --tools or --call TOOL --args-file PATH');
    const result=await request(message);process.stdout.write(JSON.stringify(result)+'\n');if(result.error||result.result?.isError)process.exitCode=1;
  }
} catch(error){process.stderr.write(error.message+'\n');process.exitCode=1;}
