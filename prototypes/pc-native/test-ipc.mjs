import vm from 'node:vm'
import {readFileSync} from 'node:fs'
import assert from 'node:assert/strict'
const timers=new Map(),events={},messages=[]
const sandbox={
  location:{hostname:'xkl.localhost'},
  addEventListener(name,fn){events[name]=fn},
  setTimeout(fn,ms){timers.set(fn,ms);return fn},
  clearTimeout(id){timers.delete(id)},
  ipc:{postMessage(msg){messages.push(JSON.parse(msg))}}
}
sandbox.window=sandbox.top=sandbox
vm.runInNewContext(readFileSync(new URL('src/bridge.js',import.meta.url),'utf8'),sandbox)
const {api}=sandbox.pywebview
const a=api.get_record_list(),b=api.import_record('123')
sandbox.nativeReply(messages[1].id,2)
sandbox.nativeReply(messages[0].id,1)
assert.deepEqual(await Promise.all([a,b]),[1,2])
assert.equal(timers.size,0)
const late=api.get_record_list()
const [cb]=timers.keys()
timers.delete(cb)
cb()
await assert.rejects(late,/超时/)
const next=api.exchange_preview()
sandbox.nativeReply(messages[2].id,3)
assert.equal([...timers.values()][0],600000)
events.pagehide()
await assert.rejects(next,/关闭/)
sandbox.ipc.postMessage=()=>{throw Error('offline')}
await assert.rejects(api.get_record_list(),/offline/)
assert.equal(timers.size,0)
console.log('PASS IPC order, timeout, late reply, pagehide, send failure')
const vue=readFileSync(new URL('../../frontend/src/App.vue',import.meta.url),'utf8')
const start=vue.indexOf('  let recordRequest = 0')
const end=vue.indexOf('  const openGitHub',start)
assert.ok(start>=0 && end>start)
const selectedRecordId={value:'a'},gachaRecordStore={},pending=[],errors=[]
const context={selectedRecordId,gachaRecordStore,disposed:false,toast:{error:e=>errors.push(e)},
  window:{pywebview:{api:{import_record:()=>new Promise((resolve,reject)=>pending.push({resolve,reject}))}}}}
const read=vm.runInNewContext(vue.slice(start,end)+'\nimportRecordInternal',context)
const older=read('a')
selectedRecordId.value='b'
const newer=read('b')
pending[1].resolve({status:'success',data:'B'})
await newer
pending[0].resolve({status:'success',data:'A'})
await older
assert.equal(gachaRecordStore.gacha,'B')
const removed=read('b')
selectedRecordId.value=''
pending[2].reject(Error('removed'))
await removed
assert.equal(errors.length,0)
console.log('PASS Vue account switch and deleted account stale reply')
