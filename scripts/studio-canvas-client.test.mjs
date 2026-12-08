import test from 'node:test';
import assert from 'node:assert/strict';
import {decodeStudioReply,studioConfigOverride,studioClientCwd} from './studio-canvas-client.mjs';

test('Studio scoping preserves the registered HTTP or stdio transport and OAuth owner',()=>{
  const cfg=studioConfigOverride('bfl-studio',['read_canvas','run_canvas']);
  assert.equal(cfg,'mcp_servers.bfl-studio.enabled_tools=["read_canvas","run_canvas"]');
  assert.doesNotMatch(cfg,/\b(url|command|args|env|bearer_token|oauth)\s*=/);
});
test('server names cannot escape their configuration key',()=>{
  for(const name of ['','bfl.studio','bfl-studio\nurl','server={url="elsewhere"}']) {
    assert.throws(()=>studioConfigOverride(name,['read_canvas']),/Invalid Studio/);
  }
});
test('client and ephemeral read-only thread resolve the approved project registrations',()=>{
  assert.equal(studioClientCwd({},'/project'),'/project');
  assert.equal(studioClientCwd({STORYCRAFT_STUDIO_CWD:'/approved/project'},'/source'),'/approved/project');
});

test('Studio tool errors retain their origin and structured status for the adapter',()=>{
  assert.throws(()=>decodeStudioReply({isError:true,structuredContent:{error:{message:'provider text',code:9,status:429}}}),
    {message:'provider text',studioSource:'tool_result',studioCode:9,studioHttpStatus:429});
  assert.throws(()=>decodeStudioReply({content:[{text:'invalid JSON'}]}),{studioSource:'invalid_reply'});
  const preview={content:[{type:'image',data:'abc'}]};
  assert.equal(decodeStudioReply(preview,true),preview);
});
