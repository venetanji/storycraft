import {existsSync,readFileSync,readdirSync} from 'node:fs';
import {homedir} from 'node:os';
import {dirname,join} from 'node:path';
import {fileURLToPath} from 'node:url';

const app=dirname(dirname(fileURLToPath(import.meta.url)));
export function dataRoot(env=process.env,home=homedir()) {
  return env.STORYCRAFT_DATA_DIR||env.SHOWCRAFT_DATA_DIR||join(env.XDG_DATA_HOME||join(home,'.local/share'),'storycraft');
}
function packageDirectory(name,version,override) {
  const cache=join(homedir(),'.npm/_npx');
  const candidates=[override,join(app,'node_modules',name),join(homedir(),'.local/share/storycraft/mcp-runtime/node_modules',name),...(existsSync(cache)?readdirSync(cache).map(dir=>join(cache,dir,'node_modules',name)):[])].filter(Boolean);
  for(const directory of candidates)try {const pkg=JSON.parse(readFileSync(join(directory,'package.json')));if(pkg.name===name&&pkg.version===version)return directory;}catch{}
  throw Error(`Install ${name}@${version} with npm ci, or configure its explicit package directory.`);
}
export const apiAnythingDirectory=()=>packageDirectory('api-anything','0.6.1',process.env.STORYCRAFT_API_ANYTHING_DIR);
export const mcpSdkDirectory=()=>process.env.STORYCRAFT_MCP_SDK||join(packageDirectory('@modelcontextprotocol/sdk','1.32.2'),'dist/esm');
