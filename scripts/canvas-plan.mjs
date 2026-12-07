import { createHash } from 'node:crypto';

// The planner reads one native snapshot. Only the external Studio client can
// preview, save or quote its proposed edits.
export function canvasPlan(project, canvasId, bindings = {}) {
  const assets = new Map(project.assets.map(a => [a.id, a]));
  const nodes = new Map(project.nodes.map(n => [n.id, n]));
  const audioVariants = new Map();
  for (const concept of nodes.values()) {
    for (const take of concept.audio_assets || []) {
      if (!concept.concept_kind || !/^aud-[a-f0-9]{28}$/.test(take.alias) || audioVariants.has(take.alias)) {
        throw Error('Invalid or ambiguous Concept audio alias '+take.alias);
      }
      audioVariants.set(take.alias, take.asset_id);
    }
  }
  const edits = [], warnings = [], refs = new Map(), aliases = new Map();
  const id = key => {
    if (bindings.ids?.[key]) return bindings.ids[key];
    const bytes = createHash('sha256').update(JSON.stringify([canvasId, project.id, key])).digest().subarray(0, 16);
    bytes[6] = (bytes[6] & 15) | 128;
    bytes[8] = (bytes[8] & 63) | 128;
    return bytes.toString('hex').replace(/^(........)(....)(....)(....)(.*)$/, '$1-$2-$3-$4-$5');
  };
  function aliasFor(key, hint) {
    const base = (hint || 'reference').toLowerCase().replace(/[^a-z0-9_-]+/g, '-').replace(/^[^a-z0-9]+|[-_]+$/g,'').slice(0,32) || 'reference';
    let alias = base;
    for (let i=2; aliases.has(alias) && aliases.get(alias)!==key; i++) alias = base.slice(0,31-String(i).length)+'-'+i;
    aliases.set(alias,key);
    return alias;
  }
  const card = (key, name, kind, position, fields) => ({type:'put_card', card:{id:id(key),name:name.slice(0,120),kind,position,...fields}});
  const remote = a => bindings.assets?.[a?.id]?.assetId || a?.remote_asset_id;
  function reference(assetId, hint) {
    if (refs.has(assetId)) return refs.get(assetId);
    const asset = assets.get(assetId), chosen = remote(asset);
    if (!chosen || !['Image','Video','Audio'].includes(asset?.kind)) throw Error('No verified Studio media for reference '+assetId);
    const key='ref/'+assetId, kind=asset.kind.toLowerCase();
    const alias=aliasFor(key, bindings.assets?.[assetId]?.alias || hint || asset.name);
    const position={x:0,y:0};
    const row=card(key,asset.name,kind,position,{alias,supplied:true,selections:{[kind]:{assetId:chosen}}});
    refs.set(assetId,row.card); edits.push(row);
    return row.card;
  }
  const sheets = new Map();
  function characterSheet(conceptId) {
    if (sheets.has(conceptId)) return sheets.get(conceptId);
    const options = bindings.characterSheets[conceptId];
    const c=nodes.get(conceptId);
    if(c?.concept_kind!=='Character') throw Error('Character sheet requires a character concept: '+conceptId);
    const source=reference(options.asset || c.selected_variant || c.asset,c.reference_name);
    const key='sheet/'+conceptId;
    const generator=project.nodes.find(n=>n.graph_scope===conceptId && n.generator_task==='CharacterSheet');
    const native=generator?.character_sheet_options || {};
    const sheet=card(key,options.name || c.title+' - character sheet','sheet',{x:0,y:0},{
      alias:aliasFor(key,options.alias || c.reference_name+'-sheet'), inputs:[source.id],
      preset:options.preset || native.preset || 'video-pack',sheetMode:native.mode || 'quality',
      sheetInstruction:options.instruction || native.instruction || ''
    });
    edits.push(sheet);
    sheets.set(conceptId,sheet.card);
    return sheet.card;
  }
  const sceneEdits=[], shotEdits=[], sequence=[];
  const misses = [];
  for (const [i,scene] of project.scenes.entries()) {
    const sceneKey='scene/'+scene.id, sceneId=id(sceneKey), shots=project.shots.filter(s=>s.scene===scene.id);
    const position={x:0,y:0};
    const sceneCard={id:sceneId,name:(String(i+1).padStart(2,'0')+' · '+scene.title).slice(0,120),position};
    const sceneImages=new Set(), note=[], mentions=new Set();
    for(const shot of shots) {
      const selectedAsset=assets.get(shot.video_asset || shot.asset);
      const name=bindings.names?.[shot.id] || shot.title;
      note.push([shot.source_status, name, shot.edit ? 'Source '+shot.edit.in_frame+'–'+shot.edit.out_frame+' frames' : ''].filter(Boolean).join('  '));
      if(shot.black_gap) continue;
      const chosen=remote(selectedAsset);
      const kind=selectedAsset?.kind === 'Image' ? 'image' : 'video';
      if(selectedAsset && !chosen) {
        misses.push({shot:shot.id,name,kind});
        continue;
      }
      const mapping=bindings.shots?.[shot.id] || {};
      const inputs=[], handles=new Map();
      function addInput(asset,localAlias,conceptId) {
        const options = bindings.characterSheets?.[conceptId];
        const concept = nodes.get(conceptId);
        const useSheet = options && !chosen && kind === 'video' && !shot.use_anchor &&
          asset === (options.asset || concept.selected_variant || concept.asset);
        const r = useSheet ? characterSheet(conceptId) : reference(asset,localAlias);
        if (!inputs.includes(r.id)) inputs.push(r.id);
        if (localAlias) {
          if(handles.has(localAlias) && handles.get(localAlias)!==r.alias) throw Error('Ambiguous @'+localAlias+' in '+name);
          handles.set(localAlias,r.alias);
        }
        mentions.add('@'+r.alias);
        if (r.kind==='image') sceneImages.add(r.id);
      }
      if(shot.use_anchor && shot.anchor_asset) addInput(shot.anchor_asset);
      for(const [concept,asset] of Object.entries(shot.concept_variants || {})) addInput(asset,nodes.get(concept)?.reference_name,concept);
      // Typed media nodes carry shot-local names in the native production graph.
      const target = project.nodes.find(n => n.shot_id === shot.id);
      const pending = target ? [target.id] : [];
      const seen = new Set(pending);
      while (pending.length) {
        const to = pending.pop();
        for (const [from, dest] of project.edges || []) {
          if (dest !== to || seen.has(from)) continue;
          seen.add(from);
          pending.push(from);
          const source = nodes.get(from);
          if (!source || source.concept_kind || !source.reference_name) continue;
          const ids = [...new Set([source.asset, ...(source.reference_assets || [])].filter(Boolean))];
          if (ids.length !== 1) throw Error('Expected one media asset for @'+source.reference_name);
          addInput(ids[0],source.reference_name);
        }
      }
      for(const ref of mapping.references || []) addInput(ref.asset,ref.name);
      const resolveMentions = text => text.replace(/(?<![\w-])@([a-zA-Z0-9_-]+)/g,(token,word)=>{
        if (/^aud-[a-f0-9]{28}$/.test(word)) {
          const asset = assets.get(audioVariants.get(word));
          const supplied = bindings.assets?.[asset?.id];
          const model = mapping.videoSettings?.model || shot.generation?.model || 'flux-3-omni';
          if (project.nodes.some(n => n.concept_kind && n.reference_name === word)) throw Error('Ambiguous '+token+' in '+name);
          if (kind !== 'video' || model !== 'flux-3-omni' || shot.use_anchor) throw Error(token+' requires FLUX 3.1 Omni reference mode');
          if (asset?.kind !== 'Audio' || !asset.sha256 || supplied?.sha256 !== asset.sha256 || !supplied?.assetId) {
            throw Error('No verified Studio audio with the saved hash for '+token);
          }
          addInput(asset.id, word);
          return '@'+handles.get(word);
        }
        if(handles.has(word)) return '@'+handles.get(word);
        const matches=project.nodes.filter(n=>n.concept_kind && n.reference_name===word);
        if(matches.length===1) {
          const concept=matches[0];
          addInput(concept.selected_variant || concept.asset,word,concept.id);
          return '@'+handles.get(word);
        }
        throw Error('Unresolved '+token+' in '+name);
      });
      const prompt=resolveMentions(shot.description || shot.anchor_prompt || '');
      const camera=kind==='video' ? (shot.camera ?? '') : '';
      if(typeof camera!=='string' || [...camera].length>500) throw Error(name+' camera direction must be a string of at most 500 characters');
      const resolvedCamera=resolveMentions(camera);
      if([...resolvedCamera].length>500) throw Error(name+' camera direction exceeds 500 characters after resolving references');
      if(inputs.length>14) throw Error(name+' exceeds the canvas limit of 14 inputs');
      const key='shot/'+shot.id;
      const alias=aliasFor(key,bindings.aliases?.[key] || 'shot-'+shot.id.slice(0,8));
      const fields={scene:sceneId,alias,inputs,prompt};
      if(chosen) Object.assign(fields,{supplied:true,selections:{[kind]:{assetId:chosen}}});
      if(kind==='video') {
        fields.camera=resolvedCamera;
        const options=shot.generation || {};
        const saved = options.studio_options || {};
        const controls = {};
        if (saved.generate_audio != null) controls.sound = saved.generate_audio;
        if (saved.generation_mode) controls.speed = saved.generation_mode;
        if (saved.prompt_upsampling) warnings.push(name+' uses prompt_upsampling, which Studio Canvas cannot set.');
        fields.videoSettings={model:options.model || 'flux-3-omni',duration:Math.max(5,Math.min(20,Math.round(options.seconds || shot.duration || 5))),aspect:options.aspect_ratio || '16:9',resolution:options.resolution || 'hd',mode:shot.use_anchor?'start':'references',...controls,...mapping.videoSettings};
      }
      const entry=card(key,name,kind,position,fields);shotEdits.push(entry);
    }
    sceneEdits.push({type:'put_scene',scene:sceneCard});
    const text=[scene.description, note.join('\n'), [...mentions].join(' ')].filter(Boolean).join('\n\n');
    shotEdits.push(card('notes/'+scene.id,'Cut notes','text',position,{scene:sceneId,text}));
    sequence.push({type:'put_scene',scene:{...sceneCard,inputs:[...sceneImages]}});
  }
  for (const conceptId of Object.keys(bindings.characterSheets || {})) characterSheet(conceptId);
  const companions = (bindings.companions || []).map(card => ({type:'put_card', card:structuredClone(card)}));
  const plan = {projectId:canvasId, edits:[...sceneEdits,...edits,...shotEdits,...sequence,...companions], localOnly:misses,warnings};
  compactLayout(plan, bindings.cardHeights || {});
  if (bindings.viewport) plan.edits.push({type:'viewport', viewport:bindings.viewport});
  return plan;
}

// A child's Studio position is relative to its scene. Shared cards use board coordinates.
function compactLayout(plan, measuredHeights) {
  const cards = plan.edits.filter(e => e.card).map(e => e.card);
  const byId = new Map(cards.map(c => [c.id,c]));
  const scenes = new Map(plan.edits.filter(e => e.scene).map(e => [e.scene.id,e.scene]));
  const uses = new Map();
  for (const card of cards) for (const input of card.inputs || []) {
    if (!uses.has(input)) uses.set(input, new Set());
    uses.get(input).add(card.scene || 'shared');
  }
  for (const card of cards) {
    const scopes = uses.get(card.id);
    if (!card.scene && scopes?.size === 1 && !scopes.has('shared')) card.scene = [...scopes][0];
  }
  function pack(group, x, y, columns) {
    const nextY = Array(columns).fill(y);
    for (const card of group) {
      const col = nextY.indexOf(Math.min(...nextY));
      card.position = {x:x+col*320, y:nextY[col]};
      const fallback = {sheet:384, video:card.supplied ? 260 : 448, text:400};
      nextY[col] += (measuredHeights[card.id] || fallback[card.kind] || 260) + 20;
    }
    return Math.max(...nextY) - y - 20;
  }
  let x=0, y=0, rowHeight=0, maxRight=0, index=0;
  for (const scene of scenes.values()) {
    const children = cards.filter(c => c.scene === scene.id);
    children.sort((a,b) => Number(b.kind === 'text') - Number(a.kind === 'text'));
    const columns = Math.max(1, Math.min(4,children.length));
    const height = pack(children,18,56,columns);
    scene.position = {x,y};
    // Studio expands scene bounds to reserve space below every card for its controls.
    const reservedBottom = children.reduce((bottom,c) => Math.max(bottom,c.position.y+510),0);
    scene.size = {width:columns*320+34, height:Math.max(height+92,reservedBottom,320)};
    maxRight = Math.max(maxRight,x+scene.size.width);
    rowHeight = Math.max(rowHeight,scene.size.height);
    if (++index % 2 === 0) {
      y += rowHeight+36;
      x = 0;
      rowHeight = 0;
    } else {
      x += scene.size.width+36;
    }
  }
  for (const {scene} of plan.edits) if (scene) {
    const layout = scenes.get(scene.id);
    Object.assign(scene,{position:layout.position,size:layout.size});
    if (scene.inputs) {
      const shared = scene.inputs.filter(id => {
        const ref = byId.get(id);
        return ref && !ref.scene && ['image','text'].includes(ref.kind);
      });
      scene.inputs = shared.length <= 14 ? shared : [];
      if (shared.length > 14) plan.warnings.push(scene.name+' exceeds 14 shared scene inputs.');
    }
  }
  pack(cards.filter(c => !c.scene),maxRight+36,56,3);
}
