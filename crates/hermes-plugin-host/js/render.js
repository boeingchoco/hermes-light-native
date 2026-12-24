import {controls} from './controls'
import {bridge} from './bridge'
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
function tree(n,d=0,form=null,select=null){
 if(d>32||handles.size>=2048)throw Error('tree budget')
 handles.set(n.id,n)
 const p=n.props, out={id:n.id,tag:n.tag,children:[]}
 for(const k of ["ticket","theme","defaults","keywords","path","area","name","order","checked","text",'value','className','placeholder','type','disabled','title','aria-label','aria-pressed','style','selected'])
  if(p[k]!=null)out[k]=p[k]
 if(n.tag==='img'){
   out.alt=p.alt
   if(typeof p.src==='string'&&p.src.length<=131072&&/^data:image\/(png|jpeg);base64,/.test(p.src)){
     out.src=p.src
     out.width=p.width
     out.height=p.height
   }else missing('img')
 }
 if(["svg","g","line","path","circle","ellipse","polyline","polygon","rect"].includes(n.tag)){
   for(const k of ["x","y","x1","x2","y1","y2","cx","cy","rx","ry","r","width","height","opacity","fill","stroke","strokeWidth","d","points","viewBox"])
     if(p[k]!=null) out[k]=p[k]
 }
 out.style=resolveStyle(p)
 n.action=p.onClick
 if(n.tag==='form') form=p.onSubmit
 if(n.tag==='select') select=p
 if(n.tag==='option'&&select) {
   out.tag='button'
   out.selected=select.value===p.value
   n.action=()=>select.onChange?.({target:{value:p.value},currentTarget:{value:p.value}})
 }
 if(n.tag==='a'&&p.href&&!p.onClick) n.action=()=>api.os.openExternal(p.href)
 if(n.tag==='button'&&form&&(!p.type||p.type==='submit')){
   n.action=e=>{p.onClick?.(e);if(!e.defaultPrevented) form(e)}
 }
 if(n.action)out.click=true
 if(p.onChange)out.change=true
 for(const child of n.children)if(!child.hidden)out.children.push(tree(child,d+1,form,select))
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
const api=bridge(missing)
const host=guarded({state,...api.host},'host')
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
 if(ready) paintNeeded=true
 return () => {
   if(entries.get(key)===c) entries.delete(key)
   if(ready) paintNeeded=true
 }
}
function context(id){
 return guarded({
   source:'plugin:'+id,register,...api.ctx,
   registerMany:cs=>{const off=cs.map(register);return ()=>off.forEach(f=>f())},
   registerSettingsPage:p=>{
     const del=[p,...p.children||[]].map(c=>register({...c,area:'settings.plugins'}))
     return ()=>del.forEach(f=>f())
   },
   onDispose:f=>disposers.push(f),
   storage:{get:(k,d)=>Object.hasOwn(storage,k)?storage[k]:d,set:save,remove:k=>save(k,undefined)},
   i18n:{register:v=>Object.assign(dict,v),t:translate,onLocaleChange:f=>{localeListeners.add(f);return ()=>localeListeners.delete(f)}},
   os:guarded(api.os,'ctx.os')
 },'ctx')
}
let slot=null,route=null,sheet=null,workspace=null,paintNeeded=false
const paneAtoms=new Map(),localeListeners=new Set()
function paneVisibility(id) {
 if(!paneAtoms.has(id)) paneAtoms.set(id,atom(false))
 return paneAtoms.get(id)
}
function close(area){
 if(area==='routes') route=null
 else {
   const old=workspace
   if(sheet) paneVisibility(sheet).set(false)
   sheet=workspace=null
   old?.onClose?.()
 }
 paintNeeded=true
}
function navigate(path) {
 if(![...entries.values()].some(c=>c.area==='routes'&&c.data?.path===path))return deny('navigate')
 route=path
 paintNeeded=true
}
function revealPane(id) {
 const pane=[...entries.values()].find(c=>c.area==='panes'&&(c.id===id||c.data?.id===id))
 if(!pane)return deny('revealPane')
 close('panes')
 sheet=pane.id
 paneVisibility(id).set(true)
 paintNeeded=true
}
function openWorkspace(id,options) {
 close('panes')
 const own=workspace={...options,id}
 paintNeeded=true
 return ()=>{if(workspace===own)close('panes')}
}
Object.assign(host,{navigate,revealPane,paneVisibility,openWorkspace})
function paint() {
 paintNeeded=false
 const items=[]
 const sorted=[...entries].sort(([,a],[,b])=>(a.order??0)-(b.order??0))
 for(const [key,c] of sorted) {
   if(c.enabled===false || (c.when&&!c.when())) continue
   const data=c.data??{},area=c.area
   let view=null,onClick=data.run??data.onSelect,selected=false
   if(area==='chat.empty'||area==='transcript.directives'){
     const render=data.render??c.render
     const name=data.name??c.id
     const active=slot?.area===area && (area==='chat.empty'||slot.name===name)
     if(render) items.push(h('surface',{key,area,name,ticket:active?slot.ticket:null},
        active?h(render,{...slot.props,key:slot.ticket}):null))
     else missing(area)
     continue
   }
   if(area==="themes"){items.push(h("surface",{key,area,theme:data}));continue}
   if(area==="routes"){
     selected=route!==null && route===data.path
     onClick=()=>navigate(data.path)
   }else if(area==='panes'){
     selected=sheet===c.id
     onClick=()=>revealPane(c.id)
   }else if(area==='sidebar.nav'){
     onClick??=()=>navigate(data.path)
   }else if(!['composer.top','composer.bottom','palette','keybinds','settings.plugins','statusBar.right','statusBar.left','titleBar.center','titleBar.left','titleBar.right'].includes(area)){
     missing(area)
     continue
   }
   const title=c.title??data.title??data.label??c.id
   if(c.render && (selected||!['routes','panes'].includes(area))) view=h(c.render)
   else if(data.label && /^(statusBar|titleBar)\./.test(area)) view=h('button',{onClick},data.label)
   items.push(h('surface',{key,area,name:c.id,title,order:c.order,selected,onClick:view?undefined:onClick,
     defaults:data.defaults,keywords:data.keywords,path:data.path},view))
 }
 if(workspace){
   items.push(h('surface',{key:'workspace:'+workspace.id,area:'workspace',selected:true,title:workspace.title??workspace.id},h(workspace.render)))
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
 const {kind,id,value,ok}=JSON.parse(event)
 if(kind==='reply') api.reply({id,ok,value})
 if(kind==='signal') api.signal(value)
 if(kind==='slot'){slot=value;paintNeeded=true}
 if(kind==='close') close(value)
 if(kind==='stop') {
   ready=false
   mount(null)
   for(const off of disposers.reverse()) off()
   queryClient.clear()
   return
 }
 if(kind==='gateway') state.gateway.set(value)
 if(kind==='language'){locale=value;for(const f of localeListeners) f();paintNeeded=true}
 const n=handles.get(id)
 if(n && !n.props.disabled) {
   const target={value,checked:!!value}
   const e={target,currentTarget:target,preventDefault(){this.defaultPrevented=true},stopPropagation:noop}
   renderer.flushSyncFromReconciler(()=>{
     if(kind==='click') api.click(()=>n.action?.(e))
     if(kind==='activate') n.action?.(e)
     if(kind==='change') n.props.onChange?.(n.tag==='SearchField'?value:e)
   })
 }
 tick()
}
function frame() {
 if(paintNeeded) paint()
 renderer.flushSyncWork()
 renderer.flushPassiveEffects()
 if(error) throw Error(error)
 const result = {missing:[...missingNames],...api.collect()}
 if(dirty) {
   dirty=false
   handles.clear()
   result.tree=tree(container)
 }
 if(changed) {result.storage=storage;changed=false}
 result.next=nextTimer()
 return JSON.stringify(result)
}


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
const sdk={host,
 CHAT_EMPTY_AREA:'chat.empty',TRANSCRIPT_DIRECTIVE_AREA:'transcript.directives',
 COMPOSER_AREAS:{top:'composer.top',bottom:'composer.bottom'},
 THEMES_AREA:"themes",ROUTES_AREA:'routes',SIDEBAR_NAV_AREA:'sidebar.nav',PALETTE_AREA:'palette',KEYBINDS_AREA:'keybinds',PANES_AREA:'panes',
 writeClipboardText:api.os.writeClipboard,openExternalLink:api.os.openExternal,
 atom,computed,useValue,useQuery,useMutation,useQueryClient,queryClient,icons,createBudgetedLoop,
 cn:(...a)=>a.filter(Boolean).join(' '),haptic:()=>missing('haptic'),Tip:p=>p.children,
 Button:'button',RowButton:'button',SearchField:'SearchField',Input:'input',GlyphSpinner:()=>'…',
 ListRow:p=>h('section',{},h('h2',{},p.title),h('p',{},p.description),p.action),
 ToggleRow:p=>h('section',{},h('switch',{selected:p.checked,onClick:()=>p.onChange(!p.checked)},p.label),h('p',{},p.description)),
 SegmentedControl:p=>h('row',{},p.options.map(o=>h('button',{key:o.id,selected:o.id===p.value,onClick:()=>p.onChange(o.id)},o.label))),
 ...controls,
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
