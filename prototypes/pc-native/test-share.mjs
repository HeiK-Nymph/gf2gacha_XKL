import fs from 'node:fs'
import {spawn} from 'node:child_process'
import {resolve} from 'node:path'
import {pathToFileURL} from 'node:url'
const dir=fs.mkdtempSync(resolve('.runtime/share-'))
const bridge=fs.readFileSync('prototypes/pc-native/src/bridge.js','utf8').replace("location.hostname !== 'xkl.localhost'","location.protocol !== 'file:'")
const lib=pathToFileURL(resolve('frontend/node_modules/html2canvas/dist/html2canvas.min.js'))
fs.writeFileSync(dir+'/test.html',`<!doctype html><style>
.screenshot-container {position:fixed;left:-9999px;top:0;padding:20px 24px;z-index:-1}
.row{display:flex;gap:20px}.screenshot-pool-item{flex:none;width:320px;height:900px;background:red}
</style><div class="screenshot-container"><div class="row"></div></div>
<script src="${lib}"></script><script>
window.onerror=m=>document.title=m;window.ipc={postMessage(){}};
${bridge}
let n,fail=false
Object.defineProperty(navigator,'clipboard',{value:{async write([item]){
 if(fail)throw Error('denied')
 const img=new Image();img.src=URL.createObjectURL(await item.getType('image/png'));await img.decode()
 const c=document.createElement('canvas'),ctx=c.getContext('2d')
 ctx.drawImage(img,52-img.width,44-img.height)
 if(img.width!==(48+n*320+(n-1)*20)*2||img.height!==1880||ctx.getImageData(0,0,1,1).data[1]!==0)throw Error('crop '+img.width+' '+img.height)
}}})
;(async()=>{
for(n of [1,3,5]){
 document.querySelector('.row').innerHTML='<div class="screenshot-pool-item"></div>'.repeat(n)
 await pywebview.api.copy_image_to_clipboard()
}
fail=true
try{await pywebview.api.copy_image_to_clipboard();throw Error('missing rejection')}catch(e){if(e.message!=='denied')throw e}
document.title='PASS'
})().catch(e=>document.title=String(e))
</script>`)

const edge=spawn('C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe',['--headless','--disable-gpu','--no-first-run','--user-data-dir='+dir+'/profile','--window-size=800,600','--remote-debugging-port=0',pathToFileURL(dir+'/test.html').href],{windowsHide:true,stdio:'ignore'})
const portFile=dir+'/profile/DevToolsActivePort'
try {
 for(let i=0;i<80;i++){
  await new Promise(r=>setTimeout(r,200))
  if(!fs.existsSync(portFile))continue
  const port=parseInt(fs.readFileSync(portFile,'utf8'))
  const pages=await (await fetch('http://127.0.0.1:'+port+'/json/list')).json()
  const page=pages.find(p=>p.url.endsWith('/test.html'))
  if(!page||page.title.endsWith('test.html')||!page.title)continue
  if(page.title!=='PASS')throw Error(page.title)
  console.log('PASS 1/3/5 pools, bottom-right pixels and clipboard denial')
  process.exitCode=0
  break
 }
 if(process.exitCode!==0)throw Error('timeout')
}finally{edge.kill()}

