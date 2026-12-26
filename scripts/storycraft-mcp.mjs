#!/usr/bin/env node
import net from 'node:net';
import {operate as studioNode} from './studio-node.mjs';
import {batchCommand} from './studio-batch.mjs';
import {reconcileRun} from './studio-run.mjs';
import {requireStudioOperationId, workflowCommand} from './studio-workflow.mjs';
import {libraryDownload, libraryDownloadBatch, libraryInspect, libraryUpload, libraryUploadBatch, MAX_DOWNLOAD_BYTES, MAX_UPLOAD_BYTES, uploadMimes} from './studio-library.mjs';
import {withStudioCanvas} from './studio-canvas-client.mjs';
import { canvasPlan } from './canvas-plan.mjs';
import { planStoryGraph } from './story-graph-canvas.mjs';
import {dataRoot,mcpSdkDirectory} from './runtime-paths.mjs';
import { randomUUID } from 'node:crypto';
import { homedir } from 'node:os';
import { join, resolve } from 'node:path';
import { existsSync, readFileSync } from 'node:fs';
import { readFile } from 'node:fs/promises';
import { pathToFileURL } from 'node:url';

const MAX_REQUEST = 256 * 1024;
const MAX_RESPONSE = 16 * 1024 * 1024;
export const defaultSocket = () => process.env.STORYCRAFT_SOCKET || join(dataRoot(), 'storycraft.sock');

function controlEndpoint(socketPath) {
  if (process.platform !== 'win32') return resolve(socketPath);
  const token = readFileSync(resolve(socketPath), 'utf8');
  if (!/^[a-f0-9]{8}-[a-f0-9]{4}-4[a-f0-9]{3}-[89ab][a-f0-9]{3}-[a-f0-9]{12}$/.test(token)) {
    throw new Error('Invalid Storycraft endpoint');
  }
  return '\\\\.\\pipe\\storycraft-' + token;
}

export function command(method, params = {}, socketPath = defaultSocket()) {
  const libraryCommand = libraryCommands.get(method);
  if (libraryCommand) {
    const server = process.env.STORYCRAFT_CANVAS_SERVER || 'bfl-studio';
    return libraryCommand(params, {
      local:(name,args)=>command(name,args,socketPath),
      withStudio:(work,tools)=>withStudioCanvas(server,work,{tools}),
      root:dataRoot(), projectMedia:process.env.STORYCRAFT_PROJECT_MEDIA_DIR, server,
    });
  }
  if (['studio.inspect','canvas.load','canvas.create','canvas.inspect_batch','canvas.inspect','canvas.sync','canvas.preview_edits','canvas.apply_edits','canvas.select_outputs','canvas.add_concept_reference'].includes(method)) {
    return workflowCommand(method,params,{
      local:(name,args)=>command(name,args,socketPath),
      withStudio:(work,tools)=>withStudioCanvas(process.env.STORYCRAFT_CANVAS_SERVER || 'bfl-studio',work,{tools}),
    });
  }
  if (method === 'agent.reference') {
    const topic = params.topic ?? 'production';
    const references = {
      production: '../.agents/skills/storycraft/references/production.md',
      workflows: '../docs/AGENT_MCP.md',
    };
    if (!Object.hasOwn(references, topic)) throw Error('Choose production or workflows.');
    return readFile(new URL(references[topic], import.meta.url), 'utf8')
      .then(guide => ({ topic, guide }));
  }
  if (['canvas.quote_batch','canvas.run_batch','canvas.batch_status','canvas.resume_batch'].includes(method)) {
    const server=process.env.STORYCRAFT_CANVAS_SERVER || 'bfl-studio';
    return batchCommand(method,params,{
      local:(name,args)=>command(name,args,socketPath),
      withStudio:(work,tools)=>withStudioCanvas(server,work,{tools}),
      root:dataRoot(),
    });
  }
  if (method === 'canvas.reconcile_run') {
    return reconcileRun(params,{
      local:(name,args)=>command(name,args,socketPath),
      withStudio:(work,tools)=>withStudioCanvas(process.env.STORYCRAFT_CANVAS_SERVER || 'bfl-studio',work,{tools}),
      root:dataRoot(),
    });
  }
  if (['canvas.quote_node','canvas.run_node','canvas.recover_run'].includes(method)) {
    return (async()=>{
      if (method==='canvas.run_node') requireStudioOperationId(params.operation_id);
      const {project}=await command('projects.get',{project_id:params.project_id},socketPath);
      const board=project.board_library?.boards.find(b=>b.id===params.canvas_id);
      if (!board?.cards.some(c=>c.id===params.node_id)) throw Error('The node is not on this project canvas.');
      const target={projectId:board.id,nodeId:params.node_id};
      const server=process.env.STORYCRAFT_CANVAS_SERVER || 'bfl-studio';
      if (method==='canvas.quote_node') return withStudioCanvas(server,
        call=>studioNode(call,{...target,action:'quote',fresh:true}),{tools:['read_canvas','quote_canvas']});
      if (!params.operation_id) throw Error('Provide a stable operation ID.');
      let result;
      if (method==='canvas.run_node') {
        if(params.confirm!==true) throw Error('An approved node quote and confirmation are required.');
        result=await withStudioCanvas(server,call=>studioNode(call,{...target,action:'run',
          operationId:params.operation_id,approvedQuote:params.approved_quote}),{tools:['read_canvas','run_canvas']});
      } else {
        result=await withStudioCanvas(server,call=>studioNode(call,{...target,action:'status',runId:params.run_id}),
          {tools:['get_canvas_run']});
      }
      const receipt={project_id:project.id,canvas_id:board.id,node_id:target.nodeId,run_id:result.runId,
        status:result.status || 'submitted',outputs:result.outputs || [],operation_id:params.operation_id};
      try {await command('canvas.record_run',receipt,socketPath);}
      catch(error){throw Error('Studio run '+result.runId+' exists. Use canvas.recover_run to record it: '+error.message);}
      return result;
    })();
  }
  if (method === 'canvas.story_plan') {
    return command('projects.get', {project_id:params.project_id}, socketPath)
      .then(({project}) => planStoryGraph(project,params.canvas_id,params.bindings,params.options));
  }
  if (method === 'canvas.plan') {
    return command('projects.get', {project_id:params.project_id}, socketPath)
      .then(({project}) => canvasPlan(project, params.canvas_id, params.bindings));
  }
  return new Promise((resolveCall, rejectCall) => {
    const id = randomUUID();
    let request;
    try { request = JSON.stringify({ id, method, params }); } catch (error) { rejectCall(error); return; }
    if (Buffer.byteLength(request) > MAX_REQUEST) { rejectCall(new Error('Control request exceeds 256 KiB')); return; }
    const socket = net.createConnection({ path: controlEndpoint(socketPath) });
    let received = Buffer.alloc(0);
    let finished = false;
    const finish = (error, result) => {
      if (finished) return;
      finished = true;
      clearTimeout(deadline);
      socket.destroy();
      if (error) rejectCall(error); else resolveCall(result);
    };
    const deadline = setTimeout(() => finish(new Error('Storycraft response timed out. Reuse the same operation_id when reconciling a mutation.')), 45000);
    socket.once('connect', () => socket.write(request + '\n'));
    socket.once('error', error => finish(error));
    socket.once('end', () => { if (!finished) finish(new Error('Storycraft closed the connection before its newline response')); });
    socket.on('data', chunk => {
      received = Buffer.concat([received, chunk]);
      if (received.length > MAX_RESPONSE) { finish(new Error('Storycraft response exceeds 16 MiB')); return; }
      const end = received.indexOf(10);
      if (end < 0) return;
      try {
        const response = JSON.parse(received.subarray(0, end).toString('utf8'));
        if (response.error) throw new Error(response.error.message || JSON.stringify(response.error));
        if (response.id !== id) throw new Error('Storycraft response ID does not match the request');
        if (!Object.hasOwn(response, 'result')) throw new Error('Storycraft response has no result');
        finish(null, response.result);
      } catch (error) { finish(error); }
    });
  });
}

const text = { type: 'string' };
const flag = { type: 'boolean' };
const strings = { type: 'array', items: text };
const operation = { type: 'string', minLength: 1, description: 'Stable unique operation ID. Reuse it for retries of this exact mutation; never create a new ID after an ambiguous response.' };
const project = { project_id: text };
const mutation = { ...project, operation_id: operation };
const studioMutation = { ...project, operation_id: {
  type: 'string', format: 'uuid', description: 'Stable Studio operation UUID. Reuse it for retries of this exact operation.',
} };
const generation = { type: 'object', properties: { model: text, aspect_ratio: text, resolution: text, seconds: { type: 'integer', minimum: 1 } }, required: ['model', 'aspect_ratio', 'resolution', 'seconds'], additionalProperties: false };
const schema = (properties = {}, required = []) => ({ type: 'object', properties, required, additionalProperties: false });
const reviewedUpload = {
  operation_id:{type:'string',format:'uuid'}, path:text, mime:{enum:uploadMimes},
  bytes:{type:'integer',minimum:1,maximum:MAX_UPLOAD_BYTES}, sha256:{type:'string',pattern:'^[0-9a-f]{64}$'},
};
const reviewedDownload = {
  asset_id:{type:'string',pattern:'^(?:asset:)?[a-fA-F0-9]{8}(?:-[a-fA-F0-9]{4}){3}-[a-fA-F0-9]{12}$'},
  max_bytes:{type:'integer',minimum:1,maximum:MAX_DOWNLOAD_BYTES},
};
const generatorTask={enum:['Image','CharacterSheet']};
const characterSheet=schema({preset:{enum:['front-back','ref4','turnaround5','face-sheet','expressions','hero','video-pack','two-row']},mode:{enum:['fast','quality']},faceBox:{type:'array',minItems:4,maxItems:4,items:{type:'number',minimum:0,maximum:1}},instruction:{type:'string',maxLength:500},headless:flag});
const definitions = [
  ['studio.inspect','Read up to eight Studio canvas, model, project-reference Library or generation metadata requests through one connection. No generation, upload, download URL or media transfer.',{...project,requests:{type:'array',minItems:1,maxItems:8,items:schema({id:text,kind:{enum:['canvases','asset','search','active','recent','generation','models']},asset_id:text,query:text,media_kind:{enum:['image','video','audio']},request_id:text,folder_id:text,cursor:text,limit:{type:'integer',minimum:1,maximum:25}},['id','kind'])}},['project_id','requests']],
  ['canvas.load','Read and cache one existing Studio canvas by exact UUID. Optionally link it as this project\'s Concepts board or to an episode. Preserves existing native links and run history; no Studio writes or generation.',{...mutation,canvas_id:text,concept:flag,episode:text},['project_id','canvas_id','operation_id']],
  ['canvas.create','Create an empty Studio canvas and cache it in this native project. Does not generate. Keep the same operation_id after a lost reply; an acknowledged creation with cache failure needs sync, not another canvas.',{...studioMutation,title:{type:'string',minLength:1,maxLength:120}},['project_id','operation_id','title']],
  ['canvas.inspect','Inspect 1-8 exact nodes and their deduplicated direct/scene references with one Studio client and bounded parallel reads. Optional previews show exact selected/native-recorded assets inline. Latest run is an unbound recovery candidate only.',{...project,canvas_id:text,node_ids:{type:'array',minItems:1,maxItems:8,items:text},include_references:flag,latest_run:flag,previews:{type:'array',maxItems:8,items:schema({node_id:text,asset_id:text},['node_id','asset_id'])}},['project_id','canvas_id','node_ids']],
  ['canvas.inspect_batch','Inspect up to eight exact targets across loaded canvases with one Studio connection. Returns consistent per-canvas snapshots and direct references; never generates.',{...project,targets:{type:'array',minItems:1,maxItems:8,items:schema({canvas_id:text,node_id:text},['canvas_id','node_id'])},latest_run:flag},['project_id','targets']],
  ['canvas.sync','Refresh a loaded Studio canvas in one MCP call with bounded parallel reads. Preserves native links and run history. Never generates.',{...mutation,canvas_id:text,episode:text},['project_id','canvas_id','operation_id']],
  ['canvas.add_concept_reference','Make a concept’s exact selected Studio-bound image available to tag on this canvas. Returns the reference node ID and @alias. Reuses a matching card and does not generate or replace media.',{...studioMutation,canvas_id:text,concept_id:text,expected_revision:{type:'integer',minimum:0}},['project_id','canvas_id','concept_id','operation_id']],
  ['canvas.preview_edits','Preview up to 30 full put_card/put_scene records or select edits together. Does not save or generate. Preserve this exact operation, base revision, edits and proposal hash for apply.',{...studioMutation,canvas_id:text,base_revision:{type:'integer',minimum:0},edits:{type:'array',minItems:1,maxItems:30,items:{type:'object'}},links:{type:'array',maxItems:64,items:schema({node_id:text,shot_id:text,concept_id:text},['node_id'])},episode:text,confirm_removal:flag},['project_id','canvas_id','operation_id','base_revision','edits']],
  ['canvas.apply_edits','Apply the exact reviewed edit proposal once and update the native cache from accepted records without re-reading every card. No generation. An uncertain reply requires inspection, never a new operation.',{...studioMutation,canvas_id:text,base_revision:{type:'integer',minimum:0},edits:{type:'array',minItems:1,maxItems:30,items:{type:'object'}},proposal_hash:text,links:{type:'array',maxItems:64,items:schema({node_id:text,shot_id:text,concept_id:text},['node_id'])},episode:text,confirm_removal:flag},['project_id','canvas_id','operation_id','base_revision','edits','proposal_hash']],
  ['canvas.select_outputs','Verify and select 1-8 completed outputs together, using exact node/run/asset IDs, one edit and one native cache update. Preserves references and previous run history; never generates.',{...studioMutation,canvas_id:text,selections:{type:'array',minItems:1,maxItems:8,items:schema({node_id:text,run_id:text,asset_id:text},['node_id','run_id','asset_id'])},episode:text},['project_id','canvas_id','operation_id','selections']],
  ['agent.reference', 'Read shared production techniques or the detailed Storycraft MCP workflows.', {topic:{enum:['production','workflows']}}, []],
  ['agent.send', 'Send a message to the desktop Responses Agent on a shot. Reuse operation_id to check the same message without sending it again.', {...mutation,shot_id:text,message:{type:'string',maxLength:6000}}, ['project_id','shot_id','operation_id','message']],
  ['agent.status', 'Read the desktop Agent reply and status for a previously sent MCP operation.', {operation_id:operation}, ['operation_id']],
  ['audio.connection', 'Check whether Storycraft has an ElevenLabs key configured for this session, without revealing the key or contacting the provider.', {}, []],
  ['audio.generate', 'Generate an explicitly requested ElevenLabs sound effect or voice take with the key held by Storycraft. Saves the take on the destination concept and returns an operation ID. Use audio.status for the result, and reuse the same ID if the reply is lost.', {...mutation,concept_id:text,mode:{enum:['effect','voice']},text:{type:'string',maxLength:5000},name:{type:'string',maxLength:100},voice_id:{type:'string',maxLength:64},duration_seconds:{type:'number',minimum:0.5,maximum:30},confirm:{const:true}},['project_id','operation_id','concept_id','mode','text','confirm']],
  ['audio.status', 'Read the saved ElevenLabs operation and the exact local asset and audio alias after import. Does not submit or retry generation.', {...mutation}, ['project_id','operation_id']],
  ['canvas.quote_batch','Quote 1-8 independent canvas nodes concurrently through one Studio connection. Does not generate.',{...project,targets:{type:'array',minItems:1,maxItems:8,items:schema({canvas_id:text,node_id:text},['canvas_id','node_id'])},concurrency:{type:'integer',minimum:1,maximum:8}},['project_id','targets']],
  ['canvas.run_batch','Save an approved batch before dispatching its nodes concurrently. Reusing the batch operation never resubmits accepted or unknown entries.',{...mutation,approved_batch:{type:'object'},confirm:{const:true}},['project_id','operation_id','approved_batch','confirm']],
  ['canvas.batch_status','Return one durable batch summary. Refresh only due runs, in parallel with shared connection and 30-120 second backoff. Optional verified run IDs reconcile unknown acceptance without submitting.',{...project,batch_id:text,recoveries:{type:'array',maxItems:8,items:schema({provider_operation_id:text,run_id:text},['provider_operation_id','run_id'])}},['project_id','batch_id']],
  ['canvas.resume_batch','Continue pending unsubmitted steps of 1-8 already-bound approved runs. Uses the original immutable scope, budget and submission IDs; never creates a new run. Requires confirmation. Lost replies require read-only reconciliation.',{...project,batch_id:text,provider_operation_ids:{type:'array',minItems:1,maxItems:8,items:text},confirm:{const:true}},['project_id','batch_id','provider_operation_ids','confirm']],
  ['canvas.quote_node','Quote one fresh take for a saved Studio canvas node.',{...project,canvas_id:text,node_id:text},['project_id','canvas_id','node_id']],
  ['canvas.run_node','Generate one Studio node using its approved quote and save its run ID on the node.',{...studioMutation,canvas_id:text,node_id:text,approved_quote:{type:'object'},confirm:{const:true}},['project_id','canvas_id','node_id','operation_id','approved_quote','confirm']],
  ['canvas.recover_run','Read a Studio run and save its verified outputs on the matching canvas node.',{...mutation,canvas_id:text,node_id:text,run_id:text},['project_id','canvas_id','node_id','run_id','operation_id']],
  ['canvas.reconcile_run','Read one saved whole-canvas Studio run and record changed receipts. Checks the saved quote, scope and budget. With continue_pending:true and confirm:true, advances pending submissions on that same run only.',{...project,canvas_id:text,run_id:text,approved_quote:{type:'object'},continue_pending:flag,confirm:{const:true}},['project_id','canvas_id','run_id','approved_quote']],
  ['canvas.import_board', 'Cache a normalized Studio canvas in a project. Optionally select it for Concepts or link and select it for a storyboard episode.', { ...mutation, board:{type:'object',additionalProperties:true}, episode:text, concept:flag }, ['operation_id','project_id','board']],
  ['canvas.add_note', 'Add a movable text card to the native story canvas.', { ...mutation,note:schema({id:text,title:text,text,x:{type:'number'},y:{type:'number'},concept_id:{type:['string','null']}},['id','title','text','x','y']) }, ['operation_id','project_id','note']],
  ['canvas.story_plan', 'Plan a Studio board from the native story canvas, with notes and sourced relationships.', { ...project,canvas_id:{type:'string',format:'uuid'},bindings:{type:'object'},options:{type:'object'} }, ['project_id','canvas_id']],
  ['canvas.plan', 'Build Studio canvas edits from native scene groups, shots and their selected references. Supply verified Library asset bindings for local media. Preview the edits with BFL Studio MCP before saving. This tool never writes to Studio or runs generation.', { ...project, canvas_id: {type:'string',format:'uuid'}, bindings:{type:'object',additionalProperties:true} }, ['project_id','canvas_id']],
  ['ping', 'Inspect the live Storycraft control connection.', {}, []],
  ['workspace.get', 'Read the live workspace document. Runtime bearer tokens are not document fields.', {}, []],
  ['ui.navigate', 'Open or focus a native Storycraft view in the active project. To show a concept, use page story_canvas and its exact concept_id. Set preview_selected_image only to open the selected original image at full size. Navigation does not change the project or its selected takes.', { ...project, page: { enum: ['storyboard', 'production_canvas', 'canvas', 'story_canvas', 'sequencer', 'library', 'settings'] }, concept_id: text, shot_id: text, node_id: text, episode: text, preview_selected_image: flag }, ['project_id', 'page']],
  ['provider.status', 'Read the selected backend and agent-owned Studio MCP routing. This does not claim that the external MCP client is authenticated.', {}, []],
  ['provider.select', 'Select Studio MCP or Easel for new requests without changing saved jobs or copying any credentials.', {operation_id:operation,backend:{enum:['BflStudio','Easel']}}, ['operation_id','backend']],
  ['projects.list', 'List project IDs and document counts.', {}, []],
  ['projects.get', 'Read one complete project.', project, ['project_id']],
  ['projects.create', 'Create a fresh project without changing existing projects.', { operation_id: operation, name: text, notes: text, activate: flag }, ['operation_id', 'name']],
  ['projects.update', 'Edit project name or notes.', { ...mutation, name: text, notes: text }, ['operation_id', 'project_id']],
  ['projects.activate', 'Show an existing project in the live UI.', mutation, ['operation_id', 'project_id']],
  ['projects.clone', 'Clone a project with fresh internal IDs and preserved prompt provenance. Jobs and shot output choices are cleared.', { ...mutation, name: text, preserve_assets: flag, preserve_reference_images: flag, collection: text, activate: flag }, ['operation_id', 'project_id', 'name']],
  ['categories.list', 'List built-in and project-specific concept categories.', project, ['project_id']],
  ['categories.create', 'Create a project-specific concept category with a semantic provider role.', { ...mutation, name: text, kind: { enum: ['Character', 'Prop', 'Location', 'Style', 'Moodboard'] } }, ['operation_id', 'project_id', 'name']],
  ['concepts.list', 'List reusable concept outputs and actual image variants. Search by title or @handle.', { ...project, category_id: text, search: text }, ['project_id']],
  ['concepts.graph', 'Read a concept production graph and its connected inputs.', { ...project, concept_id: text }, ['project_id', 'concept_id']],
  ['concepts.create', 'Create a reusable output and editable production graph. Description is short semantic identity; put the image-generation instructions in generator_prompt.', { ...mutation, title: text, category_id: text, description: text, reference_name: text, generator_prompt: text, workflow: { enum: ['Blank', 'Simple', 'CharacterSheet', 'CategoryDefault'] } }, ['operation_id', 'project_id', 'title']],
  ['concepts.update', 'Update a concept output, selected image or short semantic description.', { ...mutation, concept_id: text, title: text, description: text, category_id: text, reference_name: text, asset_id: { type: ['string', 'null'] }, reference_assets: strings, selected_variant: { type: ['string', 'null'] }, reference_consent: flag, source_prompt_ids: strings }, ['operation_id', 'project_id', 'concept_id']],
  ['nodes.create', 'Add a generator, references, style or prompt stage to a concept graph.', { ...mutation, concept_id: text, title: text, role: { enum: ['Generator', 'References', 'Prompt', 'Style'] },generator_task:generatorTask,character_sheet_options:{anyOf:[characterSheet,{type:"null"}]}, prompt: text, asset_ids: strings, reference_consent: flag }, ['operation_id', 'project_id', 'concept_id', 'title', 'role']],
  ['nodes.update', 'Edit a graph stage without changing its identity or graph scope.', { ...mutation, node_id: text, title: text, prompt: text,generator_task:generatorTask,character_sheet_options:{anyOf:[characterSheet,{type:"null"}]}, reference_name: text, asset_id: { type: ['string', 'null'] }, reference_assets: strings, selected_variant: { type: ['string', 'null'] }, reference_consent: flag, source_prompt_ids: strings, x: { type: 'number' }, y: { type: 'number' }, graph_position: { type: 'array', items: { type: 'number' }, minItems: 2, maxItems: 2 } }, ['operation_id', 'project_id', 'node_id']],
  ['nodes.connect', 'Connect compatible stages. Concept-to-shot connections require the explicit asset_id.', { ...mutation, from_id: text, to_id: text, asset_id: text }, ['operation_id', 'project_id', 'from_id', 'to_id']],
  ['nodes.disconnect', 'Disconnect one graph edge without deleting either stage or its media.', { ...mutation, from_id: text, to_id: text }, ['operation_id','project_id','from_id','to_id']],
  ['concepts.bind', 'Bind one actual concept image variant to a storyboard shot.', { ...mutation, concept_id: text, shot_id: text, asset_id: text }, ['operation_id', 'project_id', 'concept_id', 'shot_id', 'asset_id']],
  ['concepts.unbind', 'Remove a concept from one shot, preserving the concept, its variants and other shot bindings.', {...mutation,concept_id:text,shot_id:text}, ['operation_id','project_id','concept_id','shot_id']],
  ['scenes.create', 'Create a scene in an explicit editorial collection.', { ...mutation, title: text, description: text, collection: text, location_ids: strings }, ['operation_id', 'project_id', 'title']],
  ['scenes.update', 'Update scene metadata. location_ids refer to existing source prompt records.', { ...mutation, scene_id: text, title: text, description: text, collection: text, location_ids: strings }, ['operation_id', 'project_id', 'scene_id']],
  ['shots.create', 'Create an ordered shot with authored anchor/video prompts and source-history IDs.', { ...mutation, scene_id: text, title: text, description: text, anchor_prompt: text, camera: { type: 'string', maxLength: 500 }, duration: { type: 'number', exclusiveMinimum: 0 }, generation, prompt_ids: strings, use_anchor: flag }, ['operation_id', 'project_id', 'scene_id', 'title']],
  ['shots.update', 'Update authored shot metadata or choose existing output assets. edit uses an exclusive out_frame on the selected video asset.', { ...mutation, shot_id: text, scene_id: text, title: text, description: text, prompt: text, anchor_prompt: text, camera: { type: 'string', maxLength: 500 }, duration: { type: 'number', exclusiveMinimum: 0 }, generation, prompt_ids: strings, use_anchor: flag, asset_id: { type: ['string', 'null'] }, anchor_asset_id: { type: ['string', 'null'] }, video_asset_id: { type: ['string', 'null'] }, edit: { anyOf: [{ type: 'null' }, schema({ asset_id: text, in_frame: { type: 'integer', minimum: 0 }, out_frame: { type: 'integer', minimum: 1 }, fps_num: { type: 'integer', minimum: 1 }, fps_den: { type: 'integer', minimum: 1 } }, ['asset_id', 'in_frame', 'out_frame', 'fps_num', 'fps_den'])] } }, ['operation_id', 'project_id', 'shot_id']],
  ['shots.capture_boundary', 'Capture the last retained frame of the previous same-scene shot in the background and bind it as the exact start frame. Reuse operation_id to reconcile replay.', { ...mutation, shot_id: text }, ['operation_id', 'project_id', 'shot_id']],
  ['shots.boundary_status', 'Read a saved outgoing-frame capture status and provenance.', { operation_id: operation }, ['operation_id']],
  ['assets.import', 'Copy a canonical local project-media file into workspace assets, at most 32 MiB. No remote download.', { ...mutation, path: text, name: text, session: text }, ['operation_id', 'project_id', 'path']],
  ['library.upload', 'Upload exact reviewed local media to the connected Studio Library. Reuse the UUID and identical inputs to retrieve its receipt or finish an acknowledged upload. Uncertain creation or byte transfer is held. No generation or selection changes.', {...project,...reviewedUpload}, ['project_id',...Object.keys(reviewedUpload)]],
  ['library.upload_batch', 'Upload 1-8 independently reviewed files to the Studio Library through one connection. Each item owns a distinct resumable operation UUID. Returns results per item and stops starting uploads when the transport fails. No generation or selection changes.', {...project,items:{type:'array',minItems:1,maxItems:8,items:schema(reviewedUpload,Object.keys(reviewedUpload))},concurrency:{type:'integer',minimum:1,maximum:4,default:2}}, ['project_id','items']],
  ['library.inspect', 'Preview up to eight exact Studio asset IDs as unbound Library candidates. An optional request ID verifies the asset is one of its outputs. Read-only and inline previews only.', {...project,items:{type:'array',minItems:1,maxItems:8,items:schema({asset_id:text,request_id:{type:'string',format:'uuid'}},['asset_id'])}}, ['project_id','items']],
  ['library.download', 'Download one selected exact Studio Library asset to the standard workspace cache under an explicit byte limit. Return its canonical local path, media kind and SHA-256.', {...project,...reviewedDownload}, ['project_id','asset_id','max_bytes']],
  ['library.download_batch', 'Download 1-8 reviewed exact Studio Library originals through one connection. Each item requires its own byte limit. Returns ordered results and stops starting pending downloads on permission or transport failure. Studio media:download access is required for transfers.', {...project,items:{type:'array',minItems:1,maxItems:8,items:schema(reviewedDownload,['asset_id','max_bytes'])},concurrency:{type:'integer',minimum:1,maximum:4,default:2}}, ['project_id','items']],
  ['variants.select', 'Select one real image variant globally or as an explicit per-shot override.', { ...mutation, node_id: text, concept_id: text, asset_id: text, shot_id: text }, ['operation_id', 'project_id', 'asset_id']],
  ['generation.mcp_pending', 'Read durable Studio requests waiting for the connected MCP agent, including frozen selected-image hashes. Does not generate or connect to a browser.', {project_id:text}, []],
  ['generation.mcp_cancel', 'Cancel an unclaimed local MCP queue entry and release its target. A frozen provider call cannot be cancelled here; preserve and recover its receipt.', {...mutation,preparation_id:text,confirm:{const:true}}, ['operation_id','project_id','preparation_id','confirm']],
  ['generation.mcp_adopt', 'Adopt an existing completed Studio receipt for local output import only. Preserve its saved provider request ID; this cannot create or retry generation.', {...mutation,preparation_id:text,request_id:text,output_ids:strings,confirm:{const:true}}, ['operation_id','project_id','preparation_id','request_id','output_ids','confirm']],
  ['generation.mcp_bind', 'Bind every frozen local reference hash to an actual Studio Library asset and freeze the exact generate call. Reuse its provider operationId for recovery; this tool never spends credits.', {...mutation,preparation_id:text,bindings:{type:'array',maxItems:10,items:schema({asset_id:text,sha256:{type:'string',pattern:'^[0-9a-f]{64}$'},remote_asset_id:text},['asset_id','sha256','remote_asset_id'])}}, ['operation_id','project_id','preparation_id','bindings']],
  ['generation.mcp_receipt', 'Record a Studio MCP acceptance or recovered result for the existing frozen operation. Retains IDs and provenance; never submits generation. Missing request_id is allowed only for unknown acceptance.', {...mutation,preparation_id:text,provider_operation_id:text,request_id:{type:['string','null']},state:{enum:['queued','running','completed','ready','failed','submission_unknown','cancelled']},output_ids:strings}, ['operation_id','project_id','preparation_id','provider_operation_id','state','output_ids']],
  ['generation.mcp_import', 'Verify and copy a locally downloaded Studio result in the background, then attach it through the native owner. Requires a completed receipt, matching output ID, SHA and bytes; no remote URL or browser.', {...mutation,preparation_id:text,remote_asset_id:text,path:text,sha256:{type:'string',pattern:'^[0-9a-f]{64}$'},bytes:{type:'integer',minimum:1,maximum:536870912}}, ['operation_id','project_id','preparation_id','remote_asset_id','path','sha256','bytes']],
  ['generation.mcp_import_status', 'Read the durable status of an MCP result import. Replaying its same operation never duplicates an asset or selects the take again.', {operation_id:operation}, ['operation_id']],
  ['generation.prepare', 'Freeze local selected images and one reviewed generation without provider calls. Timed keyframes require a supported keyframe model. For native Studio character sheets use the canvas planner and Studio canvas quote.', { ...mutation, shot_id: text, node_id: text, kind: { enum: ['Image', 'Video'] },source_asset_id:text,character_sheet:characterSheet, camera: { type: 'string', maxLength: 500 }, prompt: text, model: text, resolution: text, aspect_ratio: text, seconds: { type: 'integer', minimum: 1 }, timed_keyframes: { type: 'array', maxItems: 9, items: schema({seconds:{type:'number',exclusiveMinimum:0,maximum:20},asset_id:text},['seconds','asset_id']) } }, ['operation_id', 'project_id', 'kind']],
  ['generation.status', 'Inspect a preparation, frozen request or submitted job.', { preparation_id: text }, ['preparation_id']],
  ['generation.recover', 'Read an existing submission or retry its completed-output download. Never sends a generation POST.', { preparation_id: text }, ['preparation_id']],
  ['generation.discard', 'Release a local pending or ready preparation without submitting it.', { preparation_id: text }, ['preparation_id']],
  ['generation.detach', 'Release an unknown submission or Studio output awaiting import from its local target. Preserve its status/receipt; no provider cancellation. Late output stays in the library without changing selection.', { ...mutation, preparation_id: text, reason: {type:'string',minLength:10,maxLength:500}, confirm: {const:true} }, ['operation_id','project_id','preparation_id','reason','confirm']],
  ['generation.submit', 'Confirm a frozen request. Studio queues it for the connected MCP agent; Easel submits once. The preparation ID reconciles replay.', { preparation_id: text, confirm: { const: true } }, ['preparation_id', 'confirm']],
  ['concept.render', 'Prepare one selected generator with explicit authorization. Studio work enters the native MCP queue for an agent to process.', { ...mutation, node_id: text,source_asset_id:text,character_sheet:characterSheet, confirm: { const: true } }, ['operation_id', 'project_id', 'node_id', 'confirm']],
  ['scene.render', 'Render a scene or collection serially through Storycraft; originals remain intact. stills lists shot IDs rendered as images instead of video. Requires explicit confirmation.', { ...mutation, scene_id: text, collection: text, confirm: { const: true }, anchors: flag, stills: strings, model: text, resolution: text, aspect_ratio: text, skip_existing: flag, max_shots: { type: 'integer', minimum: 1 } }, ['operation_id', 'project_id', 'confirm']],
  ['scene.status', 'Inspect a saved scene-render batch and its tasks.', { render_id: text }, ['render_id']],
  ['scene.resume', 'Resume an existing scene-render batch without duplicating accepted jobs.', { render_id: text, confirm: { const: true } }, ['render_id', 'confirm']],
  ['timeline.selection', 'Read the active Sequencer shot, exact 24 fps timeline/source ranges, adjacent shots, and edit revision. Does not write or generate.', {}, []],
  ['timeline.stage_dialogue', 'Stage an already imported audio asset as an unaccepted alternate for the whole selected video clip. Use the current timeline.selection revision; never replaces the cut or calls a provider.', { project_id: text, shot_id: text, revision: text, audio_asset_id: text }, ['project_id', 'shot_id', 'revision', 'audio_asset_id']],
  ['timeline.export', 'Export a local collection timeline after its media exists; does not generate media.', { ...mutation, collection: text, scene_id: text, width: { type: 'integer', minimum: 16 }, height: { type: 'integer', minimum: 16 } }, ['operation_id', 'project_id']],
  ['timeline.status', 'Inspect a local timeline export.', { export_id: text }, ['export_id']],
];

export const tools = [
  { name: 'storycraft_command', description: 'Execute a documented Storycraft method against the live GUI document owner. Document mutations require params.operation_id. Generation/render submission requires explicit confirm:true; never retry an ambiguous submission with a new identity.', inputSchema: schema({ method: text, params: { type: 'object', additionalProperties: true } }, ['method', 'params']) },
  ...definitions.map(([method, description, properties, required]) => ({ name: `storycraft_${method.replaceAll('.', '_')}`, description, inputSchema: schema(properties, required) })),
];
const byName = new Map(definitions.map(([method]) => [`storycraft_${method.replaceAll('.', '_')}`, method]));
const libraryCommands = new Map([
  ['library.upload',libraryUpload],['library.upload_batch',libraryUploadBatch],
  ['library.inspect',libraryInspect],['library.download',libraryDownload],['library.download_batch',libraryDownloadBatch],
]);

// The desktop Agent uses the same tool catalog and dispatch as stdio clients.
export async function agentTool(request, socket) {
  const catalog = tools.filter(t => t.name !== 'storycraft_command' && !t.name.startsWith('storycraft_agent_'))
    .map(t => t.name === 'storycraft_generation_submit'
      ? {...t, description: 'Submit one confirmed preparation through the native generation worker and return its status.'}
      : t);
  if (request.name === 'find_storycraft_tools') {
    const query = request.args.query;
    if (typeof query !== 'string' || !query.trim()) throw Error('Specify a tool name or a short workflow query.');
    const words = query.toLowerCase().replaceAll('storycraft_', '').split(/[^a-z0-9]+/).filter(Boolean);
    const ranked = catalog.map(tool => {
      const name = tool.name.toLowerCase();
      const text = name + ' ' + tool.description.toLowerCase();
      return { tool, score: words.every(word => text.includes(word))
        ? words.filter(word => name.includes(word)).length + 1 : 0 };
    });
    return ranked.filter(x => x.score).sort((a, b) => b.score - a.score)
      .slice(0, 6).map(x => x.tool);
  }
  if (request.name !== 'call_storycraft_tool') throw Error('Unknown Agent function.');
  const { tool, arguments: args } = request.args;
  const entry = catalog.find(entry => entry.name === tool);
  if (!entry) throw Error('Discover the exact Storycraft tool name first.');
  if (!args || typeof args !== 'object' || Array.isArray(args)) throw Error('Tool arguments must be an object.');
  const params = {...args};
  if (entry.inputSchema.required.includes('project_id') && params.project_id == null) {
    params.project_id = request.project_id;
  }
  if (entry.inputSchema.required.includes('operation_id') && params.operation_id == null) {
    params.operation_id = request.operation_id;
  }
  let method = byName.get(tool);
  if (method === 'generation.submit') method = 'generation.submit_desktop';
  return command(method, params, socket);
}

export async function startMcp(socketPath = defaultSocket()) {
  const sdk = mcpSdkDirectory();
  const load = relative => import(pathToFileURL(join(sdk, relative)).href);
  const [{ Server }, { StdioServerTransport }, { ListToolsRequestSchema, CallToolRequestSchema }] = await Promise.all([load('server/index.js'), load('server/stdio.js'), load('types.js')]);
  const server = new Server({ name: 'storycraft', version: '0.0.1-rc2' }, { capabilities: { tools: {} } });
  server.setRequestHandler(ListToolsRequestSchema, async () => ({ tools }));
  server.setRequestHandler(CallToolRequestSchema, async request => {
    try {
      const args = request.params.arguments || {};
      const method = request.params.name === 'storycraft_command' ? args.method : byName.get(request.params.name);
      if (typeof method !== 'string') throw new Error('Unknown Storycraft tool');
      const params = request.params.name === 'storycraft_command' ? args.params : args;
      const result = await command(method, params || {}, socketPath);
      if(method==='canvas.inspect'||method==='library.inspect') {
        const {preview_content,...data}=result;
        return {content:[{type:'text',text:JSON.stringify(data)},...(preview_content??[])],structuredContent:data};
      }
      return { content: [{ type: 'text', text: JSON.stringify(result) }], structuredContent: result && typeof result === 'object' && !Array.isArray(result) ? result : { result } };
    } catch (error) { return { isError: true, content: [{ type: 'text', text: error.message }] }; }
  });
  server.onerror = error => process.stderr.write(`Storycraft MCP: ${error.message}\n`);
  await server.connect(new StdioServerTransport());
  return server;
}

async function main() {
  const args = process.argv.slice(2);
  let socket = defaultSocket();
  const socketIndex = args.indexOf('--socket');
  if (socketIndex >= 0) { if (!args[socketIndex + 1]) throw new Error('--socket needs a path'); socket = resolve(args[socketIndex + 1]); args.splice(socketIndex, 2); }
  if (args[0] === '--call') {
    if (!args[1]) throw new Error('--call needs a method and optional JSON params');
    const result = await command(args[1], args[2] ? JSON.parse(args[2]) : {}, socket);
    process.stdout.write(JSON.stringify(result) + '\n');
    return;
  }
  if (args[0] === '--agent-tool' && args.length === 1) {
    let input = '';
    for await (const chunk of process.stdin) {
      input += chunk;
      if (Buffer.byteLength(input) > MAX_REQUEST) throw Error('Agent tool request exceeds 256 KiB');
    }
    let output;
    try {
      output = { result: await agentTool(JSON.parse(input), socket) };
    } catch (error) {
      output = { error: error.message };
    }
    const encoded = JSON.stringify(output);
    process.stdout.write(Buffer.byteLength(encoded) <= 32000 ? encoded
      : JSON.stringify({ error: 'Tool output was too large for chat. Use a narrower read or inspect the operation by ID.' }));
    return;
  }
  if (args.length) throw new Error('Usage: storycraft-mcp.mjs [--socket PATH] [--call METHOD JSON]');
  await startMcp(socket);
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) main().catch(error => { process.stderr.write(error.message + '\n'); process.exitCode = 1; });
