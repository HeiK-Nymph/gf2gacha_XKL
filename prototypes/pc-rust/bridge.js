if (location.href === 'https://probe.invalid/index.html' && self === top) {
  const pending = new Map()
  let id = 0
  const send = message => chrome.webview.postMessage(message)
  const call = (method, ...args) => new Promise((resolve, reject) => {
    const key = ++id
    const timer = setTimeout(() => {
      pending.delete(key)
      reject(new Error(method + ' timed out'))
    }, 4000)
    pending.set(key, result => { clearTimeout(timer); resolve(result) })
    send(JSON.stringify({id:key, method, args}))
  })
  chrome.webview.addEventListener('message', ({data}) => {
    pending.get(data.id)?.(data.result)
    pending.delete(data.id)
    if (data.result.event) dispatchEvent(new CustomEvent(data.result.event))
  })
  const api = {}
  for (const method of ['get_version_info','get_record_list','import_record',
    'get_startup_ssr_data','get_cached_images','check_cert_status','get_key_export_status',
    'get_capture_status','get_update_status','get_announcement','mark_update_ok']) {
    api[method] = (...args) => call(method, ...args)
  }
  for (const name of ['window_close','window_minimize','window_toggle_maximize']) {
    api[name] = async () => { send(name) }
  }
  const unsupported = async () => ({
    status:'error', msg:'离线原型未启用此功能', message:'离线原型未启用此功能'
  })
  window.pywebview = {api:new Proxy(api, {
    get: (target, key) => target[key] ?? (key === 'then' ? undefined : unsupported)
  })}
  addEventListener('error', e => {if (e.message) send('FAIL script ' + e.message)})
  addEventListener('unhandledrejection', e => send('FAIL promise ' + e.reason))
  addEventListener('probe-ready', async () => {
    const [v,list,catalog] = await Promise.all([
      api.get_version_info(),api.get_record_list(),api.get_startup_ssr_data()
    ])
    const frame = () => new Promise(resolve => requestAnimationFrame(resolve))
    await frame()
    if (!document.querySelector('.app-shell')?.offsetWidth ||
        !document.querySelector('.side-meta')?.textContent.includes(v.current_version) ||
        !catalog.data.SSR_character['1013'] || list.status !== 'success')
      return send('FAIL DOM or data')
    if (!window.probeSmoke) return send('PASS ready')
    const select = async uid => {
      document.querySelector('.record-field .app-select-trigger').click()
      await Promise.resolve()
      const option = [...document.querySelectorAll('.record-field [role=option]')]
        .find(el => el.textContent.trim() === uid)
      if (!option) throw Error('account missing')
      option.click()
    }
    const waitStats = async (draws, ssr) => {
      const deadline = performance.now() + 8000
      do {
        await frame()
        const stats = document.querySelectorAll('.quick-stat strong')
        if (stats[0]?.textContent === String(draws) && stats[3]?.textContent === String(ssr)) return
      } while (performance.now() < deadline)
      throw Error('overview timeout')
    }
    await select('900001')
    await waitStats(1,1)
    let summary = 'PASS ' + v.current_version + ' draws=1 ssr=1'
    if (window.probeBench) {
      const start = performance.now()
      await select('900002')
      await waitStats(50000,500)
      summary += ' large_ms=' + Math.round(performance.now()-start)
      await select('900001')
      await waitStats(1,1)
      await select('900002')
      await select('900001')
      await waitStats(1,1)
      const end = performance.now() + 8000
      while (pending.size && performance.now() < end) await frame()
      await frame()
      if (pending.size || document.querySelector('.quick-stat strong')?.textContent !== '1')
        throw Error('stale result')
      await select('900003')
      await waitEmpty()
      summary += ' switch=ok corrupt=ok'
    }
    send(summary)
    async function waitEmpty() {
      const end = performance.now() + 4000
      do {
        await frame()
        if (document.querySelector('.record-field .placeholder') &&
            document.querySelector('.overview-empty')) return
      } while (performance.now() < end)
      throw Error('bad record not cleared')
    }
  }, {once:true})
}