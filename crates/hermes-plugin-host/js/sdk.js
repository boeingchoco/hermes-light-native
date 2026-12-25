// The parts of @hermes/plugin-sdk that need no window: components, formatting, colours, names of areas.
// Components are made of plain elements with the classes of the desktop app, so one style engine draws both.
import React from 'react'
import {absent,describe,missing,report} from './report'
import {clock} from './clock'
import {view,words} from './view'
const h=React.createElement

export function cn(...list) {
  const out=[]
  for(const item of list.flat(Infinity)) {
    if(typeof item==='string'||typeof item==='number'&&item) out.push(item)
    else if(item&&typeof item==='object') out.push(...Object.keys(item).filter(key=>item[key]))
  }
  return out.join(' ')
}

// Areas. Those the window does not have are noted when a plugin fills them.
export const areas={
  PANES_AREA:'panes',ROUTES_AREA:'routes',SIDEBAR_NAV_AREA:'sidebar.nav',PALETTE_AREA:'palette',KEYBINDS_AREA:'keybinds',THEMES_AREA:'themes',
  CHAT_EMPTY_AREA:'chat.empty',TRANSCRIPT_DIRECTIVE_AREA:'transcript.directives',SETTINGS_PLUGINS_AREA:'settings.plugins',
  STATUSBAR_AREAS:{left:'statusBar.left',right:'statusBar.right'},
  TITLEBAR_AREAS:{center:'titleBar.center',left:'titleBar.left',right:'titleBar.right'},
  COMPOSER_AREAS:{
    top:'composer.top',bottom:'composer.bottom',underside:'composer.underside',leading:'composer.leading',actions:'composer.actions',
    middleware:'composer.middleware',attachments:'composer.attachments',microActions:'composer.microActions',
    atCompletions:'composer.atCompletions',modelPill:'composer.modelPill',contextMenu:'composer.contextMenu'
  },
  SESSION_ROW_AREAS:{leading:'sessionRow.leading',trailing:'sessionRow.trailing'},APPEARANCE_AREAS:{extra:'appearance.extra'},
  KANBAN_CARD_AREAS:{badges:'kanban.card.badges'},TOOL_MEDIA_RENDERER_AREA:'transcript.toolMedia',MODEL_MENU_ROW_AREA:'modelMenu.row',
  CHAT_HEADER_IDENTITY_AREA:'chat.header.identity',CHAT_OVERLAY_AREA:'chat.overlay',SIDEBAR_NAV_PREFS_AREA:'sidebarNav.prefs',
  SIDEBAR_PROFILE_GROUP_HEADER_AREA:'sidebar.profileGroup.header',WORKSPACE_PAGE_HEADER_AREA:'workspace.pageHeader'
}

// Time and numbers, as in lib/time.ts and shared/format.ts of the desktop app.
const SECOND=1000,MINUTE=60*SECOND,HOUR=60*MINUTE,DAY=24*HOUR
function relativeTime(target,now=Date.now(),locale) {
  const diff=target-now,abs=Math.abs(diff),sign=diff<0?-1:1
  const [unit,size]=abs<MINUTE?['second',SECOND]:abs<HOUR?['minute',MINUTE]:abs<DAY?['hour',HOUR]:['day',DAY]
  return new Intl.RelativeTimeFormat(locale,{numeric:'auto',style:'short'}).format(sign*Math.round(abs/size),unit)
}
function coarseElapsed(delta) {
  const ms=Math.max(0,delta)
  const [unit,size]=ms>=DAY?['day',DAY]:ms>=HOUR?['hour',HOUR]:ms>=MINUTE?['minute',MINUTE]:['second',SECOND]
  return {unit,value:Math.floor(ms/size)}
}
function formatAgo(from,labels,now=Date.now()) {
  const {unit,value}=coarseElapsed(now-from)
  if(unit==='second') return value<2?labels.ageNow:labels.ageSeconds(value)
  return {day:labels.ageDays,hour:labels.ageHours,minute:labels.ageMinutes}[unit](value)
}
function compactNumber(value) {
  const n=Number(value??0)
  if(!Number.isFinite(n)||n<=0) return '0'
  const short=(v,mark)=>v.toFixed(1).replace(/\.0$/,'')+mark
  return n>=999950?short(n/1e6,'M'):n>=999.5?short(n/1e3,'k'):String(Math.round(n))
}
// The language can change, so these ask Intl each time.
const dated=options=>({
  format:date=>new Intl.DateTimeFormat(undefined,options).format(date),
  formatToParts:date=>new Intl.DateTimeFormat(undefined,options).formatToParts(date),
  resolvedOptions:()=>new Intl.DateTimeFormat(undefined,options).resolvedOptions()
})
const EFFORTS=['minimal','low','medium','high','xhigh','max','ultra','persistent']
const EFFORT_LABELS={none:'Off',minimal:'Min',low:'Low',medium:'Med',high:'High',xhigh:'XHigh',max:'Max',ultra:'Ultra',persistent:'Persistent'}

const profileColor=name=>{
  const key=(name??'').trim()
  if(!key||key==='default') return null
  let hash=0
  for(let i=0;i<key.length;i++) hash=hash*31+key.charCodeAt(i)>>>0
  return `hsl(${hash%360} 68% 58%)`
}
export class LruCache {
  #map=new Map()
  constructor(limit) {this.limit=limit}
  get size() {return this.#map.size}
  has(key) {return this.#map.has(key)}
  get(key) {
    if(!this.#map.has(key)) return undefined
    const value=this.#map.get(key)
    this.#map.delete(key)
    this.#map.set(key,value)
    return value
  }
  set(key,value) {
    this.#map.delete(key)
    this.#map.set(key,value)
    if(this.#map.size>this.limit) this.#map.delete(this.#map.keys().next().value)
  }
  delete(key) {return this.#map.delete(key)}
  clear() {this.#map.clear()}
}
const composing=e=>!!(e?.nativeEvent?.isComposing||e?.isComposing)
export const plain={
  cn,...areas,LruCache,relativeTime,coarseElapsed,formatAgo,compactNumber,
  fmtDateTime:dated({dateStyle:'medium',timeStyle:'short'}),
  fmtDayTime:dated({day:'numeric',hour:'numeric',minute:'2-digit',month:'short'}),
  profileColor,profileColorSoft:(color,percent=16)=>`color-mix(in srgb, ${color} ${percent}%, transparent)`,
  PROFILE_SWATCHES:Array.from({length:12},(_,i)=>`hsl(${i*30} 68% 58%)`),
  isImeComposing:composing,isSubmitEnter:e=>e.key==='Enter'&&!composing(e),
  formatModifierToken:mod=>({mod:'Ctrl',ctrl:'Ctrl',alt:'Alt',shift:'Shift',meta:'Win'})[mod]??mod,
  isEditableTarget:n=>['input','textarea','select'].includes(n?.tag),
  REASONING_EFFORTS:EFFORTS,REASONING_EFFORT_VALUES:['none',...EFFORTS],DEFAULT_REASONING_EFFORT:'medium',
  reasoningEffortLabel:effort=>EFFORT_LABELS[String(effort??'').trim().toLowerCase()]??effort??'',
  PROFILE_ID_ARG_RE:/^[a-z0-9][a-z0-9_-]{0,63}$/,APPROVAL_RESPOND_TIMEOUT_MS:15000,
  defaultAgentDisplayName:name=>name||'default',onBrowserZoomSettled:()=>()=>{},usePortalShell:()=>false,
  GHOST_ICON_BTN:'size-7 shrink-0 rounded-md p-0 text-(--ui-text-tertiary) hover:bg-(--chrome-action-hover)',
  PRIMARY_ICON_BTN:'size-7 shrink-0 rounded-full p-0 bg-foreground text-background',
  SIDEBAR_ROW_LEAD:'grid size-4 shrink-0 place-items-center',SIDEBAR_TRUNCATED_LEADING:'min-w-0 truncate',
  composerInputBacking:'',composerSurfaceRing:'',OVERLAY_SURFACE_SELECTOR:'[role="dialog"]',
  haptic() {}
}

// Icons are names here. The window has a drawing for the usual ones.
export const Icon=({name,size,className,style,spinning,title,'aria-label':label})=>h('icon',{name,size,className,style,title,'aria-label':label,spin:spinning||undefined})
const known=new Map()
export const icons=new Proxy({},{
  get(_,name) {
    if(typeof name!=='string') return undefined
    if(!known.has(name)) known.set(name,Object.assign(p=>h(Icon,{...p,name}),{displayName:name}))
    return known.get(name)
  },
  has:()=>true
})

// Boxes with a tone
const BADGE={
  default:'bg-primary/10 text-primary',muted:'bg-muted text-muted-foreground',success:'bg-(--ui-green)/10 text-(--ui-green)',
  warn:'bg-(--ui-yellow)/10 text-(--ui-yellow)',destructive:'bg-destructive/10 text-destructive',
  outline:'border border-(--ui-stroke-secondary) text-muted-foreground',solid:'bg-primary text-primary-foreground'
}
function Badge({className,size,variant,asChild,children,...rest}) {
  const look=cn('inline-flex w-fit shrink-0 items-center gap-1 rounded-[3px] font-medium whitespace-nowrap',BADGE[variant]??BADGE.default,
    size==='xs'?'px-1 py-px text-[0.6rem]':'px-1.5 py-0.5 text-[0.65rem]',className)
  if(asChild&&React.isValidElement(children)) return React.cloneElement(children,{className:cn(look,children.props.className)})
  return h('span',{'data-slot':'badge','data-variant':variant??'default',...rest,className:look},children)
}
const TONE={good:'bg-primary',muted:'bg-muted-foreground/40',warn:'bg-(--ui-yellow)',bad:'bg-destructive'}
const StatusDot=({className,tone,...rest})=>h('span',{'aria-hidden':'true',...rest,className:cn('inline-block size-1.5 shrink-0 rounded-full',TONE[tone]??TONE.muted,className)})
const PILL={good:'bg-primary/10 text-primary',warn:'bg-(--ui-yellow)/10 text-(--ui-yellow)',bad:'bg-destructive/10 text-destructive'}
const CenterText=({icon,title,description,below,className})=>h('div',{className:cn('flex flex-col items-center justify-center gap-2 px-4 py-6 text-center',className)},
  icon,title&&h('div',{className:'text-sm font-medium'},title),description&&h('div',{className:'max-w-md text-xs text-muted-foreground'},description),below&&h('div',{className:'mt-2 flex flex-col items-center gap-2'},below))
function Kbd({children,className,size,variant,...rest}) {
  return h('kbd',{...rest,className:cn('inline-flex h-5 min-w-5 shrink-0 items-center justify-center rounded border border-(--ui-stroke-secondary) bg-(--ui-bg-elevated) px-1.5 font-mono text-muted-foreground',
    size==='sm'?'text-[0.625rem]':'text-[0.6875rem]',className)},children)
}
function CopyButton({appearance='button',buttonSize,buttonVariant='ghost',children,className,disabled,errorMessage,label,onCopied,onCopyError,showLabel,text,title,stopPropagation}) {
  const [status,set]=React.useState('idle'),timer=React.useRef(0)
  React.useEffect(()=>()=>clock.clearTimeout(timer.current),[])
  const done=next=>{
    set(next)
    clock.clearTimeout(timer.current)
    timer.current=clock.setTimeout(()=>set('idle'),1500)
  }
  const copy=async e=>{
    if(stopPropagation) e?.stopPropagation()
    try {
      const value=typeof text==='function'?await text():text
      if(!value) return
      if(!await CopyButton.write(String(value))) throw Error(errorMessage??words().copyFailed)
      done('copied')
      onCopied?.()
    } catch(error) {
      onCopyError?.(error)
      done('error')
    }
  }
  const w=words(),name=label??w.copy
  const icon=h(Icon,{name:{copied:'Check',error:'X'}[status]??'Copy',size:14})
  const shown=(showLabel??!['icon','tool-row'].includes(appearance))&&({copied:w.copied,error:w.failed}[status]??children??name)
  return h('Button',{variant:buttonVariant,size:buttonSize??(shown?'sm':'icon'),className,disabled,title:title??name,'aria-label':name,onClick:copy},icon,shown)
}

// Choices that share a value through the plugin's own wrappers.
function choices() {
  const scope=React.createContext({})
  function Group({value,defaultValue,onValueChange,children,as,...rest}) {
    const [local,set]=React.useState(defaultValue)
    const current=value??local,select=v=>{set(v);onValueChange?.(v)}
    return h(scope.Provider,{value:{current,select,...rest}},as?h(as,{...rest,value:current??'',onChange:e=>select(e.target.value)},children):h('div',rest,children))
  }
  return {scope,Group}
}
const select=choices(),tabs=choices()
const fold=Tag=>({children,className,...rest})=>h(Tag,{className,...rest},children)
const Slot=({children})=>children??null

// A popup belongs to the element that opens it. The window hangs it there.
const pop=React.createContext({change() {}})
const popup=kind=>function Popup({open,defaultOpen,onOpenChange,children}) {
  const [local,set]=React.useState(defaultOpen??false)
  const change=v=>{set(v);onOpenChange?.(v)}
  const body=h(pop.Provider,{value:{open:open??local,change}},children)
  return kind==='dialog'?body:h('anchor',null,body)
}
function Trigger({asChild,children,...rest}) {
  const {open,change}=React.useContext(pop)
  const toggle=e=>{if(!e?.defaultPrevented) change(!open)}
  const only=asChild&&React.isValidElement(children)
  if(!only) return h('button',{...rest,'aria-expanded':!!open,onClick:e=>{rest.onClick?.(e);toggle(e)}},children)
  return React.cloneElement(children,{...rest,'aria-expanded':!!open,onClick:e=>{rest.onClick?.(e);children.props.onClick?.(e);toggle(e)}})
}
const content=(kind,look)=>function Content({children,className,style,title,'aria-label':label,onInteractOutside,onEscapeKeyDown}) {
  const {open,change}=React.useContext(pop)
  const leave=()=>change(false)
  return open?h('popover',{kind,title:label??title,className:cn(look,className),style,onDismiss:leave},children):null
}
function Item({children,className,disabled,variant,onSelect,onClick,...rest}) {
  const {change}=React.useContext(pop)
  const run=e=>{
    onClick?.(e)
    onSelect?.(e)
    if(!e.defaultPrevented) change(false)
  }
  return h('button',{...rest,disabled,role:'menuitem',onClick:run,
    className:cn('flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left text-xs hover:bg-(--chrome-action-hover)',variant==='destructive'&&'text-destructive',disabled&&'opacity-50',className)},children)
}
function CheckItem({checked,onCheckedChange,children,...rest}) {
  return h(Item,{...rest,onSelect:e=>{rest.onSelect?.(e);onCheckedChange?.(!checked)}},h(Icon,{name:checked?'Check':'Blank',size:14}),children)
}
function ContextTrigger({asChild,children,...rest}) {
  const {change}=React.useContext(pop)
  const open=e=>{e.preventDefault();change(true)}
  if(asChild&&React.isValidElement(children)) return React.cloneElement(children,{...rest,onContextMenu:open})
  return h('div',{...rest,onContextMenu:open},children)
}
const MenuLine=()=>h('div',{className:'my-1 h-px bg-(--ui-stroke-tertiary)'})
const MENU='flex min-w-40 flex-col p-1'
function ConfirmDialog({open,onClose,onConfirm,title,description,children,confirmLabel,busyLabel,cancelLabel,destructive,dismissOnConfirm,secondaryAction}) {
  const [busy,setBusy]=React.useState(false),[error,setError]=React.useState(null)
  React.useEffect(()=>{if(open) {setBusy(false);setError(null)}},[open])
  if(!open) return null
  const w=words()
  const confirm=async()=>{
    if(busy) return
    setBusy(true)
    setError(null)
    try {
      const work=onConfirm()
      if(dismissOnConfirm) onClose()
      await work
      if(!dismissOnConfirm) onClose()
    } catch(e) {setError(e?.message??describe(e))} finally {setBusy(false)}
  }
  return h('popover',{kind:'dialog',title:typeof title==='string'?title:undefined,onDismiss:()=>{if(!busy) onClose()},className:'flex flex-col gap-3'},
    h('h2',{className:'text-base font-semibold'},title),description&&h('p',{className:'text-sm text-muted-foreground'},description),children,
    error&&h('p',{className:'text-xs text-destructive'},error),
    h('div',{className:'flex flex-wrap justify-end gap-2'},
      h('Button',{variant:'ghost',disabled:busy,onClick:()=>onClose()},cancelLabel??w.cancel),
      secondaryAction&&h('Button',{variant:'secondary',disabled:busy,onClick:()=>{secondaryAction.onClick();onClose()}},secondaryAction.label),
      h('Button',{variant:destructive?'destructive':'default',disabled:busy,onClick:confirm},busy?busyLabel??w.working:confirmLabel??w.confirm)))
}
function Switch({checked,defaultChecked,onCheckedChange,onChange,children,...rest}) {
  const [local,set]=React.useState(defaultChecked??false)
  const selected=checked??local
  return h('switch',{...rest,selected,onClick:()=>{set(!selected);(onCheckedChange??onChange)?.(!selected)}},children)
}
function Checkbox({checked,defaultChecked,onCheckedChange,...rest}) {
  const [local,set]=React.useState(defaultChecked??false)
  return h('input',{...rest,type:'checkbox',checked:(checked??local)===true,onChange:e=>{set(e.target.checked);onCheckedChange?.(e.target.checked)}})
}
const ListRow=({title,description,hint,action,below,wide,className,id})=>h('div',{id,className:cn('flex flex-wrap items-center justify-between gap-3 py-3',className)},
  h('div',{className:'min-w-0 flex-1'},h('div',{className:'text-sm font-medium text-foreground'},title),description&&h('div',{className:'mt-1 text-xs text-(--ui-text-tertiary)'},description),
    hint&&h('div',{className:'mt-1 font-mono text-xs text-muted-foreground'},hint),below),
  action&&h('div',{className:cn('flex items-center gap-2',wide?'w-full':'shrink-0')},action))
const Tip=({label,children,disabled})=>!disabled&&typeof label==='string'&&React.isValidElement(children)&&children.props.title===undefined?React.cloneElement(children,{title:label}):children

// Panels of the management pages
const PanelHeader=({title,subtitle,meta,actions})=>h('header',{className:'mb-3 flex shrink-0 items-start justify-between gap-3'},
  h('div',{className:'min-w-0'},h('h2',{className:'text-sm font-semibold text-foreground'},title),subtitle&&h('p',{className:'truncate text-xs text-muted-foreground/80'},subtitle)),meta,
  actions&&h('div',{className:'flex shrink-0 items-center gap-1.5'},actions))
const PanelList=({children,className,onSearchChange,searchPlaceholder,searchLabel,searchValue})=>h('div',{className:cn('flex w-full shrink-0 flex-col',className)},
  onSearchChange&&h('SearchField',{onChange:onSearchChange,placeholder:searchPlaceholder??'','aria-label':searchLabel,value:searchValue??''}),h('div',{className:'flex min-h-0 flex-1 flex-col'},children))
function PanelRowMenu({items,label}) {
  if(!items?.length) return null
  return h(sdkMenu,{},h(Trigger,{asChild:true},h('Button',{variant:'ghost',size:'icon','aria-label':label??words().actions},h(Icon,{name:'Ellipsis',size:14}))),
    h(MenuContent,{},items.map(item=>h(Item,{key:item.label,disabled:item.disabled,variant:item.tone==='danger'?'destructive':undefined,onSelect:item.onSelect},item.icon&&h(Icon,{name:item.icon,size:14}),item.label))))
}
const PanelListRow=({active,dotClassName,icon,lead,menu,menuItems,menuLabel,meta,onSelect,title})=>h('div',{className:cn('flex h-7 w-full items-center rounded-md text-[0.78rem] hover:bg-(--ui-row-hover-background)',active?'bg-(--ui-row-active-background) text-foreground':'text-(--ui-text-secondary)')},
  h('button',{className:'flex h-full min-w-0 flex-1 items-center gap-2 pl-2 pr-1 text-left',onClick:onSelect},
    lead??(dotClassName?h('span',{className:cn('size-1.5 shrink-0 rounded-full',dotClassName)}):icon&&h(Icon,{name:icon,size:14})),h('span',{className:'min-w-0 flex-1 truncate font-medium'},title)),
  meta&&h('span',{className:'shrink-0 pr-2 text-[0.62rem] text-(--ui-text-quaternary)'},meta),menuItems?h(PanelRowMenu,{items:menuItems,label:menuLabel}):menu)
const PanelMeta=({className,rows})=>h('dl',{className:cn('grid grid-cols-[5rem_1fr] gap-x-2 gap-y-1 text-[0.7rem]',className)},
  rows.flatMap((row,i)=>[h('dt',{key:'k'+i,className:'truncate text-muted-foreground'},row.label),h('dd',{key:'v'+i,className:'min-w-0'},row.value)]))
const sdkMenu=popup('menu'),MenuContent=content('menu',MENU)

const pass=Slot
export const components={
  Badge,StatusDot,Icon,Button:'Button',Codicon:p=>h(Icon,p),PixelIcon:p=>h(Icon,p),Input:'input',Textarea:'textarea',
  SearchField:({containerClassName,inputClassName,hints,loading,onClear,inputRef,trailingAction,leadingContent,variant,escapeClears,...p})=>h('div',{className:cn('flex items-center gap-1',containerClassName)},leadingContent,h('SearchField',{...p,ref:inputRef}),loading&&h('spinner'),trailingAction),
  RowButton:({className,...p})=>h('button',{...p,className:cn('text-left',className)}),
  ErrorState:({title,description,children,icon,className})=>h(CenterText,{icon:icon??h(Icon,{name:'CircleAlert',size:24,className:'text-destructive'}),title,description,below:children,className}),
  EmptyState:({title,description,action,className,children})=>h(CenterText,{title,description,below:action??children,className}),
  Skeleton:({className,...p})=>h('div',{...p,className:cn('rounded-md bg-accent',className)}),
  Loader:({label,className})=>h('spinner',{'aria-label':label??words().loading,size:24,className}),
  GlyphSpinner:({className,'aria-label':label})=>h('spinner',{className,'aria-label':label??words().loading}),
  DisclosureCaret:({open,size='0.75rem',className,style})=>h(Icon,{name:open?'ChevronDown':'ChevronRight',size,className:cn('shrink-0',className),style}),
  Checkbox,Switch,CopyButton,ConfirmDialog,Kbd,Tip,ListRow,
  KbdGroup:({keys,className,size,variant,...p})=>h('span',{...p,'aria-label':keys.join(' '),className:cn('inline-flex shrink-0 items-center gap-1',className)},keys.map((key,i)=>h(Kbd,{key:key+i,size,variant},key))),
  ToggleRow:({checked,label,info,disabled,onChange,...p})=>h(ListRow,{...p,title:info?h('span',{className:'inline-flex items-center gap-1.5'},label,info):label,action:h(Switch,{checked,disabled,'aria-label':label,onCheckedChange:onChange})}),
  SegmentedControl:({options,value,onChange,disabled,className})=>h('div',{className:cn('inline-flex w-fit max-w-full flex-wrap gap-0.5 rounded-[5px] bg-(--ui-bg-tertiary) p-0.5',disabled&&'opacity-50',className)},
    options.map(({id,label,icon})=>h('button',{key:id,disabled,'aria-pressed':id===value,onClick:()=>onChange(id),
      className:cn('flex items-center justify-center gap-1 rounded-[3px] px-2.5 py-0.5 text-[0.6875rem] font-medium',id===value?'bg-background text-foreground':'text-muted-foreground hover:text-foreground')},icon&&h(icon,{size:12}),label))),
  ColorSwatches:({swatches,value,onChange,clearLabel,swatchLabel})=>h('div',{className:'flex flex-col gap-2'},
    h('div',{className:'flex flex-wrap gap-1.5'},swatches.map(color=>h('button',{key:color,'aria-label':swatchLabel?.(color)??color,'aria-pressed':color===value,onClick:()=>onChange(color),
      className:cn('size-5 rounded-full border-2',color===value?'border-foreground':'border-transparent'),style:{backgroundColor:color}}))),
    h('Button',{variant:'ghost',size:'sm',onClick:()=>onChange(null)},clearLabel)),
  Separator:({orientation,className})=>h('div',{className:cn('shrink-0 bg-border',orientation==='vertical'?'h-full w-px':'h-px w-full',className)}),
  ScrollArea:({className,...p})=>h('div',{...p,className:cn('overflow-y-auto',className)}),FadeScroll:({className,...p})=>h('div',{...p,className:cn('overflow-y-auto',className)}),
  LogView:({className,children,text,...p})=>h('pre',{...p,className:cn('overflow-auto rounded bg-foreground/5 p-2.5 font-mono text-[0.68rem] whitespace-pre-wrap',className)},text??children),
  MessageTextContent:({text})=>h('markdown',{text:String(text??'')}),Streamdown:({children})=>h('markdown',{text:String(children??'')}),
  DecodeText:({text,children,className})=>h('span',{className},text??children),
  Tooltip:pass,TooltipProvider:pass,TooltipTrigger:pass,TooltipContent:()=>null,
  Select:p=>h(select.Group,{...p,as:'select'}),SelectTrigger:fold('trigger'),SelectValue:({placeholder})=>h('placeholder',{text:placeholder}),
  SelectContent:pass,SelectGroup:pass,SelectLabel:()=>null,SelectItem:({value,disabled,children})=>h('option',{value,disabled},children),
  Tabs:tabs.Group,TabsList:({className,...p})=>h('div',{...p,className:cn('inline-flex w-fit max-w-full flex-wrap items-center rounded-lg bg-muted p-1 text-muted-foreground',className)}),
  TabsTrigger({value,className,children,disabled}) {
    const group=React.useContext(tabs.scope),on=group.current===value
    return h('button',{disabled,role:'tab','aria-selected':on,onClick:()=>group.select(value),className:cn('inline-flex h-7 items-center justify-center gap-1.5 rounded-md px-3 text-sm font-medium whitespace-nowrap',on&&'bg-background text-foreground',className)},children)
  },
  TabsContent({value,children,...p}) {return React.useContext(tabs.scope).current===value?h('div',p,children):null},
  Popover:popup('popover'),PopoverTrigger:Trigger,PopoverContent:content('popover','flex w-72 flex-col p-3'),
  Dialog:popup('dialog'),DialogTrigger:Trigger,DialogContent:content('dialog','flex flex-col gap-3'),
  DialogHeader:({className,...p})=>h('div',{...p,className:cn('flex flex-col gap-1',className)}),DialogFooter:({className,...p})=>h('div',{...p,className:cn('flex flex-wrap justify-end gap-2',className)}),
  DialogTitle:({className,children})=>h('h2',{className:cn('text-base font-semibold',className)},children),DialogDescription:({className,children})=>h('p',{className:cn('text-sm text-muted-foreground',className)},children),
  DropdownMenu:sdkMenu,DropdownMenuTrigger:Trigger,DropdownMenuContent:MenuContent,DropdownMenuItem:Item,DropdownMenuSeparator:MenuLine,
  ContextMenu:popup('menu'),ContextMenuTrigger:ContextTrigger,ContextMenuContent:MenuContent,ContextMenuItem:Item,ContextMenuCheckboxItem:CheckItem,ContextMenuSeparator:MenuLine,
  ContextMenuSub:({children})=>h('div',{className:'flex flex-col'},children),ContextMenuSubTrigger:({children})=>h('div',{className:'px-2 py-1 text-xs text-muted-foreground'},children),ContextMenuSubContent:({children})=>h('div',{className:'flex flex-col pl-3'},children),
  Panel:({children,className})=>h('div',{className:cn('flex h-full min-h-0 flex-col',className)},children),PanelHeader,PanelList,PanelListRow,PanelRowMenu,PanelMeta,
  PanelBody:({children,className})=>h('div',{className:cn('flex min-h-0 flex-1 flex-col gap-4',className)},children),
  PanelDetail:({children,className})=>h('div',{className:cn('flex min-h-0 flex-1 flex-col gap-4 pb-6',className)},children),
  PanelEmpty:({icon,title,description,action})=>h(CenterText,{icon:h(Icon,{name:icon??'Inbox',size:20,className:'text-muted-foreground'}),title,description,below:action}),
  PanelSectionLabel:({children,className})=>h('div',{className:cn('text-[0.65rem] font-medium uppercase text-muted-foreground',className)},children),
  PanelBlock:({children,className})=>h('pre',{className:cn('max-h-48 overflow-auto rounded bg-foreground/5 p-2.5 text-[0.68rem] whitespace-pre-wrap',className)},children),
  PanelPill:({children,className,tone})=>h('span',{className:cn('inline-flex w-fit items-center rounded-full px-2 py-0.5 text-[0.65rem]',PILL[tone]??'bg-muted text-muted-foreground',className)},children),
  PanelAction:({children,label,...p})=>h('Button',{variant:'secondary',size:'sm',...p},label,children),PanelAddButton:({children,label,...p})=>h('Button',{variant:'secondary',size:'sm',...p},h(Icon,{name:'Plus',size:14}),label,children),
  SessionStatusDot:p=>h(StatusDot,{tone:p.tone??(p.busy||p.working?'good':'muted')}),SidebarRowLead:({children,className})=>h('span',{className:cn('grid size-4 shrink-0 place-items-center',className)},children)
}
export {CopyButton}

// A view that throws shows a short note in its place. The others go on.
export class Guard extends React.Component {
  state={error:null}
  static getDerivedStateFromError(error) {return {error}}
  componentDidCatch(error) {report(error)}
  render() {
    if(this.state.error===null) return this.props.children
    return h('fault',{title:describe(this.state.error),onClick:()=>this.setState({error:null})})
  }
}

// Words of the app by their place in its language file. Only the common ones are known.
function dictionary(path) {
  const last=path.split('.').at(-1)
  return new Proxy(function() {return last},{
    get(_,key) {
      if(key===Symbol.toPrimitive||key==='toString'||key==='valueOf') return ()=>last
      if(typeof key!=='string') return undefined
      return path==='.common'&&Object.hasOwn(view.words,key)?view.words[key]:dictionary(path+'.'+key)
    }
  })
}
export const translations=()=>dictionary('')
export function unavailable(name) {
  if(/^[A-Z0-9_]+$/.test(name)) return absent(name)
  if(/^[a-z$]/.test(name)) return missing(name)
  return ()=>{
    missing(name)
    return h('unavailable',{title:name})
  }
}
