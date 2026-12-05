// Qualified from current Studio page 22290, builder 43493 and strict schema 63543.
const UUID=/^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
const SHA256=/^[a-f0-9]{64}$/;
export const CHARACTER_SHEET_PRESETS=Object.freeze(['front-back','ref4','turnaround5','face-sheet','expressions','hero','video-pack','two-row']);
export const CHARACTER_SHEET_DEFAULTS=Object.freeze({preset:'front-back',mode:'fast'});
const OPTION_KEYS=new Set(['preset','mode','faceBox','instruction','headless']);
const REQUEST_KEYS=new Set(['reference','binding','identity','options','submissionId','pricingRevision']);

function record(value,label) {
  if(!value||typeof value!=='object'||Array.isArray(value)||![Object.prototype,null].includes(Object.getPrototypeOf(value)))throw Error(label+' must be an object');
  return value;
}
function knownKeys(value,keys,label) {
  record(value,label);
  for(const key of Reflect.ownKeys(value))if(!keys.has(key))throw Error('Unknown '+label+' field: '+String(key));
}

// The existing freeze/library path must verify local bytes and remote content before use.
export function verifiedCharacterSheetSource({reference,binding,identity}={}) {
  record(reference,'Reviewed image reference');record(binding,'Confirmed image binding');record(identity,'Current account identity');
  if(typeof reference.asset_id!=='string'||!UUID.test(reference.asset_id)||typeof reference.path!=='string'||!reference.path.trim()||typeof reference.sha256!=='string'||!SHA256.test(reference.sha256))throw Error('A reviewed local image reference with its asset UUID and SHA-256 is required');
  const conceptId=reference.concept_id??reference.asset_id;
  if(typeof conceptId!=='string'||!conceptId)throw Error('The reviewed image reference has no concept identity');
  if(binding.status!=='synced'||binding.variant_asset_id!==reference.asset_id||binding.concept_id!==conceptId||binding.sha256!==reference.sha256||typeof binding.asset_id!=='string'||!UUID.test(binding.asset_id))throw Error('The source image needs one exact synced binding for its reviewed variant, concept and SHA-256');
  if(typeof identity.userId!=='string'||!identity.userId||typeof identity.workspaceId!=='string'||!identity.workspaceId||identity.mode!=='on'||!['owner','admin','editor'].includes(identity.role))throw Error('The current BFL account identity does not permit generation');
  if(binding.identity?.userId!==identity.userId||binding.identity?.workspaceId!==identity.workspaceId)throw Error('The source image binding belongs to another BFL account or workspace');
  return 'asset:'+binding.asset_id.toLowerCase();
}

export function normalizeCharacterSheetOptions(options={}) {
  knownKeys(options,OPTION_KEYS,'Character Sheet option');
  const preset=options.preset===undefined?CHARACTER_SHEET_DEFAULTS.preset:options.preset;
  const mode=options.mode===undefined?CHARACTER_SHEET_DEFAULTS.mode:options.mode;
  if(!CHARACTER_SHEET_PRESETS.includes(preset))throw Error('Choose a supported Character Sheet preset');
  if(!['fast','quality'].includes(mode))throw Error('Character Sheet mode must be fast or quality');
  if(options.headless!==undefined&&typeof options.headless!=='boolean')throw Error('Character Sheet headless must be a boolean');
  if(options.headless&&preset!=='front-back')throw Error('Character Sheet headless is only available for the front-back preset');
  const normalized={preset,mode};
  if(options.faceBox!==undefined) {
    if(!Array.isArray(options.faceBox)||options.faceBox.length!==4)throw Error('Face box must be normalized [x0,y0,x1,y1]');
    const box=Array.from(options.faceBox);
    if(box.some(value=>typeof value!=='number'||!Number.isFinite(value)||value<0||value>1)||box[2]<=box[0]||box[3]<=box[1])throw Error('Face box coordinates must be within 0..1 and have positive area');
    normalized.faceBox=box;
  }
  if(options.instruction!==undefined) {
    if(typeof options.instruction!=='string')throw Error('Character Sheet instruction must be text');
    const instruction=options.instruction.trim();
    if(instruction.length>500)throw Error('Character Sheet instruction must be at most 500 characters');
    if(instruction)normalized.instruction=instruction;
  }
  if(options.headless)normalized.headless=true;
  return normalized;
}

export function buildCharacterSheetInput(request) {
  knownKeys(request,REQUEST_KEYS,'Character Sheet request');
  const source=verifiedCharacterSheetSource(request),options=normalizeCharacterSheetOptions(request.options);
  return {source,preset:options.preset,...options.faceBox?{faceBox:options.faceBox}:{},...options.instruction?{instruction:options.instruction}:{},...options.headless?{headless:true}:{},...options.mode==='fast'?{mode:'fast'}:{}};
}

export function buildCharacterSheetEnvelope(request,config) {
  knownKeys(request,REQUEST_KEYS,'Character Sheet request');
  if(!config||config.configured!==true)throw Error('BFL Studio is not configured');
  if(typeof config.pricingRevision!=='string'||!config.pricingRevision.trim()||config.pricingRevision.length>4096||typeof request.pricingRevision!=='string'||request.pricingRevision!==config.pricingRevision)throw Error('The reviewed Character Sheet pricing revision must match the current configuration');
  const capabilities=Array.isArray(config.capabilities)?config.capabilities.filter(value=>value?.task==='character-sheet'&&value.model==='character-sheet-v1'):[];
  if(capabilities.length!==1||capabilities[0].available!==true)throw Error('The current Character Sheet capability is not available');
  if(typeof request.submissionId!=='string'||!UUID.test(request.submissionId))throw Error('A saved Character Sheet submission UUID is required');
  return {task:'character-sheet',input:buildCharacterSheetInput(request),tool:'character-sheet',pricingRevision:config.pricingRevision,submissionId:request.submissionId.toLowerCase()};
}
