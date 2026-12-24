// Timer callbacks are advanced by the worker. No Node or browser transport.
const timers=new Map()
let id=0
function timer(fn,ms,repeat,args){
 if(timers.size>=256)throw Error('timer budget')
 timers.set(++id,{fn,args,at:Date.now()+Number(ms||0),repeat})
 return id
}
const noop=()=>{}
Object.assign(globalThis,{
 setTimeout:(f,t,...a)=>timer(f,t,0,a), setInterval:(f,t,...a)=>timer(f,t,Math.max(10,t||0),a),
 clearTimeout:i=>timers.delete(i), clearInterval:i=>timers.delete(i),
 tick:()=>{for(const [i,t] of [...timers])if(t.at<=Date.now()&&timers.has(i)){
  if(t.repeat)t.at=Date.now()+t.repeat;else timers.delete(i)
  t.fn(...t.args)
 }},
 queueMicrotask:f=>Promise.resolve().then(f),
 console:{log:noop,error:noop,warn:noop,info:noop},
 AbortController:class {signal={aborted:false,addEventListener:noop,removeEventListener:noop};abort(){this.signal.aborted=true}},
})

export function nextTimer() {
 if (!timers.size) return null
 const now = Date.now()
 return Math.min(2147483647, ...Array.from(timers.values(), t => Math.max(0, Math.ceil(t.at-now))))
}
// One class, one rule, scalar values only. No URLs, selectors outside the root or imports.
const rules=new Map()
function installRules(css){
 if(typeof css!=='string'||css.length>65536)return
 for(const match of css.matchAll(/(?:^|})\s*\.([\w-]+)\s*\{([^{}]+)(?=})/g)){
  const style={}
  for(const decl of match[2].split(';')){
   const [name,value]=decl.split(':').map(x=>x.trim())
   if(!value)continue
   const key=name.replace(/-([a-z])/g,(_,x)=>x.toUpperCase())
   if(['gap','fontSize','borderRadius'].includes(key)&&/^\d{1,2}px$/.test(value))style[key]=value
   if(key==='color'&&/^var\(--ui-[\w-]+\)$/.test(value))style.color=value
  }
  rules.set(match[1],style)
 }
}
export function resolveStyle(p){
 const list=String(p.className||'').split(/\s+/).map(k=>rules.get(k))
 const style=Object.assign({},...list,p.style)
 return Object.keys(style).length?style:undefined
}

// Only a plugin's own style sheet and reduced-motion preference are visible.
// No media, clipboard, DOM access or cross-process channels.
export function browser(missing,deny) {
 Object.assign(globalThis,{
   document:{
     createElement(tag) {
       if(tag!=='style') return deny('document.createElement('+tag+')')
       return {remove:noop}
     },
     head:{append:sheet=>installRules(sheet.textContent)},
     addEventListener:type=>missing('document.'+type),removeEventListener:noop
   },
   BroadcastChannel:class {
     constructor(){missing('BroadcastChannel')}
     close(){}
     postMessage(){deny('BroadcastChannel.postMessage')}
   },
   matchMedia:query=>({matches:query.includes('reduced-motion'),addEventListener:noop,removeEventListener:noop}),
   URL:class {
     constructor(href){
       const m=/^(https?:)\/\/([\w.-]+)(\/[^?#]*)?/.exec(href)
       if(!m) throw Error('URL')
       Object.assign(this,{href,protocol:m[1],hostname:m[2],pathname:m[3]||'/'})
     }
   }
 })
}
