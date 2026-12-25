// Timers advance only when the worker asks for it, and a child without a due timer sleeps.
import {attempt} from './report'
const timers=new Map(),born=Date.now()
let serial=0

export const now=()=>Date.now()-born
function add(fn,ms,repeat,args) {
  if(typeof fn!=='function') return 0
  if(timers.size>=512) throw Error('too many timers')
  const delay=Math.max(0,Number(ms)||0)
  timers.set(++serial,{fn,args,at:Date.now()+delay,repeat:repeat&&Math.max(16,delay)})
  return serial
}
const clear=id=>{timers.delete(id)}
// Thirty pictures a second are enough for a window that draws the whole tree on every change.
const frame=fn=>add(()=>fn(now()),33,false,[])

export function tick() {
  for(const [id,t] of [...timers]) {
    if(t.at>Date.now()||!timers.has(id)) continue
    if(t.repeat) t.at=Date.now()+t.repeat
    else timers.delete(id)
    attempt(t.fn,...t.args)
  }
}
export function nextTimer() {
  if(!timers.size) return null
  let at=Infinity
  for(const t of timers.values()) at=Math.min(at,t.at)
  return Math.min(2147483647,Math.max(0,Math.ceil(at-Date.now())))
}
export const clock={
  setTimeout:(fn,ms,...args)=>add(fn,ms,false,args),
  setInterval:(fn,ms,...args)=>add(fn,ms,true,args),
  clearTimeout:clear,clearInterval:clear,
  requestAnimationFrame:frame,cancelAnimationFrame:clear,
  requestIdleCallback:fn=>add(()=>fn({didTimeout:false,timeRemaining:()=>8}),33,false,[]),cancelIdleCallback:clear,
  queueMicrotask:fn=>{Promise.resolve().then(fn)},
  performance:{now,timeOrigin:born,mark(){},measure(){},clearMarks(){},clearMeasures(){},getEntriesByName:()=>[],getEntriesByType:()=>[]}
}
// React's scheduler takes these when it loads, so this module comes before it.
Object.assign(globalThis,clock)
