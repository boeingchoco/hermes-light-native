// Nothing here grants authority. Each outbound operation is checked by the
// parent, including the origin of the turn that requested a click-only action.
import {attempt,missing} from './report'
import {clock,now} from './clock'

const KINDS=['message.start','message.complete','tool.start','tool.complete','sessions.changed','commands.changed','model_catalog.changed','skills.changed']
// Requests that take a while. The window works on four at once and counts all calls per second.
const SLOW=['rest','request','requestProfile','sessions'],ACTIVE=4,PACE=10
const refusal=(status,detail)=>Object.assign(Error(`${status}: ${detail}`),{status})

export function bridge() {
  let serial=0,clicked=false,active=0
  const calls=[],held=[],sent=[],waiting=new Map(),listeners=new Map()
  function call(op,args,gesture=false) {
    const name=args.method??(op==='composer'?'composer.'+args.verb:op)
    return new Promise((resolve,reject)=>{
      if(gesture&&!clicked) {
        missing(name+' without a click')
        return reject(Error(name+' needs a click'))
      }
      if(waiting.size>=32) return reject(refusal(429,'too many requests at once'))
      const id=++serial,slow=SLOW.includes(op)
      waiting.set(id,{resolve,reject,name,slow});
      (slow?held:calls).push({id,op,args})
    })
  }
  function collect() {
    const time=now()
    while(sent.length&&time-sent[0]>=1000) sent.shift()
    while(held.length&&active<ACTIVE&&sent.length<PACE) {
      calls.push(held.shift())
      sent.push(time)
      active++
    }
    // An answer starts the next one. Without one on its way the clock has to.
    if(held.length&&active<ACTIVE) clock.setTimeout(()=>{},1000-time+sent[0])
    const batch=calls.splice(0,16)
    if(calls.length) clock.setTimeout(()=>{},0)
    return {calls:batch,listens:[...listeners.keys()]}
  }
  function reply({id,ok,value}) {
    const job=waiting.get(id)
    if(!job) return
    waiting.delete(id)
    if(job.slow) active--
    if(ok) return job.resolve(value)
    // An answer of the plugin's own backend, or a limit. Everything else was a closed door.
    if(value?.status) return job.reject(refusal(value.status,value.detail||'request failed'))
    missing(job.name)
    job.reject(Error(job.name+' is not available in this app'))
  }
  function onEvent(kind,listen) {
    if(!KINDS.includes(kind)) {
      missing('onEvent('+kind+')')
      return ()=>{}
    }
    const set=listeners.get(kind)??new Set()
    listeners.set(kind,set)
    set.add(listen)
    return ()=>{
      set.delete(listen)
      if(!set.size) listeners.delete(kind)
    }
  }
  function signal(type) {
    for(const f of [...listeners.get(type)??[]]) attempt(f,{type,payload:{}})
  }
  // The contract of these is a false result, not an error.
  const tried=promise=>promise.then(v=>v!==false,()=>false)
  const write=(verb,target,text,mode)=>tried(call('composer',{verb,target:target??null,text,mode},true))
  const composer={
    getDraft:async()=>{missing('composer.getDraft');return null},
    setDraft:(target,text)=>write('setDraft',target,text),
    insertText:(target,text,options)=>write('insertText',target,text,options?.mode),
    focus:(target=null)=>write('focus',target),
    submit:(target,text)=>write('submit',target,text)
  }
  const notify=o=>{tried(call('notify',{text:(typeof o==='string'?o:[o?.title,o?.message??o?.body].filter(Boolean).join(': ')).slice(0,300)}))}
  return {
    reply,signal,call,collect,
    // What follows from a click in the same turn belongs to it. The parent lets one action through.
    turn:click=>{clicked=click},
    ctx:{onEvent,rest(path,{method,body,timeoutMs,upload}={}) {
      if(upload) return call('ctx.rest upload',{})
      return call('rest',{path:String(path),options:{method,body,timeoutMs}})
    }},
    os:{
      notify,openExternal:url=>tried(call('openExternal',{url:String(url)},true)),writeClipboard:text=>tried(call('writeClipboard',{text:String(text)},true)),
      revealPath:async()=>{missing('ctx.os.revealPath');return false},
      pickSavePath:async()=>{missing('ctx.os.pickSavePath');return null},pickOpenPath:async()=>{missing('ctx.os.pickOpenPath');return null}
    },
    host:{
      composer,notify,notifyError:(e,title)=>notify([title,String(e?.message??e)].filter(Boolean).join(': ')),onEvent,
      request:(method,params={})=>call('request',{method,params:params??{}}),
      requestProfile:(target,method,params={})=>call('requestProfile',{target,method,params:params??{}})
    }
  }
}
