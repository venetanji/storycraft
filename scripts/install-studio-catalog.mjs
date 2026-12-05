import {readFileSync,mkdirSync,writeFileSync,existsSync} from 'node:fs';
import {homedir} from 'node:os';
import {join} from 'node:path';
import {pathToFileURL} from 'node:url';
import {apiAnythingDirectory} from './runtime-paths.mjs';

const site='bfl-studio.preview.bfl.ai';
const source=JSON.parse(readFileSync(new URL('../providers/bfl-studio.catalog.json',import.meta.url)));
const {parseSite}=await import(pathToFileURL(join(apiAnythingDirectory(),'dist/spec.js')));
parseSite(source);
const directory=join(process.env.API_ANYTHING_HOME||join(homedir(),'.api-anything'),'sites');
const target=join(directory,site+'.json');
mkdirSync(directory,{recursive:true,mode:0o700});
if(existsSync(target)) {
  const current=JSON.parse(readFileSync(target));
  const names=new Set((current.operations??[]).map(op=>op.name));
  const additions=source.operations.filter(op=>!names.has(op.name));
  if(!additions.length){console.log('Existing Studio operations retained; nothing changed.');process.exit(0);}
  writeFileSync(target+'.before-storycraft-'+Date.now(),JSON.stringify(current,null,2)+'\n',{mode:0o600,flag:'wx'});
  const merged={...current,operations:[...(current.operations??[]),...additions]};parseSite(merged);
  writeFileSync(target,JSON.stringify(merged,null,2)+'\n',{mode:0o600});
  console.log('Added missing operations only; existing definitions retained.');
}else{
  writeFileSync(target,JSON.stringify(source,null,2)+'\n',{mode:0o600,flag:'wx'});
  console.log('Installed four credential-free Studio request templates. No network request or login performed.');
}
