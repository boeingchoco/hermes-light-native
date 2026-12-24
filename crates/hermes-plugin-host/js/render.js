import {inspect} from "./inspect"
import {browser,resolveStyle,nextTimer} from './compat'
import * as status from './status'
import React from 'react'
import * as jsx from 'react/jsx-runtime'
import * as jsxDev from 'react/jsx-dev-runtime'
import Reconciler from 'react-reconciler'
import {atom,computed} from 'nanostores'
import {useStore as useValue} from '@nanostores/react'
import {QueryClient,QueryClientProvider,useQuery,useQueryClient,useMutation} from '@tanstack/react-query'
const h=React.createElement, noop=()=>{}, empty=()=>null, no=()=>false
let serial=0,dirty=false,error='',priority=0
function node(tag,props){return {id:++serial,tag,props,children:[],getBoundingClientRect:()=>({width:120})}}
function remove(p,c){let i=p.children.indexOf(c);if(i>=0)p.children.splice(i,1)}
function append(p,c){remove(p,c);p.children.push(c)}
function before(p,c,b){remove(p,c);p.children.splice(p.children.indexOf(b),0,c)}
function hide(c){c.hidden=true}
function show(c){c.hidden=false}
function fail(e){error=String(e)+' '+String(e?.stack||'').slice(0,600);dirty=true}
const renderer=Reconciler({
 rendererVersion:'0.1.0',rendererPackageName:'hermes-light',isPrimaryRenderer:true,supportsMutation:true,
 getRootHostContext:()=>({}),getChildHostContext:c=>c,getPublicInstance:n=>n,
 prepareForCommit:empty,resetAfterCommit:()=>{dirty=true},createInstance:node,
 appendInitialChild:append,appendChild:append,appendChildToContainer:append,
 insertBefore:before,insertInContainerBefore:before,removeChild:remove,removeChildFromContainer:remove,
 clearContainer:p=>{p.children=[]},resetTextContent:p=>{p.children=[]},
 finalizeInitialChildren:no,shouldSetTextContent:no,createTextInstance:t=>node('#',{text:t}),
 commitTextUpdate:(n,o,text)=>{n.props={text}},commitUpdate:(n,type,old,next)=>{n.props=next},
 scheduleTimeout:setTimeout,cancelTimeout:clearTimeout,noTimeout:-1,
 supportsMicrotasks:true,scheduleMicrotask:queueMicrotask,
 setCurrentUpdatePriority:p=>{priority=p},getCurrentUpdatePriority:()=>priority,resolveUpdatePriority:()=>priority||2,
 shouldAttemptEagerTransition:no,detachDeletedInstance:noop,maySuspendCommit:no,maySuspendCommitOnUpdate:no,
 maySuspendCommitInSyncRender:no,preloadInstance:()=>true,startSuspendingCommit:noop,suspendInstance:noop,
 suspendOnActiveViewTransition:noop,waitForCommitToBeReady:empty,NotPendingTransition:null,
 HostTransitionContext:React.createContext(null),resetFormInstance:noop,
 hideInstance:hide,hideTextInstance:hide,unhideInstance:show,unhideTextInstance:show
})
const container=node('root',{})
const root=renderer.createContainer(container,1,null,false,null,'',fail,noop,fail,noop)
function mount(el){renderer.updateContainerSync(el,root,null,null);renderer.flushSyncWork();renderer.flushPassiveEffects();if(error)throw Error(error)}
const handles=new Map()
function tree(n,d=0){
 if(d>32||handles.size>=2048)throw Error('tree budget')
 handles.set(n.id,n)
 const p=n.props, out={id:n.id,tag:n.tag,children:[]}
 for(const k of ["area","name","order","checked","text",'value','className','placeholder','type','disabled','title','aria-label','aria-pressed','style','selected'])
  if(p[k]!=null)out[k]=p[k]
 out.style=resolveStyle(p)
 if(p.onClick)out.click=true
 if(p.onChange)out.change=true
 for(const child of n.children)if(!child.hidden)out.children.push(tree(child,d+1))
 return out
}
const missingNames=new Set()
function missing(name) {
 if(missingNames.size<64) missingNames.add(String(name).slice(0,32))
}
function deny(name) {missing(name);throw Error(name)}
function unavailable(name) {
 return /^[A-Z]/.test(name) ? () => {
   missing(name)
   return h('unavailable',{title:name})
 } : () => deny(name)
}
function guarded(api,prefix) {
 return new Proxy(api,{get:(obj,key)=>key in obj||typeof key!=='string'?obj[key]:()=>deny(prefix+'.'+key)})
}
const entries=new Map(), disposers=[],dict={},state={
 gateway:atom('idle'),profile:atom(null),connectionId:atom(null),
 focusedSessionId:atom(null),focusedStoredSessionId:atom(null)
}
let ready=false,storage,changed=false,locale='en'
const queryClient=new QueryClient({defaultOptions:{queries:{retry:false},mutations:{retry:false}}})
const host=guarded({state},'host')
function save(key,value){
 const next={...storage,[key]:value}
 const json=JSON.stringify(next)
 if(json.length>131072) throw Error('storage')
 storage=JSON.parse(json)
 changed=true
}
const translate=key=>dict[locale]?.[key]??dict.en?.[key]??key
function register(c) {
 if(typeof c.id!=='string' || typeof c.area!=='string') return deny('register')
 const key=c.area+':'+c.id
 entries.set(key,c)
 if(ready) paint()
 return () => {
   if(entries.get(key)===c) entries.delete(key)
   if(ready) paint()
 }
}
function context(id){
 return guarded({
   source:'plugin:'+id,register,
   registerMany:cs=>{const off=cs.map(register);return ()=>off.forEach(f=>f())},
   registerSettingsPage:p=>{
     const del=[p,...p.children||[]].map(c=>register({...c,area:'settings.plugins'}))
     return ()=>del.forEach(f=>f())
   },
   onDispose:f=>disposers.push(f),
   storage:{get:(k,d)=>Object.hasOwn(storage,k)?storage[k]:d,set:save,remove:k=>save(k,undefined)},
   i18n:{register:v=>Object.assign(dict,v),t:translate},
   os:guarded({},'ctx.os')
 },'ctx')
}
function paint() {
 const items=[]
 const sorted=[...entries].sort(([,a],[,b])=>(a.order??0)-(b.order??0))
 for(const [key,c] of sorted) {
   if(!['settings.plugins','statusBar.right','statusBar.left','titleBar.center','titleBar.left','titleBar.right'].includes(c.area)){
     missing(c.area)
     continue
   }
   const data=c.data
   const view=c.render?h(c.render):data?.label?h('button',{onClick:data.onSelect},data.label):null
   if(view) items.push(h('surface',{key,area:c.area,name:c.id,title:c.title??data?.title??c.id,order:c.order},view))
 }
 mount(h(QueryClientProvider,{client:queryClient},...items))
}

function start(plugin,config) {
 const {id,language,values,gateway,profile}=JSON.parse(config)
 if(plugin.id!==id) throw Error('wrong id')
 locale=language??'en'
 state.gateway.set(gateway??'idle')
 state.profile.set(profile)
 storage=values??{}
 const dispose=plugin.register(context(id))
 if(typeof dispose==='function') disposers.push(dispose)
 ready=true
 paint()
}
function step(event) {
 const {kind,id,value}=JSON.parse(event)
 if(kind==='stop') {
   ready=false
   mount(null)
   for(const off of disposers.reverse()) off()
   queryClient.clear()
   return
 }
 if(kind==='gateway') state.gateway.set(value)
 if(kind==='language'){locale=value;paint()}
 const n=handles.get(id)
 if(n && !n.props.disabled) {
   const target={value,checked:!!value}
   const e={target,currentTarget:target,preventDefault:noop,stopPropagation:noop}
   renderer.flushSyncFromReconciler(()=>{
     if(kind==='click') n.props.onClick?.(e)
     if(kind==='change') n.props.onChange?.(n.tag==='SearchField'?value:e)
   })
 }
 tick()
}
function frame() {
 renderer.flushSyncWork()
 renderer.flushPassiveEffects()
 if(error) throw Error(error)
 const result = {missing:[...missingNames]}
 if(dirty) {
   dirty=false
   handles.clear()
   result.tree=tree(container)
 }
 if(changed) {result.storage=storage;changed=false}
 result.next=nextTimer()
 return JSON.stringify(result)
}

const pop=React.createContext(null)
const iconCache=new Map()
const icons=new Proxy({},{get:(_,name)=>{
 if(!iconCache.has(name)) iconCache.set(name,()=>h('icon',{title:name}))
 return iconCache.get(name)
}})
function createBudgetedLoop(fn,{fps=10,idleWhen=no}={}){
 let token
 const wake=()=>{
   clearTimeout(token)
   if(!idleWhen()) token=setTimeout(()=>{fn();wake()},1000/Math.max(1,Math.min(fps,30)))
 }
 wake()
 return {wake,dispose:()=>clearTimeout(token)}
}
const sdk={host,atom,computed,useValue,useQuery,useMutation,useQueryClient,queryClient,icons,createBudgetedLoop,
 cn:(...a)=>a.filter(Boolean).join(' '),haptic:()=>missing('haptic'),Tip:p=>p.children,
 Button:'button',RowButton:'button',SearchField:'SearchField',Input:'input',GlyphSpinner:()=>'…',
 ListRow:p=>h('section',{},h('h2',{},p.title),h('p',{},p.description),p.action),
 ToggleRow:p=>h('section',{},h('switch',{selected:p.checked,onClick:()=>p.onChange(!p.checked)},p.label),h('p',{},p.description)),
 SegmentedControl:p=>h('row',{},p.options.map(o=>h('button',{key:o.id,selected:o.id===p.value,onClick:()=>p.onChange(o.id)},o.label))),
 Popover:p=>h(pop.Provider,{value:p},p.children),
 PopoverTrigger:p=>{const v=React.useContext(pop);return React.cloneElement(p.children,{onClick:()=>v.onOpenChange(!v.open)})},
 PopoverContent:p=>{
   const v=React.useContext(pop)
   return v.open?h('popover',{onClick:()=>v.onOpenChange(false)},p.children):null
 },
 randomUuid:()=> 'xxxxxxxx-xxxx-4xxx-yxxx-xxxxxxxxxxxx'.replace(/[xy]/g,k=>{
   const n=Math.floor(Math.random()*16)
   return (k==='x'?n:(n&3)|8).toString(16)
 }),
 usePluginI18n:()=>translate,SETTINGS_PLUGINS_AREA:'settings.plugins',
 STATUSBAR_AREAS:{right:'statusBar.right',left:'statusBar.left'},
 TITLEBAR_AREAS:{right:'titleBar.right',left:'titleBar.left',center:'titleBar.center'}
}
browser(missing,deny)
const mods={'@hermes/plugin-sdk/status':status,react:React,'react/jsx-runtime':jsx,'react/jsx-dev-runtime':jsxDev,'@hermes/plugin-sdk':sdk}
function prepare(source) {
 for(const name of inspect(source).imports){
   if(!(name in sdk)) sdk[name]=unavailable(name)
 }
}
function shim(name){
 const keys=Object.keys(mods[name]).filter(k=>k!=='default'&&/^[a-zA-Z_$][\w$]*$/.test(k))
 return 'const m=globalThis.mods['+JSON.stringify(name)+'];export default m;export const {'+keys.join(',')+'}=m;'
}
Object.assign(globalThis,{mods,start,step,frame,prepare,shim,inspect:s=>JSON.stringify({declaration:inspect(s)})})
