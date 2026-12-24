// Nothing here grants authority. Each outbound operation is checked by the
// parent, including the origin of the turn that requested a click-only action.
export function bridge(missing) {
 let serial=0,clicked=false
 const calls=[],waiting=new Map(),listeners=new Map()
 function call(op,args,gesture=false) {
   return new Promise((resolve,reject)=>{
     if((gesture&&!clicked)||waiting.size>=32||calls.length>=16){
       missing(op)
       reject(Error(op))
       return
     }
     const id=++serial
     calls.push({id,op,args})
     waiting.set(id,{resolve,reject,op,name:args.method??op})
   })
 }
 function reply({id,ok,value}){
   const job=waiting.get(id)
   if(!job) return
   waiting.delete(id)
   if(ok) job.resolve(value)
   else {
     missing(job.name)
     job.reject(Error(job.name))
   }
 }
 function onEvent(kind,listen) {
   if(!['message.start','message.complete','tool.start','tool.complete','sessions.changed','commands.changed','model_catalog.changed','skills.changed'].includes(kind)){
     missing('onEvent('+kind+')')
     return ()=>{}
   }
   const set=listeners.get(kind)??new Set()
   listeners.set(kind,set)
   set.add(listen)
   return ()=>{set.delete(listen);if(!set.size) listeners.delete(kind)}
 }
 function signal(type) {
   for(const f of listeners.get(type)??[]) {
     try{f({type,payload:{}})}catch{missing('onEvent('+type+')')}
   }
 }
 const write=(verb,target,text,mode)=>call('composer',{verb,target,text,mode},true).catch(()=>false)
 const composer={
   getDraft:async()=>{missing('composer.getDraft');return null},
   setDraft:(target,text)=>write('setDraft',target,text),
   insertText:(target,text,options)=>write('insertText',target,text,options?.mode),
   focus:(target=null)=>write('focus',target),
   submit:(target,text)=>write('submit',target,text)
 }
 const notify=o=>call('notify',{text:typeof o==='string'?o:o?.message??o?.body??o?.title})
 return {
   reply,signal,call,
   collect:()=>({calls:calls.splice(0),listens:[...listeners.keys()]}),
   click(fn){clicked=true;try{fn()}finally{clicked=false}},
   ctx:{onEvent,rest:(path,options={})=>call('rest',{path,options})},
   os:{notify,openExternal:url=>call('openExternal',{url},true),writeClipboard:text=>call('writeClipboard',{text},true)},
   host:{
     composer,notify,notifyError:e=>notify(String(e?.message??e)),onEvent,
     request:(method,params={})=>call('request',{method,params}),
     requestProfile:(target,method,params={})=>call('requestProfile',{target,method,params})
   }
 }
}
