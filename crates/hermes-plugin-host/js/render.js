import {resolveStyle,nextTimer} from './compat'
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
 for(const k of ['text','value','className','placeholder','type','disabled','title','aria-label','aria-pressed','style','selected'])
  if(p[k]!=null)out[k]=p[k]
 out.style=resolveStyle(p)
 if(p.onClick)out.click=true
 if(p.onChange)out.change=true
 for(const child of n.children)if(!child.hidden)out.children.push(tree(child,d+1))
 return out
}
function frame() {
 renderer.flushSyncWork()
 renderer.flushPassiveEffects()
 if(error) throw Error(error)
 const result = {}
 if(dirty) {
   dirty=false
   handles.clear()
   result.tree=tree(container)
 }
 result.next=nextTimer()
 return JSON.stringify(result)
}

const entries=new Map(), disposers=[]
let ready=false
function register(c) {
 const key=c.area+':'+c.id
 entries.set(key,c)
 if(ready) paint()
 return () => {
   if(entries.get(key)===c) entries.delete(key)
   if(ready) paint()
 }
}
function paint() {
 const items=[]
 for(const [key,c] of entries) {
   if(c.render) items.push(h('surface',{key,title:c.title},h(c.render)))
 }
 mount(h(React.Fragment,{},...items))
}

function start(plugin,config) {
 const {id}=JSON.parse(config)
 if(plugin.id!==id) throw Error('wrong id')
 plugin.register({register,onDispose:f=>disposers.push(f)})
 ready=true
 paint()
}
function step(event) {
 const {kind,id,value}=JSON.parse(event)
 if(kind==='stop') {
   ready=false
   mount(null)
   for(const off of disposers.reverse()) off()
   return
 }
 const n=handles.get(id)
 if(n && !n.props.disabled) {
   const target={value,checked:!!value}
   const e={target,currentTarget:target,preventDefault:noop,stopPropagation:noop}
   renderer.flushSyncFromReconciler(()=>{
     if(kind==='click') n.props.onClick?.(e)
     if(kind==='change') n.props.onChange?.(e)
   })
 }
 tick()
}

const sdk={atom,computed,useValue}
Object.assign(globalThis,{mods:{'@hermes/plugin-sdk/status':status,react:React,'react/jsx-runtime':jsx,'react/jsx-dev-runtime':jsxDev,'@hermes/plugin-sdk':sdk},start,step,frame,
 shim:name=>{const m=mods[name];return 'const m=globalThis.mods['+JSON.stringify(name)+'];export default m;export const {'+Object.keys(m).filter(k=>k!=='default'&&/^[a-zA-Z_$][\w$]*$/.test(k)).join(',')+'}=m;'}})
