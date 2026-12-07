import {readFile} from 'node:fs/promises';
import {basename, dirname, join, resolve} from 'node:path';
import {pathToFileURL} from 'node:url';
import {withStudioCanvas} from './studio-canvas-client.mjs';
import {concurrent} from './studio-batch.mjs';

function pair(value, a, b) {
  const xy = Array.isArray(value) ? value : [value?.[a], value?.[b]];
  return xy.length === 2 && xy.every(Number.isFinite) ? xy : null;
}

function normalize({id, title, revision, scenes, nodes, source, bindings, coverage, cached}) {
  const groups = [], origins = new Map(), fallback = [], reused = [];
  let right = 0;
  for (const scene of scenes) {
    const old = cached?.groups?.find(g => g.id === scene.id);
    let xy = pair(scene.position, 'x', 'y');
    let size = pair(scene.size, 'width', 'height');
    if (!xy || !size) {
      (old ? reused : fallback).push(scene.id);
      xy ??= old?.xy ?? [right, 0];
      if (!size) {
        const children = nodes.filter(c => c.scene === scene.id);
        size = old?.size ?? children.reduce(([w,h], c) => [
          Math.max(w,(c.position?.x ?? 0)+320), Math.max(h,(c.position?.y ?? 0)+244)
        ],[360,260]);
      }
    }
    groups.push({id:scene.id, name:scene.name ?? scene.id, xy, size, inputs:scene.inputs ?? []});
    right = Math.max(right, xy[0] + size[0] + 48);
    origins.set(scene.id, xy);
  }
  const native = new Map();
  for (const [key,cardId] of Object.entries(bindings?.ids ?? {})) {
    const [kind,local] = key.split('/');
    if (kind === 'sheet') native.set(cardId,{local_concept:local});
    if (kind === 'shot') native.set(cardId,{local_shot:local});
    if (kind === 'ref') native.set(cardId,{local_asset:local});
  }
  for (const [local,c] of Object.entries(coverage?.concepts ?? {})) {
    native.set(c.cardId,{local_concept:local, local_asset:c.localAssetId || undefined});
  }
  const assets = new Map();
  for (const [local, value] of Object.entries(bindings?.assets ?? {})) {
    if (value.assetId) assets.set(value.assetId, local);
  }
  if (Array.isArray(bindings)) for (const row of bindings) {
    if (!row.ambiguous && row.rid && row.asset) assets.set(row.rid, row.asset);
  }
  const oldCards = new Map((cached?.cards ?? []).map(c=>[c.id,c]));
  const cards = nodes.map(c => {
    const at = pair(c.position, 'x', 'y');
    if (!at) throw Error('Missing position for Studio card '+c.id);
    const origin = c.scene ? origins.get(c.scene) : [0,0];
    if (!origin) throw Error('Unknown scene for Studio card '+c.id);
    const selected = c.selections?.[c.kind]?.assetId ?? c.selected ??
      Object.values(c.selections ?? {}).find(s=>s?.assetId)?.assetId;
    const old = oldCards.get(c.id);
    return {id:c.id, name:c.name ?? c.id, kind:c.kind, alias:c.alias,
      local_concept:old?.local_concept,local_shot:old?.local_shot,
      xy:[origin[0]+at[0],origin[1]+at[1]], scene:c.scene || undefined,
      inputs:c.inputs ?? [],text:c.text ?? c.prompt ?? '',
      selected_asset:selected,local_asset:assets.get(selected) ?? (selected && old?.selected_asset === selected ? old.local_asset : undefined), ...native.get(c.id)};
  });
  if (reused.length) source += '; cached geometry for '+reused.length+' groups';
  if (fallback.length) source += '; estimated geometry for '+fallback.length+' groups';
  return {id,title,revision,source,groups,cards};
}

export async function loadFile(path) {
  const data = JSON.parse(await readFile(path,'utf8'));
  if (Array.isArray(data.groups) && Array.isArray(data.cards)) return {...data,source:data.source || 'Saved board'};
  const records = data.records ?? data.edits;
  if (!Array.isArray(records)) throw Error('Expected a saved canvas board, plan or manifest.');
  let bindings;
  try { bindings = JSON.parse(await readFile(join(dirname(path),'bindings.json'),'utf8')); }
  catch (error) { if (error.code !== 'ENOENT') throw error; }
  const id = data.canvasId ?? data.projectId;
  const file = basename(path);
  let title = data.title ?? data.name ?? basename(file,'.json').replace(/[-_]/g,' ');
  if (data.records) {
    // Scene labels in these manifests refer to the nodes, not the entire board.
    try {
      const settings = JSON.parse(await readFile(join(dirname(path),'settings.json'),'utf8'));
      for (const board of settings.boards ?? []) {
        const hit = board.options?.boards?.find(b=>b.canvasId===id);
        if (hit?.title) title = hit.title;
      }
    } catch (error) { if (error.code !== 'ENOENT') throw error; }
  }
  // A saved plan may emit the scene again after creating its input cards.
  const finalRecords = (type, field) => [...new Map(records.filter(r=>r.type===type).map(r=>[r[field].id,r[field]])).values()];
  return normalize({id,title,revision:data.revision,source:'Saved '+(data.records?'manifest':'plan')+' '+file,
    scenes:finalRecords('put_scene','scene'),
    nodes:finalRecords('put_card','card'),coverage:data.coverage,bindings});
}

export async function loadStudio(call, id, cached, outline) {
  const read = args => call('read_canvas',{projectId:id,...args});
  const first = outline ?? await read({});
  if ((first.projectId && first.projectId!==id) || !Array.isArray(first.nodes) || !Array.isArray(first.scenes) || !Number.isInteger(first.revision)) {
    throw Error('Studio returned an incomplete canvas outline.');
  }
  if (cached?.id===id && cached.revision===first.revision
      && cached.cards.length===first.nodes.length && cached.groups.length===first.scenes.length) {
    return cached;
  }
  function checked(page) {
    if (page.revision != null && page.revision !== first.revision) throw Error('Canvas revision changed during the read. Reload the canvas.');
    return page;
  }
  let failed=false;
  const results=await concurrent(first.nodes,4,async brief=>{
    if(failed)throw Error('Canvas sync stopped after an earlier read failure.');
    try {
    const detail = checked(await read({section:'node',nodeId:brief.id,limit:10000})).node;
    if (!detail || detail.id !== brief.id) throw Error('Missing Studio card '+brief.id);
    const card={...brief,...detail};
    if (card.kind==='text') {
      let text=card.text ?? '';
      while (text.length < brief.textLength) {
        const next=checked(await read({section:'node',nodeId:brief.id,offset:text.length,limit:10000})).node;
        if (next?.id !== brief.id || !next.text) throw Error('Incomplete Studio text for '+brief.id);
        text += next.text;
      }
      card.text=text;
    }
      return card;
    } catch(error) {failed=true;throw error;}
  });
  const errors=results.filter(r=>!r.ok);
  if(errors.length)throw Error(errors.map(r=>r.error).join('; '));
  const nodes=results.map(r=>r.value);
  checked(await read({}));
  return normalize({id,title:first.title ?? first.name ?? cached?.title ?? 'Studio canvas',revision:first.revision,
    scenes:first.scenes,nodes,source:'Studio MCP revision '+first.revision,cached:cached?.id===id ? cached : null});
}

if (process.argv[1] && pathToFileURL(resolve(process.argv[1])).href===import.meta.url) {
  try {
    const [mode,source,server]=process.argv.slice(2);
    if (!source || !['file','studio'].includes(mode)) throw Error('Expected file PATH or studio CANVAS_ID.');
    let board;
    if (mode==='file') board=await loadFile(source);
    else {
      const chunks=[];
      for await (const chunk of process.stdin) chunks.push(chunk);
      const cached=JSON.parse(Buffer.concat(chunks).toString() || 'null');
      board=await withStudioCanvas(server || 'bfl-studio',call=>loadStudio(call,source,cached),{readOnly:true});
    }
    process.stdout.write(JSON.stringify(board));
  } catch (error) {
    console.error(error.message);
    process.exitCode=1;
  }
}
