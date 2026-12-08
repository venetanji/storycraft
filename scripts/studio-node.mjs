import {pathToFileURL} from 'node:url';
import {resolve} from 'node:path';
import {withStudioCanvas} from './studio-canvas-client.mjs';

// Editable properties from Studio put_card, including omitted optional settings.
const schemas = {
  "text": {
    "name": {
      "type": "string",
      "minLength": 1,
      "maxLength": 120
    },
    "text": {
      "type": "string",
      "maxLength": 50000
    }
  },
  "image": {
    "name": {
      "type": "string",
      "minLength": 1,
      "maxLength": 120
    },
    "inputs": {
      "maxItems": 14,
      "type": "array",
      "items": {
        "type": "string",
        "format": "uuid",
        "pattern": "^([0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[1-8][0-9a-fA-F]{3}-[89abAB][0-9a-fA-F]{3}-[0-9a-fA-F]{12}|00000000-0000-0000-0000-000000000000|ffffffff-ffff-ffff-ffff-ffffffffffff)$"
      }
    },
    "supplied": {
      "default": false,
      "type": "boolean"
    },
    "alias": {
      "type": "string",
      "pattern": "^[a-z0-9][a-z0-9_-]{0,31}$"
    },
    "prompt": {
      "default": "",
      "type": "string",
      "maxLength": 16000
    },
    "imageSettings": {
      "default": {},
      "type": "object",
      "properties": {
        "model": {
          "type": "string",
          "maxLength": 100
        },
        "aspect": {
          "default": "16:9",
          "type": "string",
          "enum": [
            "1:1",
            "16:9",
            "9:16",
            "4:3",
            "3:4"
          ]
        },
        "resolution": {
          "default": "1k",
          "type": "string",
          "enum": [
            "768sq",
            "1k",
            "1.5k",
            "2k",
            "4k",
            "match_input",
            "auto",
            "1MP",
            "2MP",
            "4MP",
            "8MP",
            "12MP",
            "16MP",
            "hd",
            "fhd",
            "qhd",
            "uhd",
            "match_first_image"
          ]
        },
        "quality": {
          "default": "fast",
          "type": "string",
          "enum": [
            "fast",
            "quality"
          ]
        }
      },
      "additionalProperties": false
    }
  },
  "sheet": {
    "name": {
      "type": "string",
      "minLength": 1,
      "maxLength": 120
    },
    "inputs": {
      "maxItems": 14,
      "type": "array",
      "items": {
        "type": "string",
        "format": "uuid",
        "pattern": "^([0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[1-8][0-9a-fA-F]{3}-[89abAB][0-9a-fA-F]{3}-[0-9a-fA-F]{12}|00000000-0000-0000-0000-000000000000|ffffffff-ffff-ffff-ffff-ffffffffffff)$"
      }
    },
    "supplied": {
      "default": false,
      "type": "boolean"
    },
    "alias": {
      "type": "string",
      "pattern": "^[a-z0-9][a-z0-9_-]{0,31}$"
    },
    "preset": {
      "default": "front-back",
      "type": "string",
      "enum": [
        "front-back",
        "ref4",
        "turnaround5",
        "face-sheet",
        "expressions",
        "hero",
        "video-pack",
        "two-row"
      ]
    },
    "sheetMode": {
      "default": "fast",
      "type": "string",
      "enum": [
        "fast",
        "quality"
      ]
    },
    "sheetInstruction": {
      "default": "",
      "type": "string",
      "maxLength": 500
    },
    "headless": {
      "default": false,
      "type": "boolean"
    }
  },
  "video": {
    "name": {
      "type": "string",
      "minLength": 1,
      "maxLength": 120
    },
    "inputs": {
      "maxItems": 14,
      "type": "array",
      "items": {
        "type": "string",
        "format": "uuid",
        "pattern": "^([0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[1-8][0-9a-fA-F]{3}-[89abAB][0-9a-fA-F]{3}-[0-9a-fA-F]{12}|00000000-0000-0000-0000-000000000000|ffffffff-ffff-ffff-ffff-ffffffffffff)$"
      }
    },
    "supplied": {
      "default": false,
      "type": "boolean"
    },
    "alias": {
      "type": "string",
      "pattern": "^[a-z0-9][a-z0-9_-]{0,31}$"
    },
    "segment": {
      "type": "object",
      "properties": {
        "of": {
          "type": "string",
          "format": "uuid",
          "pattern": "^([0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[1-8][0-9a-fA-F]{3}-[89abAB][0-9a-fA-F]{3}-[0-9a-fA-F]{12}|00000000-0000-0000-0000-000000000000|ffffffff-ffff-ffff-ffff-ffffffffffff)$"
        },
        "start": {
          "type": "number",
          "minimum": 0,
          "maximum": 3600
        },
        "end": {
          "type": "number",
          "minimum": 0,
          "maximum": 3600
        }
      },
      "required": [
        "of",
        "start",
        "end"
      ],
      "additionalProperties": false
    },
    "prompt": {
      "default": "",
      "type": "string",
      "maxLength": 16000
    },
    "camera": {
      "default": "",
      "type": "string",
      "maxLength": 500
    },
    "videoSettings": {
      "default": {},
      "type": "object",
      "properties": {
        "model": {
          "type": "string",
          "maxLength": 100
        },
        "duration": {
          "type": "integer",
          "minimum": 5,
          "maximum": 20
        },
        "aspect": {
          "default": "16:9",
          "type": "string",
          "enum": [
            "16:9",
            "9:16",
            "1:1",
            "4:3",
            "3:4",
            "21:9",
            "2:1",
            "9:21"
          ]
        },
        "resolution": {
          "default": "hd",
          "type": "string",
          "enum": [
            "hd",
            "fhd",
            "qhd",
            "uhd"
          ]
        },
        "mode": {
          "default": "start",
          "type": "string",
          "enum": [
            "start",
            "references"
          ]
        },
        "sound": {
          "default": true,
          "type": "boolean"
        },
        "speed": {
          "default": "quality",
          "type": "string",
          "enum": [
            "fast",
            "quality"
          ]
        }
      },
      "additionalProperties": false
    }
  },
  "audio": {
    "name": {
      "type": "string",
      "minLength": 1,
      "maxLength": 120
    },
    "inputs": {
      "maxItems": 0,
      "type": "array",
      "items": {
        "type": "string",
        "format": "uuid",
        "pattern": "^([0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[1-8][0-9a-fA-F]{3}-[89abAB][0-9a-fA-F]{3}-[0-9a-fA-F]{12}|00000000-0000-0000-0000-000000000000|ffffffff-ffff-ffff-ffff-ffffffffffff)$"
      }
    },
    "supplied": {
      "default": true,
      "type": "boolean",
      "const": true
    },
    "alias": {
      "type": "string",
      "pattern": "^[a-z0-9][a-z0-9_-]{0,31}$"
    }
  },
  "tool": {
    "name": {
      "type": "string",
      "minLength": 1,
      "maxLength": 120
    },
    "inputs": {
      "maxItems": 14,
      "type": "array",
      "items": {
        "type": "string",
        "format": "uuid",
        "pattern": "^([0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[1-8][0-9a-fA-F]{3}-[89abAB][0-9a-fA-F]{3}-[0-9a-fA-F]{12}|00000000-0000-0000-0000-000000000000|ffffffff-ffff-ffff-ffff-ffffffffffff)$"
      }
    },
    "supplied": {
      "default": false,
      "type": "boolean"
    },
    "tool": {
      "type": "string",
      "enum": [
        "remove-background",
        "deblur-image",
        "expand-image",
        "remove-object",
        "virtual-try-on",
        "upscale-video",
        "edit-video",
        "lip-sync",
        "new-speech",
        "relight",
        "change-view"
      ]
    },
    "alias": {
      "type": "string",
      "pattern": "^[a-z0-9][a-z0-9_-]{0,31}$"
    },
    "prompt": {
      "default": "",
      "type": "string",
      "maxLength": 16000
    },
    "toolSettings": {
      "default": {},
      "type": "object",
      "propertyNames": {
        "type": "string",
        "maxLength": 40
      },
      "additionalProperties": {
        "anyOf": [
          {
            "type": "string",
            "maxLength": 40
          },
          {
            "type": "boolean"
          }
        ]
      }
    }
  }
};
const scope = {
  read:['read_canvas','get_canvas_run'], save:['read_canvas','get_canvas_run','preview_canvas_edits','update_canvas'],
  select:['read_canvas','get_canvas_run','get_asset','preview_canvas_edits','update_canvas'],
  quote:['read_canvas','quote_canvas'],run:['read_canvas','run_canvas'],status:['get_canvas_run']
};
function check(ok,message) { if (!ok) throw Error(message); }
function targetKind(node) {
  if (node.kind==='tool') {
    return ['upscale-video','edit-video','lip-sync','new-speech'].includes(node.tool) ? 'video' : 'image';
  }
  return node.kind;
}
function runMode(mode='node') {
  check(['node','downstream','all'].includes(mode),'Unknown Studio run scope.');
  return mode;
}
function describeRun(detail,r) {
  check(detail.projectId===r.projectId && detail.run?.id===r.runId,'Studio returned another run.');
  const mode=runMode(r.mode);
  const steps=(detail.run.steps??[]).map(step=>{
    const [nodeId,kind]=step.key.split(':');
    const outputs=(step.outputIds??[]).map(assetId=>({assetId,kind,nodeId,requestId:step.requestId}));
    return {key:step.key,nodeId,kind,status:step.state,outputs};
  });
  const matching=steps.filter(step=>step.nodeId===r.nodeId);
  check(matching.length || mode!=='node','This run contains no step for the requested node.');
  const runStatus=detail.run.state;
  const nodeStatus=matching[0]?.status??null;
  return {projectId:r.projectId,nodeId:r.nodeId,runId:r.runId,mode,runStatus,nodeStatus,
    status:mode==='node'?nodeStatus:runStatus,outputs:matching.flatMap(step=>step.outputs),steps,detail};
}
async function getRun(call,r) {
  return describeRun(await call('get_canvas_run',{projectId:r.projectId,runId:r.runId}),r);
}

async function read(call,r,withRun=false) {
  const {projectId,nodeId}=r;
  const args={projectId,nodeId,section:'node',limit:10000};
  const first=await call('read_canvas',args);
  check(first.projectId===projectId && first.node?.id===nodeId && Number.isInteger(first.revision),'Studio returned another node or an incomplete revision.');
  const node={...first.node};
  while (node.kind==='text' && node.text.length<first.textLength) {
    const next=await call('read_canvas',{...args,offset:node.text.length});
    check(next.projectId===projectId && next.node?.id===nodeId && next.revision===first.revision && next.node.text,'Node changed during paginated read.');
    node.text+=next.node.text;
  }
  const settings=Object.fromEntries(Object.keys(schemas[node.kind]??{}).filter(k=>k in node).map(k=>[k,node[k]]));
  const outputs=Object.entries(node.selections??{}).filter(([,s])=>s?.assetId).map(([kind,s])=>({...s,kind}));
  const selected=outputs.find(o=>o.kind===targetKind(node))?.assetId ?? outputs[0]?.assetId ?? null;
  if (withRun && r.runId) {
    const run=await getRun(call,r);
    for (const o of run.outputs) if (!outputs.some(existing=>existing.assetId===o.assetId)) outputs.push(o);
  }
  const schema={type:'object',properties:schemas[node.kind]??{}};
  const generatable=!node.supplied && ['image','sheet','video','tool'].includes(node.kind);
  for (const [i,output] of outputs.entries()) output.label=output.assetId===selected?'Selected '+output.kind:'Take '+(i+1)+' ('+output.kind+')';
  return {projectId,nodeId,revision:first.revision,node,settings,schema,outputs,selected,generatable,target:generatable?nodeId+':'+targetKind(node):null};
}

function mergeSettings(node,patch) {
  check(patch && typeof patch==='object' && !Array.isArray(patch) && Object.keys(patch).length,'Provide the settings to change.');
  if (node.supplied && patch.supplied===false) {
    check(['image','video','sheet','tool'].includes(node.kind),'This node kind requires supplied material.');
  }
  const card={...node};
  for (const [key,value] of Object.entries(patch)) {
    check(Object.hasOwn(schemas[node.kind]??{},key),'Unsupported setting for '+node.kind+': '+key);
    card[key]=value && typeof value==='object' && !Array.isArray(value) && typeof card[key]==='object' ? {...card[key],...value} : value;
  }
  return card;
}
async function checkVideoReferences(call,{projectId,revision,node},mode,outlines) {
  if (mode!=='node' || node.kind!=='video') return;
  const mentions=new Set();
  const handle=new RegExp(schemas.video.alias.pattern);
  // A standalone @ starts a mention. An @ inside a word or email address does not.
  for (const field of [node.prompt??'',node.camera??'']) {
    for (const [,alias] of field.matchAll(/(?<![\p{L}\p{M}\p{N}_-])@([\p{L}\p{M}\p{N}_-]+)/gu)) mentions.add(alias);
  }
  if (!mentions.size) return;
  if (!outlines.has(projectId)) outlines.set(projectId,call('read_canvas',{projectId}));
  const outline=await outlines.get(projectId);
  check(outline?.projectId===projectId && Array.isArray(outline.nodes) && outline.revision===revision,
    'Canvas revision changed during video reference validation. Refresh before quoting or running.');
  const inputs=new Set(node.inputs??[]);
  // Studio video aliases bind to direct media inputs, including inputs waiting for a take.
  const attached=new Set(outline.nodes.filter(card=>inputs.has(card.id) &&
    ['image','sheet','video','audio','tool'].includes(card.kind)).map(card=>card.alias));
  const missing=[...mentions].filter(alias=>!handle.test(alias) || !attached.has(alias));
  check(!missing.length,`Video node ${node.id} needs connected media for ${missing.slice(0,14).map(alias=>'@'+alias).join(', ')}${missing.length>14?' and other mentions':''}.`);
}

// Read and validate separately so a batch can preflight every target before its first quote.
export async function prepareGeneration(call,r,{beforeSubmit,outlines=new Map()}={}) {
  const state=await read(call,r);
  const {projectId,nodeId,revision,node}=state;
  const mode=runMode(r.mode ?? (r.action==='run' ? r.approvedQuote?.mode : undefined));
  const target=mode==='all'?null:nodeId+':'+targetKind(node);
  const providerScope=mode==='all'?{mode}:{mode,target};
  if (r.action==='quote') {
    check(mode==='all' || (mode==='downstream' && ['image','sheet','video','audio','tool'].includes(node.kind)) || state.generatable,'This node takes supplied material or text.');
    await checkVideoReferences(call,state,mode,outlines);
    const fresh=r.fresh??false;
    return async()=>{
      const detail=await call('quote_canvas',{projectId,...providerScope,fresh});
      check(detail.projectId===projectId && detail.revision===revision && typeof detail.quote==='string' && Number.isFinite(detail.credits),'Studio returned an incomplete or stale quote.');
      return {projectId,nodeId,revision,mode,target,fresh,quote:detail.quote,maxCredits:detail.credits,
        readyCredits:detail.readyCredits,waiting:detail.waiting,steps:detail.steps??[],detail};
    };
  }
  check(r.action==='run' && r.operationId,'A durable operationId is required.');
  const q=r.approvedQuote;
  check(q && q.projectId===projectId && q.nodeId===nodeId && q.revision===revision && (q.mode??'node')===mode && q.target===target && q.quote===q.detail?.quote && q.maxCredits===q.detail?.credits && typeof q.quote==='string' && typeof q.fresh==='boolean' && Number.isFinite(q.maxCredits),'Approved quote does not match this node and revision.');
  await checkVideoReferences(call,state,mode,outlines);
  return async()=>{
    if(beforeSubmit) await beforeSubmit();
    const detail=await call('run_canvas',{projectId,...providerScope,fresh:q.fresh,quote:q.quote,maxCredits:q.maxCredits,operationId:r.operationId});
    const runId=detail.runId??detail.run?.id;
    check(runId,'Studio returned no run ID; reconcile the operation before submitting again.');
    if(Array.isArray(detail.run?.steps)) return {...describeRun(detail,{...r,mode,runId}),target};
    return {projectId,nodeId,mode,target,runId,status:detail.run?.state??detail.state,detail};
  };
}

export async function operate(call,r,options) {
  check(scope[r.action] && typeof r.projectId==='string' && typeof r.nodeId==='string','Expected an action, projectId and nodeId.');
  if (r.action==='status') {check(r.runId,'A durable runId is required.');return getRun(call,r);}
  if (r.action==='quote' || r.action==='run') {
    const submit=await prepareGeneration(call,r,options);
    return submit();
  }
  const state=await read(call,r,['read','select'].includes(r.action));
  if (r.action==='read') {
    if (r.includeAliases) {
      const outline=await call('read_canvas',{projectId:r.projectId});
      check(outline.projectId===r.projectId && Array.isArray(outline.nodes),'Studio returned a different or incomplete board outline.');
      state.aliases=Object.fromEntries(outline.nodes.filter(n=>typeof n.alias==='string' && n.alias.length).map(n=>[n.id,n.alias]));
    }
    return state;
  }
  const {projectId,nodeId,revision,node}=state;
  check(r.operationId,'A durable operationId is required.');
  check(revision===r.expectedRevision,'The canvas revision changed. Refresh before saving.');
  let edit;
  if (r.action==='save') edit={type:'put_card',card:mergeSettings(node,r.settings)};
  else {
    let output=state.outputs.find(o=>o.assetId===r.assetId);
    if (!output && node.supplied && r.libraryAsset===true && r.assetId) {
      const a=await call('get_asset',{assetId:r.assetId});
      const kind=node.kind==='sheet'?'image':node.kind;
      check(a.id===r.assetId && a.kind===kind,'Library asset type does not match this supplied node.');
      output={assetId:a.id,kind:node.kind};
    }
    check(output,'This asset is not a verified output of the requested node. Supply its runId.');
    const selection={assetId:output.assetId};
    if (output.requestId) selection.requestId=output.requestId;
    if (output.fingerprint) selection.fingerprint=output.fingerprint;
    edit={type:'select',id:nodeId,selection};
  }
  const args={projectId,baseNumber:revision,operationId:r.operationId,edits:[edit]};
  const preview=await call('preview_canvas_edits',args);
  check(preview.proposalHash,'Studio did not return an edit preview.');
  await call('update_canvas',{...args,proposalHash:preview.proposalHash});
  return read(call,r,true);
}

if (process.argv[1] && pathToFileURL(resolve(process.argv[1])).href===import.meta.url) {
  try {
    const chunks=[];for await (const c of process.stdin) chunks.push(c);
    const r=JSON.parse(Buffer.concat(chunks).toString());
    check(Object.hasOwn(scope,r.action),'Unknown node action.');
    const result=await withStudioCanvas(process.argv[2]??'klaus_canvas',call=>operate(call,r),{tools:scope[r.action]});
    process.stdout.write(JSON.stringify(result));
  } catch (error) {console.error(error.message);process.exitCode=1;}
}
