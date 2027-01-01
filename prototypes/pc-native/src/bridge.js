(() => {
  if (window !== top || location.hostname !== 'xkl.localhost') return
  const pending = new Map()
  let id = 0
  const call = (method,...args) => new Promise((resolve,reject) => {
    const key = ++id
    const duration = ['exchange_preview','export_raw_json','export_mcc_excel'].includes(method) ? 600000 : 90000
    const timer = setTimeout(() => {
      pending.delete(key)
      reject(Error('等待响应超时，操作可能仍在进行，请先核对结果'))
    },duration)
    pending.set(key, {resolve,reject,timer})
    try {
      window.ipc.postMessage(JSON.stringify({id:key,method,args}))
    } catch (err) {
      clearTimeout(timer)
      pending.delete(key)
      reject(err)
    }
  })
  window.nativeReply = (key,result) => {
    const request = pending.get(key)
    if (!request) return
    clearTimeout(request.timer)
    request.resolve(result)
    pending.delete(key)
  }
  addEventListener('pagehide',()=>{
    for (const {reject,timer} of pending.values()) {
      clearTimeout(timer)
      reject(Error('页面已关闭'))
    }
    pending.clear()
  })
  const api = new Proxy({}, {get(_,key) {
    if (key === 'then') return undefined
    if (key === 'copy_image_to_clipboard') return copyPoster
    return (...args) => call(key,...args)
  }})
  window.pywebview = {api}
  const report = (...args) => call(...args).catch(()=>{})
  addEventListener('error',()=>report('frontend_error'))
  addEventListener('unhandledrejection',()=>report('frontend_error'))
  async function copyPoster() {
    let stage = 'layout'
    let canvas
    try {
      const node = document.querySelector('.screenshot-container')
      if (!node?.querySelector('.screenshot-pool-item')) throw Error('没有可分享的卡池')
      await document.fonts.ready
      await Promise.all([...node.querySelectorAll('img')].map(i => i.decode().catch(()=>{})))
      await new Promise(requestAnimationFrame)
      const width = Math.ceil(Math.max(node.scrollWidth,node.getBoundingClientRect().width))
      const height = Math.ceil(Math.max(node.scrollHeight,node.getBoundingClientRect().height))
      // Keep all columns even when the poster is wider than the WebView.
      const scale = Math.min(2, 16000/width, 16000/height, Math.sqrt(32000000/(width*height)))
      if (!width || !height || scale < 0.5) throw Error('分享图过大，请减少卡池数量')
      stage = 'render'
      canvas = await window.html2canvas(node,{
        width,height,scale,useCORS:true,logging:false,backgroundColor:'#fff',
        windowWidth:Math.max(innerWidth,width),
        onclone(doc,poster) {
          Object.assign(poster.style,{position:'absolute',left:'0',top:'0',
            width:width+'px',boxSizing:'border-box',height:'auto',overflow:'visible'})
          if (poster.scrollHeight > height+1 || poster.scrollWidth > width+1)
            throw Error('分享图布局发生变化，请重试')
        }
      })
      stage = 'encode'
      const blob = await new Promise(resolve=>canvas.toBlob(resolve,'image/png'))
      if (!blob) throw Error('分享图生成失败')
      stage = 'clipboard'
      await navigator.clipboard.write([new ClipboardItem({'image/png':blob})])
      report('share_result','success')
      return {status:'success'}
    } catch (error) {
      report('share_result',stage)
      throw error
    } finally {
      if (canvas) canvas.width = canvas.height = 0
    }
  }
  addEventListener('mousedown',e=>{
    if (e.button === 0 && e.target.closest('.pywebview-drag-region'))
      report(e.detail === 2 ? 'window_toggle_maximize' : 'window_drag')
  })
  if (window.nativeSmoke) {
    const fail=e=>call('smoke_fail',String(e))
    addEventListener('error', e=>{if(e.message) fail(e.message)})
    addEventListener('unhandledrejection',e=>fail(e.reason))
    addEventListener('DOMContentLoaded',async()=>{
      const wait=async predicate=>{
        for(let n=0;n<250;n++){if(predicate())return;await new Promise(r=>setTimeout(r,40))}
        throw Error('timeout: '+predicate.toString())
      }
      await wait(()=>document.querySelector('.side-meta')?.textContent.includes(window.nativeVersion) &&
        document.querySelector('.overview-empty p') && !document.querySelector('.loading-overlay'))
      document.querySelector('.app-select-trigger').click()
      await wait(()=>document.querySelector('[role=option]'))
      document.querySelector('[role=option]').click()
      await wait(()=>document.querySelector('.quick-stat strong')?.textContent === String(window.nativeSmoke) &&
        document.querySelectorAll('.quick-stat strong')[3]?.textContent === String(Math.ceil(window.nativeSmoke/100)))
      document.querySelectorAll('.nav-item')[1].click()
      await wait(()=>document.body.innerText.includes('RawJson'))
      await call('smoke_pass')
    })
  }
})()
