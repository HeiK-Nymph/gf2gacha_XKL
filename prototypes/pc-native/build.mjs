import {createRequire} from 'node:module'
import {pathToFileURL} from 'node:url'
import {resolve} from 'node:path'
import {readFileSync,cpSync} from 'node:fs'
const root = resolve('frontend')
const require = createRequire(resolve(root,'package.json'))
const {build} = await import(pathToFileURL(require.resolve('vite')))
const info = JSON.parse(readFileSync('prototypes/pc-native/build-info.json','utf8'))
const outDir = resolve('.runtime/native-ui')
await build({root,plugins:[{
  name:'native-version',enforce:'pre',
  resolveId(id) {
    if(id===resolve('version.json').replaceAll('\\','/')||id.endsWith('/../../version.json'))return '\0native-version'
  },
  load(id){if(id==='\0native-version')return 'export default '+JSON.stringify({current_version:info.version,channel:info.channel,build:info.build})}
}],build:{outDir,emptyOutDir:true}})
cpSync('images/gacha',resolve(outDir,'images'),{recursive:true})
