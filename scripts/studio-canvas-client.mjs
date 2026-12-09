// The external Codex MCP client owns the Studio OAuth session.
import {spawn} from 'node:child_process';
import {createInterface} from 'node:readline';

export function studioConfigOverride(server, allowed) {
  if (!/^[a-zA-Z0-9_-]+$/.test(server)) throw Error('Invalid Studio connection name');
  // Reuse the client-owned HTTP or stdio registration, including its auth transport.
  return `mcp_servers.${server}.enabled_tools=${JSON.stringify(allowed)}`;
}

export const studioClientCwd=(env=process.env,cwd=process.cwd())=>env.STORYCRAFT_STUDIO_CWD || cwd;

function studioError(message, source, details) {
  const {code,status,statusCode} = details ?? {};
  return Object.assign(Error(message), {studioSource:source, studioCode:code, studioHttpStatus:statusCode??status});
}

export function decodeStudioReply(reply, raw = false) {
  if (reply?.isError) {
    const detail = reply.structuredContent?.error ?? reply.structuredContent;
    throw studioError(detail?.message || reply.structuredContent?.message || reply.content?.[0]?.text || 'Studio returned a tool error.',
      'tool_result', detail);
  }
  if (raw) return reply;
  try { return reply.structuredContent ?? JSON.parse(reply.content[0].text); }
  catch { throw studioError('Studio returned an unreadable tool result.', 'invalid_reply'); }
}

const origin='https://bfl-studio.preview.bfl.ai';
const studioRpcTimeoutMs=90_000;
const defaultRunCanvasTimeoutMs=330_000;
const studioScopes=[
  'models:read','library:read','media:preview','media:download','generations:read',
  'generations:prepare','generations:submit','generations:run','canvas:read','canvas:write','canvas:run'
];

export function studioAuthorizationUrl(raw) {
  const url=new URL(raw);
  const redirect=new URL(url.searchParams.get('redirect_uri'));
  const scopes=new Set((url.searchParams.get('scope') ?? '').split(' '));
  if(url.origin!==origin || url.pathname!=='/oauth/authorize' || url.username || url.password ||
     redirect.protocol!=='http:' || !['127.0.0.1','localhost','[::1]'].includes(redirect.hostname) ||
     url.searchParams.get('code_challenge_method')!=='S256' ||
     scopes.size!==studioScopes.length || !studioScopes.every(scope=>scopes.has(scope))) {
    throw Error('Studio returned an unexpected authorization link or scope.');
  }
  return url.href;
}

export async function studioToolsReady(rpc,threadId,server,allowed,
    {pause=ms=>new Promise(resolve=>setTimeout(resolve,ms)),delays=[100,250,500,1000,2000]}={}) {
  // Server initialization can outlive thread/start; wait only on catalog reads.
  for(let attempt=0;;attempt++) {
    const status=await rpc('mcpServerStatus/list',{threadId,serverName:server,detail:'toolsAndAuthOnly',limit:100});
    if(!Array.isArray(status?.data)) throw studioError('Studio returned an unreadable tool catalog.', 'invalid_reply');
    const info=status.data.find(item=>item.name===server);
    if(info?.authStatus==='notLoggedIn' || info?.runtimeStatus==='authenticationRequired') throw Error('Studio sign-in required.');
    if(info?.toolsError) throw Error('Studio could not discover the configured tool catalog.');
    if(info && allowed.every(name=>info.tools?.[name])) return info;
    if(attempt>=delays.length) break;
    await pause(delays[attempt]);
  }
  throw Error('The configured BFL Studio MCP connection must expose '+allowed.join(', ')+'.');
}

export async function withStudioCanvas(server, work, {readOnly=false,tools,authorize}={}) {
  if (!/^[a-zA-Z0-9_-]+$/.test(server)) throw Error('Invalid Studio connection name');
  const allowed=tools ?? (readOnly ? ['read_canvas'] : ['read_canvas','preview_canvas_edits','update_canvas']);
  const supported=['list_canvases','list_models','list_generations','search_library','create_canvas','read_canvas','preview_canvas_edits','update_canvas','quote_canvas','run_canvas','resume_canvas_submissions','get_canvas_run','generate','recover_generation','get_generation','get_asset','confirm_download','create_upload','complete_upload'];
  if (!allowed.length || allowed.some(name=>!supported.includes(name))) throw Error('Unsupported canvas tool scope');
  const runCanvasTimeoutMs=allowed.some(name=>['run_canvas','resume_canvas_submissions'].includes(name))
    ? Number(process.env.STORYCRAFT_STUDIO_RUN_CANVAS_TIMEOUT_MS ?? defaultRunCanvasTimeoutMs)
    : defaultRunCanvasTimeoutMs;
  if (!Number.isSafeInteger(runCanvasTimeoutMs) || runCanvasTimeoutMs<1 || runCanvasTimeoutMs>2_147_483_647) {
    throw Error('STORYCRAFT_STUDIO_RUN_CANVAS_TIMEOUT_MS must be a positive integer within the Node timer range.');
  }
  const cwd=studioClientCwd();
  const cfg=studioConfigOverride(server,allowed);
  const proc=spawn('codex',['-c',cfg,'app-server','--listen','stdio://'],{cwd,stdio:['pipe','pipe','ignore']});
  const pending=new Map();
  const lines=createInterface({input:proc.stdout});
  let seq=0;
  let notifyLogin;
  let disconnectFailure;
  function rejectAll(error) {
    for(const [,p] of pending) p.reject(error);
    pending.clear();
  }
  const disconnected=()=>{
    disconnectFailure??=studioError('Studio MCP client closed', 'transport_disconnected');
    rejectAll(disconnectFailure);
  };
  proc.once('error',disconnected);
  proc.once('exit',disconnected);
  proc.stdin.on('error',disconnected);
  lines.on('line',line=>{
    let msg;
    try {msg=JSON.parse(line);} catch {return;}
    if(msg.method==='mcpServer/oauthLogin/completed') notifyLogin?.(msg.params);
    if(msg.method && msg.id!=null) {
      proc.stdin.write(JSON.stringify({id:msg.id,error:{code:-32601,message:'Use the external Studio sign-in first.'}})+'\n');
      return;
    }
    const p=pending.get(msg.id);
    if(!p) return;
    pending.delete(msg.id);
    if(msg.error) p.reject(studioError(msg.error.message, 'rpc_error', {
      code:msg.error.code,status:msg.error.data?.status,statusCode:msg.error.data?.statusCode,
    }));
    else p.resolve(msg.result);
  });
  function rpc(method,params,timeoutMs=studioRpcTimeoutMs) {
    if(disconnectFailure) return Promise.reject(disconnectFailure);
    const id=++seq;
    return new Promise((resolve,reject)=>{
      const timer=setTimeout(()=>{pending.delete(id);reject(studioError(
        'Studio timed out; reconcile the current canvas revision before repeating.', 'transport_timeout'));},timeoutMs);
      pending.set(id,{resolve:v=>{clearTimeout(timer);resolve(v);},reject:e=>{clearTimeout(timer);reject(e);}});
      proc.stdin.write(JSON.stringify({id,method,params})+'\n');
    });
  }
  try {
    await rpc('initialize',{clientInfo:{name:'storycraft_canvas_sync',version:'1'},capabilities:{experimentalApi:true}});
    proc.stdin.write(JSON.stringify({method:'initialized'})+'\n');
    const session=await rpc('thread/start',{cwd,sandbox:'read-only',ephemeral:true,approvalPolicy:'on-request',environments:[],runtimeWorkspaceRoots:[]});
    const threadId=session.thread.id;
    if(authorize) {
      const completions=new Map();
      notifyLogin=(p)=>{if(p?.name===server && p.loginId) completions.set(p.loginId,p.success===true);};
      // Thread-scoped login includes the project's MCP registration.
      const login=await rpc('mcpServer/oauth/login',{name:server,threadId,scopes:studioScopes,timeoutSecs:150});
      if(!login.loginId) throw Error('Studio did not return a sign-in attempt.');
      authorize(studioAuthorizationUrl(login.authorizationUrl));
      const deadline=Date.now()+155000;
      while(!completions.has(login.loginId) && proc.exitCode===null && Date.now()<deadline) {
        await new Promise(resolve=>setTimeout(resolve,250));
      }
      if(!completions.get(login.loginId)) throw Error('Studio sign-in did not complete.');
      notifyLogin=undefined;
    }
    // Codex invalidates MCP runtimes before login success and refreshes them on this status read.
    await studioToolsReady(rpc,threadId,server,allowed);
    return await work(async (name,args,{raw=false}={})=>{
      if(!allowed.includes(name)) throw Error('Unsupported canvas tool '+name);
      // Leave time for the receipt after Studio accepts a generation.
      const reply=await rpc('mcpServer/tool/call',{threadId,server,tool:name,arguments:args},
        ['run_canvas','resume_canvas_submissions'].includes(name) ? runCanvasTimeoutMs : studioRpcTimeoutMs);
      return decodeStudioReply(reply, raw && name==='get_asset' && args.preview===true);
    });
  } finally {
    lines.close();proc.stdin.end();proc.kill();
  }
}
