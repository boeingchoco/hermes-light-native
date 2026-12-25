// What a plugin asked for and did not get, and what broke inside it. The
// parent shows both on the plugin's row, so nothing goes wrong in silence.
const names=new Set(),faults=new Set()

export function missing(name) {
  if(names.size<64) names.add(String(name).slice(0,64))
}
export function deny(name) {
  missing(name)
  throw Error(name+' is not available in this app')
}
export function describe(error) {
  const text=error?.message!==undefined?`${error.name??'Error'}: ${error.message}`:String(error)
  return text.slice(0,200)
}
export function report(error) {
  if(faults.size<8) faults.add(describe(error))
}
// A constant that does not exist here. Reading its fields does no harm, calling one does.
export function absent(name) {
  return new Proxy(function(){},{
    apply:()=>deny(name),
    construct:()=>deny(name),
    get:(_,key)=>typeof key==='symbol'||key==='then'?undefined:absent(name+'.'+key)
  })
}
// Plugins ask `typeof ctx.x === 'function'` and call `ctx.x?.()` to live with an older app. So a
// name this app does not know is not there at all, and the row tells that it was asked for.
const probes=['then','toJSON','$$typeof','displayName','nodeType']
export function guarded(api,prefix) {
  return new Proxy(api,{get(obj,key) {
    if(!(key in obj)&&typeof key==='string'&&!probes.includes(key)) missing(prefix+'.'+key)
    return obj[key]
  }})
}
export function attempt(fn,...args) {
  try {return fn?.(...args)} catch(e) {report(e)}
}

// The worker tells about promises that failed with nobody listening. Some get a listener a moment later.
const lost=new Map()
export function rejected(promise,reason,handled) {
  if(handled) lost.delete(promise)
  else if(lost.size<64) lost.set(promise,reason)
}
export function reports() {
  for(const reason of lost.values()) report(reason)
  lost.clear()
  return {missing:[...names],errors:[...faults]}
}
