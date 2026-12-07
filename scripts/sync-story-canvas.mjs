import {readFile,writeFile,rename} from 'node:fs/promises';
import {randomUUID} from 'node:crypto';
import {dirname,join} from 'node:path';
import {command} from './storycraft-mcp.mjs';
import {withStudioCanvas} from './studio-canvas-client.mjs';
import {syncStoryGraph} from './story-graph-sync.mjs';

const [settingsPath, socket, projectId] = process.argv.slice(2);
const read = async p => JSON.parse(await readFile(p,'utf8'));
try {
  const settings=await read(settingsPath);
  if(settings.projectId!==projectId) throw Error('These Studio board settings belong to a different Storycraft project.');
  const {project}=await command('projects.get',{project_id:projectId},socket);
  await withStudioCanvas(settings.server || process.env.STORYCRAFT_CANVAS_SERVER || 'bfl-studio',async call=>{
    for(const board of settings.boards) {
      if(!/^[a-z0-9_-]+$/.test(board.key)) throw Error('Invalid canvas key');
      const file=join(dirname(settingsPath),'manifest-'+board.key+'.json');
      let previous;
      try {previous=await read(file);} catch(e) {if(e.code!=='ENOENT')throw e;}
      const checkpoint=async manifest=>{
        const tmp=file+'.'+randomUUID()+'.tmp';
        await writeFile(tmp,JSON.stringify(manifest,null,2),{mode:0o600});
        await rename(tmp,file);
      };
      const result=await syncStoryGraph({call,project,canvasId:board.canvasId,options:board.options,bindings:settings.bindings,previous,checkpoint});
      if(result?.conflicts?.length) throw Error('Resolve conflicting Studio edits on '+board.key+' before syncing again.');
    }
  });
  console.log('Story canvas synced to '+settings.boards.length+' Studio boards.');
} catch(e) {
  console.error(String(e.message).replace(/https?:\/\/\S+/g,'[Studio]').slice(0,400));process.exitCode=1;
}
