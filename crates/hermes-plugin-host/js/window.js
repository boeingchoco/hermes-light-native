// The names a plugin expects around it. What does harm nobody gets an honest answer. What cannot work is
// undefined, so a plugin that asks first finds its other way, and the question is noted on its row.
import {attempt,deny,missing,report} from './report'
import {clock} from './clock'
import {Element,Event,IntersectionObserver,MutationObserver,ResizeObserver,Target,page,touch} from './dom'
import {URL,URLSearchParams} from './url'
import {asks} from './sheet'
import {installIntl} from './intl'
import {view} from './view'

const DEAF=/^(key|(pointer|mouse)(move|over|out|enter|leave|cancel|wheel)|touch|drag|wheel|paste|copy|cut|drop|storage|message|hashchange|popstate|selectionchange)/
const ABSENT=['fetch','WebSocket','XMLHttpRequest','EventSource','indexedDB','caches','Worker','SharedWorker','AudioContext',
  'webkitAudioContext','Image','MediaRecorder','OffscreenCanvas','WebGLRenderingContext','WebGL2RenderingContext','FileReader',
  'DOMParser','EyeDropper','speechSynthesis','Notification','RTCPeerConnection','visualViewport','hermesDesktop','ClipboardItem']

const utf8=text=>{
  const out=[]
  for(const c of String(text)) {
    const n=c.codePointAt(0)
    if(n<128) out.push(n)
    else if(n<2048) out.push(192|n>>6,128|n&63)
    else if(n<65536) out.push(224|n>>12,128|n>>6&63,128|n&63)
    else out.push(240|n>>18,128|n>>12&63,128|n>>6&63,128|n&63)
  }
  return Uint8Array.from(out)
}
export function weight(text) {
  let n=0
  for(let i=0;i<text.length;i++) {
    const c=text.charCodeAt(i)
    n+=c<128?1:c<2048||c>=0xd800&&c<0xe000?2:3
  }
  return n
}
const bytes=data=>data instanceof ArrayBuffer?new Uint8Array(data):new Uint8Array(data.buffer,data.byteOffset,data.byteLength)
class TextEncoder {
  encode(text='') {return utf8(text)}
}
class TextDecoder {
  decode(data) {
    if(!data) return ''
    const b=bytes(data)
    let out=''
    for(let i=0;i<b.length;) {
      const c=b[i++],more=c<128?0:c>=194&&c<224?1:c>=224&&c<240?2:c>=240&&c<245?3:-1
      let n=more<0?0xfffd:more?c&(63>>more):c
      for(let k=0;k<more;k++) {
        if((b[i]&192)!==128) {n=0xfffd;break}
        n=n<<6|b[i++]&63
      }
      out+=String.fromCodePoint(n>0x10ffff?0xfffd:n)
    }
    return out.replace(/^\ufeff/,'')
  }
}
// There is one window and one process per plugin, so only its own other channels can hear.
const channels=new Set()
class Channel extends Target {
  constructor(name) {
    super()
    this.name=String(name)
    channels.add(this)
  }
  close() {channels.delete(this)}
  postMessage(value) {
    if(!channels.has(this)) throw Error('the channel is closed')
    const data=structuredClone(value)
    for(const other of channels) if(other!==this&&other.name===this.name) clock.setTimeout(()=>{
      if(channels.has(other)) other.dispatchEvent(new Event('message',{data}))
    },0)
  }
}
const ALPHABET='ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/'
function btoa(text) {
  let out=''
  for(let i=0;i<text.length;i+=3) {
    const [a,b,c]=[0,1,2].map(k=>text.charCodeAt(i+k))
    if(a>255||b>255||c>255) throw RangeError('btoa')
    out+=ALPHABET[a>>2]+ALPHABET[(a&3)<<4|b>>4]+(i+1<text.length?ALPHABET[(b&15)<<2|c>>6]:'=')+(i+2<text.length?ALPHABET[c&63]:'=')
  }
  return out
}
function atob(text) {
  let out='',n=0,bits=0
  for(const c of String(text).replace(/[\s=]/g,'')) {
    const v=ALPHABET.indexOf(c)
    if(v<0) throw RangeError('atob')
    n=n<<6|v
    if((bits+=6)>=8) out+=String.fromCharCode(n>>(bits-=8)&255)
  }
  return out
}
function structuredClone(value,seen=new Map()) {
  if(typeof value==='function'||typeof value==='symbol') throw TypeError('structuredClone')
  if(typeof value!=='object'||value===null) return value
  if(seen.has(value)) return seen.get(value)
  if(value instanceof Date) return new Date(value)
  if(value instanceof ArrayBuffer) return value.slice(0)
  if(ArrayBuffer.isView(value)) return value.slice?.()??value
  const out=Array.isArray(value)?[]:value instanceof Map?new Map():value instanceof Set?new Set():{}
  seen.set(value,out)
  const copy=v=>structuredClone(v,seen)
  if(out instanceof Map) for(const [k,v] of value) out.set(copy(k),copy(v))
  else if(out instanceof Set) for(const v of value) out.add(copy(v))
  else for(const k of Object.keys(value)) out[k]=copy(value[k])
  return out
}
class Blob {
  constructor(parts=[],options) {
    this.data=[...parts].map(p=>p instanceof Blob?p.data:typeof p==='string'?p:new TextDecoder().decode(p)).join('')
    this.type=options?.type??''
  }
  get size() {return weight(this.data)}
  text() {return Promise.resolve(this.data)}
  arrayBuffer() {return Promise.resolve(utf8(this.data).buffer)}
}
class AbortSignal extends Target {
  aborted=false
  reason=undefined
  throwIfAborted() {if(this.aborted) throw this.reason}
  static timeout(ms) {
    const c=new AbortController()
    clock.setTimeout(()=>c.abort(),ms)
    return c.signal
  }
}
class AbortController {
  signal=new AbortSignal()
  abort(reason) {
    if(this.signal.aborted) return
    this.signal.aborted=true
    this.signal.reason=reason??Object.assign(Error('aborted'),{name:'AbortError'})
    this.signal.dispatchEvent(new Event('abort'))
  }
}
// Text pairs, kept beside the plugin's own store or only while it runs.
class Storage {
  #read
  #write
  constructor(read,write) {this.#read=read;this.#write=write}
  get length() {return Object.keys(this.#read()).length}
  key(i) {return Object.keys(this.#read())[i]??null}
  getItem(key) {const all=this.#read();return Object.hasOwn(all,key)?all[key]:null}
  setItem(key,value) {this.#write({...this.#read(),[key]:String(value)})}
  removeItem(key) {const {[key]:_,...rest}=this.#read();this.#write(rest)}
  clear() {this.#write({})}
}

const queries=new Set()
function matchMedia(media) {
  const list=new Target()
  list.media=media
  list.last=asks(media)
  Object.defineProperty(list,'matches',{get:()=>asks(media)})
  list.addListener=fn=>list.addEventListener('change',fn)
  list.removeListener=fn=>list.removeEventListener('change',fn)
  if(queries.size<128) queries.add(list)
  return list
}
let last
/// The window has another size or other colours now.
export function viewChanged() {
  page.html.own={lang:view.language,className:view.dark?'dark':'light','data-theme':view.theme,'data-mode':view.dark?'dark':'light'}
  if(last&&last!==view.width+'x'+view.height) globalThis.dispatchEvent(new Event('resize'))
  last=view.width+'x'+view.height
  for(const list of queries) {
    const matches=asks(list.media)
    if(matches!==list.last) {
      list.last=matches
      list.dispatchEvent(new Event('change',{matches,media:list.media}))
    }
  }
  touch()
}

export function installWindow({api,storage,save,navigate}) {
  const random=globalThis.hostRandom,digest=globalThis.hostDigest
  delete globalThis.hostRandom
  delete globalThis.hostDigest
  const uuid=()=>{
    const b=random(16)
    b[6]=b[6]&15|64
    b[8]=b[8]&63|128
    return b.map((v,i)=>([4,6,8,10].includes(i)?'-':'')+v.toString(16).padStart(2,'0')).join('')
  }
  const crypto={
    randomUUID:uuid,
    getRandomValues(list) {
      if(list.byteLength>65536) throw RangeError('getRandomValues')
      const b=bytes(list),step=4096
      for(let i=0;i<b.length;i+=step) b.set(random(Math.min(step,b.length-i)),i)
      return list
    },
    subtle:new Proxy({
      async digest(kind,data) {
        if((kind?.name??kind)!=='SHA-256') return deny('crypto.subtle.digest('+(kind?.name??kind)+')')
        return Uint8Array.from(digest([...bytes(data)])).buffer
      }
    },{get:(o,key)=>o[key]??(typeof key==='string'&&key!=='then'?async()=>deny('crypto.subtle.'+key):undefined)})
  }
  const clipboard={
    async writeText(text) {if(!await api.os.writeClipboard(String(text))) throw Error('clipboard')},
    async readText() {return deny('clipboard.readText')},
    async read() {return deny('clipboard.read')},
    async write() {return deny('clipboard.write')}
  }
  const navigator={
    userAgent:'HermesLightNative',appVersion:'',vendor:'',onLine:true,maxTouchPoints:0,hardwareConcurrency:4,cookieEnabled:false,clipboard,
    get language() {return view.language==='ko'?'ko-KR':'en-US'},
    get languages() {return [this.language]},
    get platform() {return view.platform}
  }
  for(const name of ['mediaDevices','permissions','serviceWorker','share','sendBeacon','gpu','userAgentData']) {
    Object.defineProperty(navigator,name,{get:()=>{missing('navigator.'+name)},enumerable:false})
  }
  let hash=''
  const location={
    protocol:'app:',host:'',hostname:'',port:'',origin:'app://plugin',pathname:'/',search:'',
    get href() {return 'app://plugin/'+hash},set href(v) {missing('location.href')},
    get hash() {return hash},
    // The desktop app keeps its page behind the #. Only the plugin's own pages can be opened this way.
    set hash(v) {
      try {navigate(String(v).replace(/^#/,''))} catch(e) {report(e)}
    },
    assign() {missing('location.assign')},replace() {missing('location.replace')},reload() {missing('location.reload')},
    toString() {return this.href}
  }
  const history={length:1,state:null,back() {missing('history.back')},forward() {},go() {},pushState() {missing('history.pushState')},replaceState() {}}
  const selection={rangeCount:0,isCollapsed:true,type:'None',anchorNode:null,focusNode:null,toString:()=>'',removeAllRanges() {},addRange() {},empty() {},getRangeAt:()=>null}

  const listen=(target,where)=>{
    const add=target.addEventListener.bind(target)
    target.addEventListener=(type,fn,options)=>{
      if(DEAF.test(type)) missing(where+'.'+type)
      add(type,fn,options)
    }
  }
  const document=new Target()
  listen(document,'document')
  Object.assign(document,{
    nodeType:9,readyState:'complete',title:'',cookie:'',hidden:false,visibilityState:'visible',documentElement:page.html,head:page.head,body:page.body,
    scrollingElement:page.html,fonts:{ready:Promise.resolve(),check:()=>true,add() {missing('document.fonts')}},styleSheets:[],adoptedStyleSheets:[],
    hasFocus:()=>true,
    createElement(tag) {return new Element(String(tag).toLowerCase())},
    createElementNS(_,tag) {return new Element(String(tag).toLowerCase())},
    createTextNode(text) {return new Element('#',{text})},
    createDocumentFragment() {return new Element('fragment')},
    createRange:()=>deny('document.createRange'),
    getElementById(id) {
      const find=n=>n.id===id?n:n.elements.reduce((hit,c)=>hit??find(c),null)
      return find(page.html)??find(page.root)
    },
    querySelector(text) {return page.html.querySelector(text)??page.root.querySelector(text)},
    querySelectorAll(text) {return [...page.html.querySelectorAll(text),...page.root.querySelectorAll(text)]},
    getElementsByClassName(name) {return page.root.getElementsByClassName(name)},
    getElementsByTagName(name) {return page.root.getElementsByTagName(name)},
    elementFromPoint:()=>null,elementsFromPoint:()=>[],getSelection:()=>selection,
    execCommand(name) {missing('document.execCommand('+name+')');return false}
  })
  document.defaultView=globalThis
  Object.defineProperty(document,'activeElement',{get:()=>page.focus?.isConnected?page.focus:page.body})

  const events=new Target()
  listen(events,'window')
  const session={}
  let kept=session
  const values={
    window:globalThis,self:globalThis,top:globalThis,parent:globalThis,document,navigator,location,history,crypto,matchMedia,
    addEventListener:events.addEventListener,removeEventListener:events.removeEventListener.bind(events),dispatchEvent:events.dispatchEvent.bind(events),
    localStorage:new Storage(()=>storage()['window.localStorage']??{},all=>save('window.localStorage',all)),
    sessionStorage:new Storage(()=>kept,all=>{kept=all}),
    ...clock,Event,CustomEvent:Event,KeyboardEvent:Event,MouseEvent:Event,PointerEvent:Event,InputEvent:Event,FocusEvent:Event,ErrorEvent:Event,EventTarget:Target,
    Node:Element,Element,HTMLElement:Element,SVGElement:Element,HTMLInputElement:Element,HTMLTextAreaElement:Element,HTMLButtonElement:Element,HTMLStyleElement:Element,
    ResizeObserver,IntersectionObserver,MutationObserver,
    URL,URLSearchParams,TextEncoder,TextDecoder,Blob,btoa,atob,structuredClone:v=>structuredClone(v),AbortController,AbortSignal,
    getComputedStyle:n=>new Proxy({},{get:(_,key)=>{
      const read=name=>view.colors[name]??n?.css?.[name]??n?.props?.style?.[name]??''
      return key==='getPropertyValue'?read:typeof key==='string'?read(key):undefined
    }}),
    getSelection:()=>selection,scrollTo() {},scrollBy() {},focus() {},blur() {},print() {missing('print')},
    open(url) {if(url) attempt(api.os.openExternal,String(url));return null},
    alert(text) {api.os.notify(String(text))},
    // The window can only ask later, and a question nobody saw counts as no.
    confirm() {missing('confirm');return false},prompt() {missing('prompt');return null},
    screenX:0,screenY:0,scrollX:0,scrollY:0,pageXOffset:0,pageYOffset:0,closed:false,isSecureContext:true,
    CSS:{escape:text=>String(text).replace(/([^\w-])/g,'\\$1'),supports:()=>false},
    console:{log() {},error() {},warn() {},info() {},debug() {},trace() {},group() {},groupEnd() {},table() {},time() {},timeEnd() {},assert() {}},
    BroadcastChannel:Channel,
    // An element that refuses to play, like that of a browser which does not know the format.
    Audio:function Audio(src) {return Object.assign(new Element('audio'),src==null?{}:{src:String(src)})}
  }
  for(const [name,value] of Object.entries(values)) Object.defineProperty(globalThis,name,{value,writable:true,configurable:true,enumerable:false})
  const live={
    innerWidth:()=>view.width,innerHeight:()=>view.height,outerWidth:()=>view.width,outerHeight:()=>view.height,devicePixelRatio:()=>view.scale,
    screen:()=>({width:view.width,height:view.height,availWidth:view.width,availHeight:view.height,colorDepth:24})
  }
  for(const [name,get] of Object.entries(live)) Object.defineProperty(globalThis,name,{get,set() {},configurable:true})
  for(const name of ABSENT) Object.defineProperty(globalThis,name,{get() {missing(name)},set(value) {
    Object.defineProperty(globalThis,name,{value,writable:true,configurable:true})
  },configurable:true})
  installIntl()
  viewChanged()
  return {uuid}
}
