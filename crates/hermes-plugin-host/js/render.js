import {clock,nextTimer,tick} from './clock'
import {CopyButton,Guard,components,icons,plain,translations,unavailable} from './sdk'
import {bridge} from './bridge'
import {imported,inspect} from './inspect'
import {absent,attempt,deny,guarded,missing,rejected,report,reports} from './report'
import {Element,Event,measured,page} from './dom'
import {find,handles,picture,styles} from './tree'
import {installWindow,viewChanged,weight} from './window'
import {setLanguage,setZone} from './intl'
import {view} from './view'
import * as status from './status'
import React from 'react'
import * as jsx from 'react/jsx-runtime'
import * as jsxDev from 'react/jsx-dev-runtime'
import Reconciler from 'react-reconciler'
import {atom,computed} from 'nanostores'
import {useStore as useValue} from '@nanostores/react'
import {QueryClient,QueryClientProvider,useQuery,useQueryClient,useMutation,environmentManager} from '@tanstack/react-query'

const h=React.createElement,noop=()=>{},empty=()=>null,no=()=>false
const api=bridge()
let priority=0

// React and its elements
function detach(p,c) {
  const i=p.children.indexOf(c)
  if(i>=0) p.children.splice(i,1)
  if(c.parent===p) c.parent=null
}
function append(p,c) {
  detach(p,c)
  p.children.push(c)
  c.parent=p
}
function before(p,c,b) {
  detach(p,c)
  p.children.splice(p.children.indexOf(b),0,c)
  c.parent=p
}
const renderer=Reconciler({
  rendererVersion:'0.1.0',rendererPackageName:'hermes-light',isPrimaryRenderer:true,supportsMutation:true,
  getRootHostContext:()=>({}),getChildHostContext:c=>c,
  getPublicInstance(n) {
    n.held=true
    return n
  },
  prepareForCommit:empty,resetAfterCommit:()=>{page.dirty=true},
  createInstance(tag,props) {
    const n=new Element(tag,props)
    if(tag==='style') styles.add(n)
    return n
  },
  appendInitialChild:append,appendChild:append,appendChildToContainer:append,
  insertBefore:before,insertInContainerBefore:before,removeChild:detach,removeChildFromContainer:detach,
  clearContainer:p=>{p.children=[]},resetTextContent:p=>{p.children=[]},
  finalizeInitialChildren:(n,_,props)=>{if(props.autoFocus) n.focus();return false},shouldSetTextContent:no,createTextInstance:text=>new Element('#',{text}),
  commitTextUpdate:(n,_,text)=>n.update({text}),commitUpdate:(n,_,__,props)=>n.update(props),
  scheduleTimeout:clock.setTimeout,cancelTimeout:clock.clearTimeout,noTimeout:-1,
  supportsMicrotasks:true,scheduleMicrotask:fn=>{Promise.resolve().then(fn)},
  setCurrentUpdatePriority:p=>{priority=p},getCurrentUpdatePriority:()=>priority,resolveUpdatePriority:()=>priority||2,
  shouldAttemptEagerTransition:no,detachDeletedInstance:noop,maySuspendCommit:no,maySuspendCommitOnUpdate:no,
  maySuspendCommitInSyncRender:no,preloadInstance:()=>true,startSuspendingCommit:noop,suspendInstance:noop,
  suspendOnActiveViewTransition:noop,waitForCommitToBeReady:empty,NotPendingTransition:null,
  HostTransitionContext:React.createContext(null),resetFormInstance:noop,
  hideInstance:n=>{n.hidden=true},hideTextInstance:n=>{n.hidden=true},unhideInstance:n=>{n.hidden=false},unhideTextInstance:n=>{n.hidden=false}
})
const container=page.root=new Element('root',{})
// The page around it answers selectors such as .dark, but holds nothing of the app.
container.parent=page.body
const root=renderer.createContainer(container,1,null,false,null,'',report,noop,report,noop)
function settle() {
  renderer.flushSyncWork()
  renderer.flushPassiveEffects()
}
function mount(element) {
  renderer.updateContainerSync(element,root,null,null)
  settle()
}

// Contributions
const entries=new Map(),disposers=[],localeListeners=new Set(),paneAtoms=new Map()
let ready=false,storage={},changed=false,paintNeeded=false,slot=null,route=null,sheet=null,workspace=null,defaults=[]

const state={}
for(const [name,value] of Object.entries({
  gateway:'idle',profile:null,gatewayProfile:null,connectionId:null,focusedSessionId:null,focusedStoredSessionId:null,focusedSessionProfile:null,
  focusedSessionOwner:null,activeSessionId:null,busy:false,awaitingResponse:false,model:'',cwd:'',focusedUsage:null,viewport:{width:0,height:0,narrow:false}
})) state[name]=atom(value)
// What the window does not know stays empty, and the plugin's row says so.
const states=new Proxy(state,{get(all,name) {
  if(typeof name!=='string'||name in all) return all[name]
  missing('host.state.'+name)
  return all[name]=atom(null)
}})
const viewAtom=atom(0),epoch=atom(1)

// It looked for `window` before there was one, and a server never asks again by itself.
environmentManager.setIsServer(no)
const queryClient=new QueryClient({defaultOptions:{queries:{retry:false},mutations:{retry:false}}})
function save(key,value) {
  const {[key]:_,...rest}=storage
  const text=JSON.stringify(value===undefined?rest:{...rest,[key]:value})
  if(weight(text)>131072) throw Object.assign(Error('the storage of this plugin is full'),{name:'QuotaExceededError'})
  storage=JSON.parse(text)
  changed=true
}

const messages={}
const merge=(a,b)=>{
  const out={...a}
  for(const [key,value] of Object.entries(b??{})) out[key]=value&&typeof value==='object'&&typeof out[key]==='object'?merge(out[key],value):value
  return out
}
function translate(key,...args) {
  const look=language=>String(key).split('.').reduce((at,part)=>at?.[part],messages[language])??messages[language]?.[key]
  const text=look(view.language)??look('en')
  return typeof text==='function'?String(attempt(text,...args)??key):typeof text==='string'?text:String(key)
}

function register(c) {
  if(typeof c?.id!=='string'||typeof c.area!=='string') {
    report(Error('a contribution without id or area'))
    return noop
  }
  const key=c.area+':'+c.id
  entries.set(key,c)
  paintNeeded=true
  return ()=>{
    if(entries.get(key)===c) entries.delete(key)
    paintNeeded=true
  }
}
function track(off) {
  const once=()=>{
    const at=disposers.indexOf(once)
    if(at<0) return
    disposers.splice(at,1)
    off()
  }
  disposers.push(once)
  return once
}
function context(id) {
  return guarded({
    source:'plugin:'+id,...api.ctx,register:c=>track(register(c)),
    registerMany:list=>{
      const all=list.map(register)
      return track(()=>all.forEach(off=>off()))
    },
    registerSettingsPage:p=>{
      const all=[p,...p.children??[]].map(c=>register({...c,area:'settings.plugins'}))
      return track(()=>all.forEach(off=>off()))
    },
    onDispose:fn=>{track(fn)},onEvent:(type,fn)=>track(api.ctx.onEvent(type,fn)),
    // For these a refusal is a normal answer: the full app gives none on some servers either.
    socket:()=>{missing('ctx.socket');return noop},
    runAction:id=>{missing('ctx.runAction');return {ok:false,reason:'unavailable',error:`${id} is not available in this app`}},listActions:()=>[],
    // These end with the plugin.
    setTimeout:(fn,ms)=>{
      const off=track(()=>clock.clearTimeout(timer)),timer=clock.setTimeout(()=>{off();fn()},ms)
      return off
    },
    setInterval:(fn,ms)=>{
      const timer=clock.setInterval(fn,ms)
      return track(()=>clock.clearInterval(timer))
    },
    addEventListener:(target,type,fn,options)=>{
      target?.addEventListener?.(type,fn,options)
      return track(()=>target?.removeEventListener?.(type,fn,options))
    },
    storage:{get:(key,fallback)=>Object.hasOwn(storage,key)?JSON.parse(JSON.stringify(storage[key])):fallback,set:save,remove:key=>save(key,undefined)},
    i18n:{
      register:bundles=>{for(const [name,texts] of Object.entries(bundles??{})) messages[name]=merge(messages[name],texts);viewAtom.set(viewAtom.get()+1);return noop},
      t:translate,onLocaleChange:fn=>{localeListeners.add(fn);return track(()=>localeListeners.delete(fn))},
      registerAppLocale:()=>{missing('ctx.i18n.registerAppLocale');return noop}
    },
    os:guarded(api.os,'ctx.os')
  },'ctx')
}

function paneVisibility(id) {
  if(!paneAtoms.has(id)) paneAtoms.set(id,atom(false))
  return paneAtoms.get(id)
}
function close(area) {
  if(area==='routes') route=null
  else {
    const old=workspace
    if(sheet) paneVisibility(sheet).set(false)
    sheet=workspace=null
    attempt(old?.onClose)
  }
  paintNeeded=true
}
const pathOf=c=>c.data?.path
function navigate(path) {
  if(![...entries.values()].some(c=>c.area==='routes'&&pathOf(c)===path)) return deny('host.navigate('+path+')')
  route=path
  paintNeeded=true
}
const paneOf=id=>[...entries.values()].find(c=>c.area==='panes'&&(c.id===id||c.data?.id===id||id?.endsWith?.(':'+c.id)))
function revealPane(id) {
  const pane=paneOf(id)
  if(!pane) return deny('host.revealPane('+id+')')
  close('panes')
  sheet=pane.id
  paneVisibility(id).set(true)
  paneVisibility(sheet).set(true)
  paintNeeded=true
}
function openWorkspace(id,options) {
  close('panes')
  const own=workspace={...options,id}
  paintNeeded=true
  return ()=>{if(workspace===own) close('panes')}
}
const refuse=name=>async()=>{missing('host.'+name);throw Error('host.'+name+' is not available in this app')}
const host=guarded({
  state:states,...api.host,navigate,revealPane,paneVisibility,openWorkspace,
  // Nothing hides a pane for good here, so there is nothing to bring back.
  undismissPane:noop,
  activeConnectionId:()=>state.connectionId.get(),
  openSession:(id,options)=>api.call('openSession',{id:String(id),profile:options?.profile??options?.route?.targetProfile??null},true),
  newChat:profile=>api.call('newChat',{profile:profile?.targetProfile??profile??null},true),
  listPersistedSessions:(_,options)=>api.call('sessions',{profile:options?.profile??null,limit:options?.limit??200}),
  profileRoutes:async()=>[{connectionId:state.connectionId.get(),mode:'remote',primary:true,profile:state.profile.get(),targetProfile:state.profile.get()}],
  servedByHermesCloud:no,warmAgent:noop,prepareUserOpen:async()=>{},
  ...Object.fromEntries(['logs','status','connections','agents','ensureAgent','deleteProfile','restartGateway','relayOwnerId','completeMcpOAuth','retainProfile','setPersistedSessionHidden'].map(name=>[name,refuse(name)]))
},'host')

// An entry of a strip that is described and not drawn: a button, or one with a menu or a card.
const follow=({onSelect,to,href})=>onSelect?e=>onSelect({shiftKey:!!e?.shiftKey}):to?()=>navigate(to):href?()=>api.os.openExternal(href):undefined
function BarItem({data,label,named}) {
  const [open,setOpen]=React.useState(false)
  const {menuItems,menuContent,detail}=data
  const change=v=>{setOpen(v);data.onMenuOpenChange?.(v)}
  const run=follow({...data,onSelect:data.onSelect??data.run}),menu=!!menuItems?.length
  const button=h('Button',{variant:'ghost',size:'sm',className:data.className,disabled:data.disabled||!run&&!menu&&!menuContent,title:data.title,'aria-label':label,onClick:run},
    data.icon,named&&data.label,detail&&h('span',{className:'text-(--ui-text-tertiary)'},detail))
  if(menu) return h(components.DropdownMenu,{open,onOpenChange:change},h(components.DropdownMenuTrigger,{asChild:true},button),
    h(components.DropdownMenuContent,{},menuItems.filter(item=>!item.hidden).map(item=>h(components.DropdownMenuItem,{key:item.id,disabled:item.disabled,onSelect:follow(item)},item.checked?h(icons.Check,{size:12}):item.icon,item.label))))
  if(menuContent) return h(components.Popover,{open,onOpenChange:change},h(components.PopoverTrigger,{asChild:true},button),
    h(components.PopoverContent,{className:data.menuClassName},typeof menuContent==='function'?menuContent(()=>change(false)):menuContent))
  return button
}

// What the window shows of each contribution
const DRAWN=['composer.top','composer.bottom','statusBar.right','statusBar.left','titleBar.center','titleBar.left','titleBar.right','settings.plugins']
function surface(key,c) {
  if(c.enabled===false||(c.when&&!c.when())) return null
  const data=c.data??{},area=c.area
  if(area==='themes') return h('surface',{key,area,theme:data})
  if(area==='chat.empty'||area==='transcript.directives') {
    const render=data.render??c.render,name=data.name??c.id
    if(!render) return null
    const active=slot?.area===area&&(area==='chat.empty'||slot.name===name)
    return h('surface',{key,area,name,ticket:active?slot.ticket:null},active&&h(Guard,{key:slot.ticket},h(render,slot.props)))
  }
  let view=null,onClick=data.run??data.onSelect,selected=false
  if(area==='routes') {
    selected=route!==null&&route===data.path
    onClick=()=>navigate(data.path)
  } else if(area==='panes') {
    selected=sheet===c.id
    onClick=()=>revealPane(c.id)
  } else if(area==='sidebar.nav') {
    selected=route!==null&&route===data.path
    onClick??=()=>navigate(data.path)
  } else if(!DRAWN.includes(area)&&area!=='palette'&&area!=='keybinds') {
    missing(area)
    return null
  }
  if(data.hidden) return null
  const label=typeof data.label==='string'?data.label:undefined
  const render=c.render??data.render
  if(render) view=selected||area!=='routes'&&area!=='panes'?h(render):null
  else if(/^(statusBar|titleBar)\./.test(area)) {
    view=h(BarItem,{data,label,named:area.startsWith('status')})
    onClick=null
  }
  return h('surface',{
    key,area,name:c.id,title:c.title??data.title??label??c.id,order:c.order,selected,onClick:view&&area!=='routes'&&area!=='panes'?undefined:onClick,
    defaults:data.defaults,keywords:data.keywords,path:data.path,icon:typeof data.codicon==='string'?data.codicon:typeof data.icon==='string'?data.icon:data.icon?.displayName
  },view&&h(Guard,{key:'guard'},view))
}
function paint() {
  paintNeeded=false
  const items=[]
  for(const [key,c] of [...entries].sort(([,a],[,b])=>(a.order??0)-(b.order??0))) {
    const item=attempt(surface,key,c)
    if(item) items.push(item)
  }
  if(workspace) {
    items.push(h('surface',{key:'workspace:'+workspace.id,area:'workspace',selected:true,title:workspace.title??workspace.id},h(Guard,{key:'guard'},h(workspace.render))))
  }
  mount(h(QueryClientProvider,{client:queryClient},...items))
}

// Events of the window travel through the plugin's tree as they would in a browser.
function fire(target,type,name,init,bubbles=true) {
  const e=new Event(type,{bubbles,cancelable:true,button:0,detail:1,clientX:0,clientY:0,shiftKey:false,ctrlKey:false,altKey:false,metaKey:false,...init,target})
  const path=e.composedPath()
  if(bubbles) for(const n of [...path].reverse()) if(!e.stopped&&n.own[name+'Capture']) attempt(n.own[name+'Capture'],Object.assign(e,{currentTarget:n}))
  for(const n of bubbles?path:[target]) {
    if(e.stopped) break
    if(n.own.disabled&&n.tag!=='surface') continue
    e.currentTarget=n
    if(typeof n.own[name]==='function') attempt(n.own[name],e)
    n.dispatchEvent(e)
  }
  if(bubbles&&!e.stopped) document.dispatchEvent(e)
  if(bubbles&&!e.stopped) globalThis.dispatchEvent(e)
  return e
}
page.submit=form=>{
  if(form) fire(form,'submit','onSubmit',{})
}
page.click=n=>{
  for(const [type,name] of [['pointerdown','onPointerDown'],['mousedown','onMouseDown'],['pointerup','onPointerUp'],['mouseup','onMouseUp']]) fire(n,type,name,{})
  if(fire(n,'click','onClick',{}).defaultPrevented) return
  // What a browser does by itself after a click.
  const hit=n.closest('a,button,Button,summary,label,option')
  if(!hit||hit.props.disabled) return
  const p=hit.props
  if(hit.tag==='a'&&p.href) {
    if(String(p.href).startsWith('#')) attempt(navigate,String(p.href).slice(1))
    else api.os.openExternal(p.href)
  } else if(hit.tag==='summary') {
    const box=hit.closest('details')
    box.open=!(box.open??!!box.props.open)
    page.dirty=true
    fire(box,'toggle','onToggle',{},false)
  } else if(hit.tag==='label') {
    const field=find(hit,c=>c.tag==='switch'||c.tag==='input')
    if(field?.tag==='switch') attempt(field.own.onClick)
    else if(field&&!field.props.disabled) change(field,!field.checked)
  } else if((p.type??(hit.tag==='button'?'submit':'button'))==='submit') page.submit(hit.closest('form'))
}
function change(n,value) {
  if(n.tag==='SearchField') {
    n.value=value
    return attempt(n.own.onChange,value)
  }
  if(typeof value==='boolean') n.checked=n.own.type==='radio'||value
  else n.value=value
  n.touched=true
  page.dirty=true
  fire(n,'input','onInput',{})
  fire(n,'change','onChange',{})
  // A field that React holds shows React's value again unless the plugin took the new one.
  if(n.own.checked!=null) n.checked=!!n.own.checked
}
const turns={
  click(n,{count}) {
    page.click(n)
    if(count===2) fire(n,'dblclick','onDoubleClick',{detail:2})
  },
  activate:n=>page.click(n),
  leave:n=>{if(n.own.onDismiss) attempt(n.own.onDismiss)},
  pick:(n,{value})=>change(n,value),
  change:(n,{value,seq})=>{
    n.seq=seq??0
    change(n,value)
  },
  key(n,{value}) {
    const {key,...mods}=value
    const e=fire(n,'keydown','onKeyDown',{key,code:key,...mods})
    if(!e.defaultPrevented&&key==='Enter') {
      if(n.tag==='textarea') defaults.push(n.key)
      else page.submit(n.closest('form'))
    }
    fire(n,'keyup','onKeyUp',{key,code:key,...mods})
  },
  focus(n,{value}) {
    page.focus=value?n:page.focus===n?null:page.focus
    fire(n,value?'focus':'blur',value?'onFocus':'onBlur',{relatedTarget:null})
  },
  hover(n,{value}) {
    const [enter,over]=value?['Enter','Over']:['Leave','Out']
    fire(n,'pointer'+enter.toLowerCase(),'onPointer'+enter,{},false)
    fire(n,'mouse'+enter.toLowerCase(),'onMouse'+enter,{},false)
    fire(n,'mouse'+over.toLowerCase(),'onMouse'+over,{})
  },
  menu:n=>fire(n,'contextmenu','onContextMenu',{button:2}),
  size:(n,{value})=>measured(n,value)
}

function look(next) {
  const spoken=view.language
  Object.assign(view,next)
  setLanguage(view.language)
  setZone(view.zone)
  state.viewport.set({width:view.width,height:view.height,narrow:view.width<640})
  viewChanged()
  viewAtom.set(viewAtom.get()+1)
  if(spoken!==view.language) for(const fn of localeListeners) attempt(fn)
  paintNeeded=true
}
function know(values) {
  for(const [key,value] of Object.entries(values??{})) if(state[key]) {
    if(key==='gateway'&&value==='open'&&state.gateway.get()!=='open') epoch.set(epoch.get()+1)
    state[key].set(value)
  }
}

function start(plugin,config) {
  const {id,values,view:first,state:known}=JSON.parse(config)
  if(plugin?.id!==id) throw Error('the plugin calls itself '+plugin?.id)
  storage=values??{}
  look(first??{})
  know(known)
  // What it managed to register stays, and the rest is told.
  const dispose=attempt(()=>plugin.register(context(id)))
  if(typeof dispose==='function') track(dispose)
  else if(typeof dispose?.then==='function') dispose.then(off=>{if(typeof off==='function') track(off)})
  ready=true
  paint()
}
function step(text) {
  const event=JSON.parse(text),{kind,id,value,ok}=event
  api.turn(kind==='click')
  if(kind==='reply') api.reply({id,ok,value})
  if(kind==='signal') api.signal(value)
  if(kind==='slot') {slot=value;paintNeeded=true}
  if(kind==='close') close(value)
  if(kind==='view') look(value)
  if(kind==='state') know(value)
  if(kind==='stop') {
    ready=false
    attempt(mount,null)
    for(const off of [...disposers].reverse()) attempt(off)
    queryClient.clear()
    return
  }
  const n=handles.get(id)
  if(n&&turns[kind]&&(!n.props.disabled||kind==='size')) renderer.flushSyncFromReconciler(()=>attempt(turns[kind],n,event))
  if(kind==='tick') tick()
}
// A text cut inside an emoji leaves half of a character, which no JSON reader takes.
const wellFormed=json=>json.replace(/\\(?:ud[89a-f][0-9a-f]{2}|[^])/g,part=>part.length>2?'\\ufffd':part)
function frame() {
  if(ready&&paintNeeded) paint()
  settle()
  let drawn=null
  if(page.dirty) {
    page.dirty=false
    drawn=picture(container)
  }
  const result={...api.collect(),...reports(),defaults:defaults.splice(0),...drawn}
  if(changed) {
    result.storage=storage
    changed=false
  }
  result.next=nextTimer()
  return wellFormed(JSON.stringify(result))
}

function createBudgetedLoop(fn,{fps=10,idleWhen=no}={}) {
  let token
  const wake=()=>{
    clock.clearTimeout(token)
    if(!idleWhen()) token=clock.setTimeout(()=>{fn(performance.now());wake()},1000/Math.max(1,Math.min(fps,30)))
  }
  wake()
  return {wake,dispose:()=>clock.clearTimeout(token)}
}
const setTheme=name=>{api.call('theme',{name:String(name)},true).catch(noop)}
const setMode=mode=>{api.call('mode',{mode:String(mode)},true).catch(noop)}
const known=name=>view.themes.some(t=>t.name===name)||[...entries.values()].some(c=>c.area==='themes'&&c.data?.name===name)
function useTheme() {
  useValue(viewAtom)
  const mode=view.dark?'dark':'light'
  return {
    theme:{name:view.theme,label:view.label,colors:view.colors},themeName:view.theme,defaultThemeName:view.theme,mode:view.mode,resolvedMode:mode,renderedMode:mode,
    availableThemes:view.themes,setTheme,setMode,previewTheme:absent('previewTheme'),clearThemePreview:noop
  }
}
CopyButton.write=api.os.writeClipboard
const sdk={
  ...plain,...components,host,icons,atom,computed,useValue,useQuery,useMutation,useQueryClient,queryClient,createBudgetedLoop,
  writeClipboardText:api.os.writeClipboard,openExternalLink:url=>{api.os.openExternal(url)},
  requestTheme:name=>known(name)&&(setTheme(name),true),useTheme,
  useI18n() {
    useValue(viewAtom)
    return {t:translations(),locale:view.language,isLoadingConfig:false,setLocale:async()=>deny('setLocale')}
  },
  usePluginI18n() {
    useValue(viewAtom)
    return translate
  },
  gatewayActivationEpoch:()=>epoch.get(),useGatewayActivationEpoch:()=>useValue(epoch),
  pluginSettingsHref:(id,page)=>'#/settings?tab=plugins&plugin='+id+(page?':'+page:''),
  Contribute({children,area,id,order,title}) {
    React.useEffect(()=>register({area,id,order,title,render:()=>children}))
    return null
  }
}
const {uuid}=installWindow({api,storage:()=>storage,save,navigate})
sdk.randomUuid=uuid

const mods={'@hermes/plugin-sdk/status':status,react:React,'react/jsx-runtime':jsx,'react/jsx-dev-runtime':jsxDev,'@hermes/plugin-sdk':sdk}
function prepare(source) {
  for(const name of imported(source)) if(!(name in sdk)) sdk[name]=unavailable(name)
}
const shim=name=>{
  const keys=Object.keys(mods[name]).filter(key=>key!=='default'&&/^[a-zA-Z_$][\w$]*$/.test(key))
  return 'const m=__hermes.mods['+JSON.stringify(name)+'];export default m;export const {'+keys.join(',')+'}=m;'
}
// One name for the worker, out of the way of whatever the plugin calls its own.
Object.defineProperty(globalThis,'__hermes',{value:Object.freeze({mods,start,step,frame,prepare,shim,rejected,inspect:source=>JSON.stringify({declaration:inspect(source)})})})
