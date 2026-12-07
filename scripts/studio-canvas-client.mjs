// The external Codex MCP client owns the Studio OAuth session.
import {spawn} from 'node:child_process';
import {createInterface} from 'node:readline';

export function studioConfigOverride(server, allowed) {
  if (!/^[a-zA-Z0-9_-]+$/.test(server)) throw Error('Invalid Studio connection name');
  // Reuse the client-owned HTTP or stdio registration, including its auth transport.
  return `mcp_servers.${server}.enabled_tools=${JSON.stringify(allowed)}`;
}

export const studioClientCwd=(env=process.env,cwd=process.cwd())=>env.STORYCRAFT_STUDIO_CWD || cwd;

export async function withStudioCanvas(server, work, {readOnly=false,tools}={}) {
  if (!/^[a-zA-Z0-9_-]+$/.test(server)) throw Error('Invalid Studio connection name');
  const allowed=tools ?? (readOnly ? ['read_canvas'] : ['read_canvas','preview_canvas_edits','update_canvas']);
  const supported=['read_canvas','preview_canvas_edits','update_canvas','quote_canvas','run_canvas','get_canvas_run','generate','recover_generation','get_generation','get_asset','confirm_download'];
  if (!allowed.length || allowed.some(name=>!supported.includes(name))) throw Error('Unsupported canvas tool scope');
  const cwd=studioClientCwd();
  const cfg=studioConfigOverride(server,allowed);
  const proc=spawn('codex',['-c',cfg,'app-server','--listen','stdio://'],{cwd,stdio:['pipe','pipe','ignore']});
  const pending=new Map();
  const lines=createInterface({input:proc.stdout});
  let seq=0;
  function rejectAll(error) {
    for(const [,p] of pending) p.reject(error);
    pending.clear();
  }
  proc.once('error',rejectAll);
  proc.once('exit',()=>rejectAll(Error('Studio MCP client closed')));
  proc.stdin.on('error',rejectAll);
  lines.on('line',line=>{
    let msg;
    try {msg=JSON.parse(line);} catch {return;}
    if(msg.method && msg.id!=null) {
      proc.stdin.write(JSON.stringify({id:msg.id,error:{code:-32601,message:'Use the external Studio sign-in first.'}})+'\n');
      return;
    }
    const p=pending.get(msg.id);
    if(!p) return;
    pending.delete(msg.id);
    if(msg.error) p.reject(Error(msg.error.message));
    else p.resolve(msg.result);
  });
  function rpc(method,params) {
    const id=++seq;
    return new Promise((resolve,reject)=>{
      const timer=setTimeout(()=>{pending.delete(id);reject(Error('Studio timed out; reconcile the current canvas revision before repeating.'));},90000);
      pending.set(id,{resolve:v=>{clearTimeout(timer);resolve(v);},reject:e=>{clearTimeout(timer);reject(e);}});
      proc.stdin.write(JSON.stringify({id,method,params})+'\n');
    });
  }
  try {
    await rpc('initialize',{clientInfo:{name:'storycraft_canvas_sync',version:'1'},capabilities:{experimentalApi:true}});
    proc.stdin.write(JSON.stringify({method:'initialized'})+'\n');
    const session=await rpc('thread/start',{cwd,sandbox:'read-only',ephemeral:true,approvalPolicy:'on-request',environments:[],runtimeWorkspaceRoots:[]});
    const threadId=session.thread.id;
    const status=await rpc('mcpServerStatus/list',{threadId,serverName:server,detail:'toolsAndAuthOnly',limit:100});
    const info=status.data.find(s=>s.name===server);
    if(!info || !allowed.every(n=>info.tools?.[n])) throw Error('The configured BFL Studio MCP connection must expose '+allowed.join(', ')+'.');
    return await work(async (name,args,{raw=false}={})=>{
      if(!allowed.includes(name)) throw Error('Unsupported canvas tool '+name);
      const reply=await rpc('mcpServer/tool/call',{threadId,server,tool:name,arguments:args});
      if(reply.isError) throw Error(reply.structuredContent?.message || reply.content?.[0]?.text || 'Studio refused the canvas edit');
      if(raw && name==='get_asset' && args.preview===true) return reply;
      return reply.structuredContent ?? JSON.parse(reply.content[0].text);
    });
  } finally {
    lines.close();proc.stdin.end();proc.kill();
  }
}
