import {readFileSync,realpathSync,statSync} from 'node:fs';
import path from 'node:path';
import {createHash} from 'node:crypto';

export function validateTimedKeyframes(frames,{firstFrame,kind,model,seconds,references,limit=10}={}) {
  frames??=[];
  if(!Array.isArray(frames))throw Error('Timed keyframes must be an ordered image list');
  if(!frames.length)return frames;
  if(!firstFrame)throw Error('Timed keyframes require the reviewed first frame at zero seconds');
  if(kind!==undefined&&kind!=='Video'||model!==undefined&&!['flux-3-video','flux-3-max'].includes(model))throw Error('Timed keyframes require full FLUX 3 or Max video');
  if(references?.length)throw Error('Timed keyframes cannot be combined with named image references');
  if(frames.length+1>Math.min(10,limit))throw Error('At most ten keyframes including the first frame are allowed');
  const duration=seconds??20;
  if(!Number.isFinite(duration)||duration<=0)throw Error('Timed keyframe duration must be finite and positive');
  let previous=0;
  for(const frame of frames) {
    if(!Number.isFinite(frame?.seconds)||frame.seconds<=previous||frame.seconds>duration)throw Error('Timed keyframe seconds must be finite, increase after zero and fit the duration');
    previous=frame.seconds;
  }
  return frames;
}

export function materializeMedia(request,limits={}) {
  if(request.reference_inputs?.length||request.first_frame_data!=null||request.element_uses?.length||request.timed_keyframe_inputs!=null)throw Error('Derived image sources and lineage require reviewed local references; do not submit them directly');
  const timed=validateTimedKeyframes(request.timed_keyframes,{firstFrame:request.first_frame,kind:request.kind,model:request.model,seconds:request.seconds,references:request.media_refs,limit:limits.keyframes});
  if(timed.some(frame=>!frame.image||typeof frame.image!=='object'))throw Error('Every timed keyframe requires a reviewed image');
  let folder;
  function image(input) {
    folder??=realpathSync(path.join(request.root,'assets'));
    const file=realpathSync(input.path);
    const relative=path.relative(folder,file);
    if(relative.startsWith('..')||path.isAbsolute(relative))throw Error('Generation references must be imported into this workspace assets directory');
    const stat=statSync(file);
    if(!stat.isFile()||stat.size>(limits.imageBytes??32*1024*1024))throw Error('Reference is not a supported-size image file');
    const bytes=readFileSync(file);
    const mime=bytes.subarray(0,8).equals(Buffer.from('89504e470d0a1a0a','hex'))?'image/png':bytes[0]===255&&bytes[1]===216&&bytes[2]===255?'image/jpeg':bytes.toString('ascii',0,4)==='RIFF'&&bytes.toString('ascii',8,12)==='WEBP'?'image/webp':null;
    if(!mime)throw Error('Reference must contain PNG, JPEG or WebP image bytes');
    const sha256=createHash('sha256').update(bytes).digest('hex');
    if(input.sha256&&input.sha256!==sha256)throw Error('The selected frame changed after review. Capture or select it again.');
    return {source:'data:'+mime+';base64,'+bytes.toString('base64'),manifest:{asset_id:input.asset_id,concept_id:input.concept_id,role:input.role,name:input.name,file:relative,sha256,bytes:bytes.length,mime}};
  }
  const references=(request.media_refs??[]).map(input=>({input,...image(input)}));
  const first=request.first_frame?image(request.first_frame):null;
  const frames=timed.map(frame=>({seconds:frame.seconds,...image(frame.image)}));
  const prepared={...request,reference_inputs:references.map(r=>({type:'image',source:r.source,name:r.input.name}))};
  delete prepared.first_frame_data;delete prepared.element_uses;
  if(first)prepared.first_frame_data=first.source;
  if(frames.length)prepared.timed_keyframe_inputs=frames.map(frame=>({seconds:frame.seconds,source:frame.source}));
  delete prepared.media_refs;delete prepared.first_frame;delete prepared.timed_keyframes;
  if(Buffer.byteLength(JSON.stringify(prepared),'utf8')>(limits.requestBytes??75497472))throw Error('Reference images exceed the request byte limit; choose smaller images or fewer variants');
  return {request:prepared,manifest:{references:references.map(r=>r.manifest),first_frame:first?.manifest??null,...(frames.length?{timed_keyframes:frames.map(frame=>({seconds:frame.seconds,image:frame.manifest}))}:{})}};
}
