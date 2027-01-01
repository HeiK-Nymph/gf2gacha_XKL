import {createRequire} from 'node:module'
import {pathToFileURL} from 'node:url'
import {resolve} from 'node:path'
const root = resolve('frontend')
const require = createRequire(resolve(root,'package.json'))
const {build} = await import(pathToFileURL(require.resolve('vite')))
await build({
  root,
  define: {'import.meta.env.VITE_PC_OFFLINE': 'true'},
  plugins: [{
    name: 'prototype-version',
    enforce: 'pre',
    resolveId(id) {
      if (id === resolve('version.json').replaceAll('\\','/') || id.endsWith('/../../version.json')) return '\0probe-version'
    },
    load(id) {
      if (id === '\0probe-version') return 'export default {current_version:"2.0.0-beta.1"}'
    }
  }],
  build: {outDir:resolve(process.argv[2]),emptyOutDir:true}
})
