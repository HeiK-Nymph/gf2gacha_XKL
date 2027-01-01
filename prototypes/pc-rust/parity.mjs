import {createRequire} from 'node:module'
import {pathToFileURL} from 'node:url'
import {resolve} from 'node:path'
import {readFileSync} from 'node:fs'
const root = resolve('frontend')
const require = createRequire(resolve(root,'package.json'))
const {build} = await import(pathToFileURL(require.resolve('vite')))
const version = JSON.parse(readFileSync(resolve(process.argv[2],'version.json'),'utf8'))
await build({
  root,
  plugins: [{
    name: 'pc-version',
    enforce: 'pre',
    resolveId(id) {
      if (id === resolve('version.json').replaceAll('\\','/') || id.endsWith('/../../version.json')) return '\0pc-version'
    },
    load(id) {
      if (id === '\0pc-version') return 'export default ' + JSON.stringify(version)
    }
  }],
  build: {outDir:resolve(process.argv[2],'frontend/dist'),emptyOutDir:true}
})
