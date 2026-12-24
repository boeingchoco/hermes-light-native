// The nodes that React makes for the window, with as much of an element's manners as can be kept honestly:
// attributes, classes, listeners, a measured box. There is no document behind them, only the plugin's own tree.
import {attempt,missing} from './report'
import {clock} from './clock'
import {install,matches,parseSelector,uninstall} from './sheet'
import {view} from './view'

export const page={dirty:false,focus:null,asked:0}
export const touch=()=>{page.dirty=true}
let serial=0

export class Event {
  constructor(type,init) {
    Object.assign(this,{bubbles:false,cancelable:false,defaultPrevented:false,stopped:false,timeStamp:Date.now()},init)
    this.type=type
    this.nativeEvent??=this
  }
  preventDefault() {this.defaultPrevented=true}
  stopPropagation() {this.stopped=true}
  stopImmediatePropagation() {this.stopped=this.ended=true}
  isDefaultPrevented() {return this.defaultPrevented}
  isPropagationStopped() {return this.stopped}
  persist() {}
  composedPath() {
    const out=[]
    for(let n=this.target;n;n=n.parent) out.push(n)
    return out
  }
}
export class Target {
  #lists=new Map()
  addEventListener(type,fn,options) {
    if(typeof fn!=='function'&&typeof fn?.handleEvent!=='function') return
    const list=this.#lists.get(type)??[]
    this.#lists.set(type,list)
    if(!list.some(l=>l.fn===fn)) list.push({fn,once:options?.once})
    options?.signal?.addEventListener('abort',()=>this.removeEventListener(type,fn))
  }
  hears(type) {return !!this.#lists.get(type)?.length}
  removeEventListener(type,fn) {
    const list=this.#lists.get(type)
    if(list) this.#lists.set(type,list.filter(l=>l.fn!==fn))
  }
  dispatchEvent(event) {
    event.target??=this
    event.currentTarget=this
    for(const l of this.#lists.get(event.type)??[]) {
      if(l.once) this.removeEventListener(event.type,l.fn)
      attempt(typeof l.fn==='function'?l.fn.bind(this):e=>l.fn.handleEvent(e),event)
      if(event.ended) break
    }
    attempt(this['on'+event.type]?.bind(this),event)
    return !event.defaultPrevented
  }
}

const dashed=key=>key.replace(/[A-Z]/g,c=>'-'+c.toLowerCase())
const PROPS={class:'className',for:'htmlFor',tabindex:'tabIndex',readonly:'readOnly'}
const size=v=>typeof v==='number'?v:/^[\d.]+px$/.test(v)?parseFloat(v):undefined

let wishes=0
export class Element extends Target {
  addEventListener(...args) {
    super.addEventListener(...args)
    touch()
  }
  constructor(tag,props) {
    super()
    this.key=++serial
    this.tag=tag
    this.own=props??{}
    this.children=[]
    this.parent=null
    this.over=null
    this.css=null
    this.box=null
    this.measure=false
    this.scrollLeft=0
    this.scrolled=0
    this.wish=null
    this.reveal=0
    this.value=this.own.value??this.own.defaultValue??''
    this.checked=!!(this.own.checked??this.own.defaultChecked)
  }
  get props() {return this.over?{...this.own,...this.over}:this.own}
  update(props) {
    this.own=props
    if(props.value!=null) this.value=props.value
    if(props.checked!=null) this.checked=!!props.checked
  }

  get id() {return this.props.id??''}
  set id(v) {this.setAttribute('id',v)}
  get tagName() {return this.tag.toUpperCase()}
  get nodeName() {return this.tagName}
  get localName() {return this.tag}
  get nodeType() {return 1}
  get ownerDocument() {return globalThis.document}
  get parentElement() {return this.parent}
  get parentNode() {return this.parent}
  get isConnected() {
    let n=this
    while(n.parent) n=n.parent
    return n===page.root||n===page.html
  }
  get elements() {return this.children.filter(c=>c.tag!=='#'&&!c.hidden)}
  get childNodes() {return this.children}
  get childElementCount() {return this.elements.length}
  get firstElementChild() {return this.elements[0]??null}
  get lastElementChild() {return this.elements.at(-1)??null}
  get firstChild() {return this.children[0]??null}
  get lastChild() {return this.children.at(-1)??null}
  sibling(step) {
    const family=this.parent?.elements??[]
    return family[family.indexOf(this)+step]??null
  }
  get nextElementSibling() {return this.sibling(1)}
  get previousElementSibling() {return this.parent?.elements.indexOf(this)>0?this.sibling(-1):null}
  get textContent() {return this.tag==='#'?String(this.own.text):this.children.map(c=>c.textContent).join('')}
  set textContent(text) {this.replace(text)}
  get innerText() {return this.textContent}
  set innerText(text) {this.replace(text)}
  get innerHTML() {return this.textContent}
  set innerHTML(text) {this.replace(text)}
  replace(text) {
    if(this.tag==='style') {
      this.sheet=String(text)
      if(this.isConnected) install(this,this.sheet)
    } else if(text) missing('element.innerHTML')
  }

  // Attributes and classes that a plugin changes past React are laid over its properties.
  setAttribute(name,value) {
    const key=PROPS[name]??(/^(data|aria)-/.test(name)?name:name.replace(/-([a-z])/g,(_,c)=>c.toUpperCase()))
    this.over={...this.over,[key]:value}
    touch()
  }
  removeAttribute(name) {this.setAttribute(name,null)}
  toggleAttribute(name,on=this.getAttribute(name)===null) {this.setAttribute(name,on?'':null);return on}
  getAttribute(name) {
    const p=this.props,v=p[PROPS[name]??name]??p[name.replace(/-([a-z])/g,(_,c)=>c.toUpperCase())]
    if(v==null||typeof v==='function'||typeof v==='object') return null
    if(typeof v==='boolean') return /^(data|aria)-/.test(name)?String(v):v?'':null
    return String(v)
  }
  hasAttribute(name) {return this.getAttribute(name)!==null}
  get dataset() {
    return new Proxy({},{
      get:(_,key)=>typeof key==='string'?this.getAttribute('data-'+dashed(key))??undefined:undefined,
      set:(_,key,value)=>{this.setAttribute('data-'+dashed(key),String(value));return true},
      has:(_,key)=>this.hasAttribute('data-'+dashed(key)),
      deleteProperty:(_,key)=>{this.removeAttribute('data-'+dashed(key));return true}
    })
  }
  get className() {
    const v=this.props.className
    return typeof v==='string'?v:''
  }
  set className(v) {this.setAttribute('class',v)}
  get classes() {
    if(this.listed!==this.className) {
      this.listed=this.className
      this.names=new Set(this.listed.split(/\s+/).filter(Boolean))
    }
    return this.names
  }
  get classList() {
    const change=(list,on)=>{
      const set=new Set(this.classes)
      for(const name of list) if(on) set.add(name);else set.delete(name)
      this.className=[...set].join(' ')
    }
    return {
      contains:name=>this.classes.has(name),add:(...list)=>change(list,true),remove:(...list)=>change(list,false),
      toggle:(name,on=!this.classes.has(name))=>{change([name],on);return on},
      [Symbol.iterator]:()=>this.classes[Symbol.iterator](),get length() {return this.size},toString:()=>this.className
    }
  }
  get style() {
    const put=(name,value)=>{
      this.css={...this.css,[name.startsWith('--')?name:name.replace(/-([a-z])/g,(_,c)=>c.toUpperCase())]:value===''?null:value}
      touch()
    }
    const read=name=>this.css?.[name]??this.props.style?.[name]??''
    return new Proxy({setProperty:put,getPropertyValue:read,removeProperty:name=>put(name,'')},{
      get:(o,key)=>key in o?o[key]:typeof key==='string'?read(key):undefined,
      set:(_,key,value)=>{put(key,value);return true}
    })
  }

  // Asking for a box makes the window measure this element from its next picture on. Until then it is
  // what is known: a size of its own, or the room of what it stands in.
  getBoundingClientRect() {
    if(!this.measure&&this.isConnected&&this.tag!=='surface') {
      this.measure=true
      touch()
    }
    const b=this.box??this.guess()
    return {...b,left:b.x,top:b.y,right:b.x+b.width,bottom:b.y+b.height,toJSON() {return this}}
  }
  guess() {
    const style=this.props.style??{},outer=this.room()
    return {x:0,y:0,width:size(style.width)??outer.width,height:size(style.height)??0}
  }
  room() {
    for(let n=this;n;n=n.parent) if(n.box) return n.box
    return view
  }
  getClientRects() {return [this.getBoundingClientRect()]}
  get offsetWidth() {return Math.round(this.getBoundingClientRect().width)}
  get offsetHeight() {return Math.round(this.getBoundingClientRect().height)}
  get offsetLeft() {return 0}
  get offsetTop() {return 0}
  get clientWidth() {return this.offsetWidth}
  get clientHeight() {return this.offsetHeight}
  get scrollWidth() {return this.offsetWidth}
  get scrollHeight() {return Math.max(1,this.offsetHeight)}
  // The window scrolls. It hears where the plugin wants to be, and an end stays an end when more is added.
  get scrollTop() {return this.scrolled}
  set scrollTop(v) {
    v=Math.max(0,Number(v)||0)
    this.scrolled=v
    this.wish={n:++wishes,to:v>0&&v>=this.scrollHeight-this.offsetHeight-1?'end':v}
    touch()
  }

  contains(other) {
    for(let n=other;n;n=n.parent) if(n===this) return true
    return false
  }
  matches(text) {return parseList(text).some(s=>matches(this,s))}
  closest(text) {
    const list=parseList(text)
    for(let n=this;n;n=n.parent) if(list.some(s=>matches(n,s))) return n
    return null
  }
  querySelectorAll(text) {
    const list=parseList(text),out=[]
    const walk=n=>{
      for(const child of n.elements) {
        if(list.some(s=>matches(child,s))) out.push(child)
        walk(child)
      }
    }
    walk(this)
    return out
  }
  querySelector(text) {return this.querySelectorAll(text)[0]??null}
  getElementsByClassName(name) {return this.querySelectorAll('.'+name)}
  getElementsByTagName(name) {return this.querySelectorAll(name)}

  focus() {
    page.focus=this
    page.asked++
    touch()
  }
  blur() {if(page.focus===this) page.focus=null}
  select() {}
  setSelectionRange() {}
  setPointerCapture() {}
  releasePointerCapture() {}
  hasPointerCapture() {return false}
  scrollTo(a,b) {
    const top=typeof a==='object'?a?.top:b
    if(top!=null) this.scrollTop=top
  }
  scrollBy(a,b) {this.scrollTo(0,this.scrolled+((typeof a==='object'?a?.top:b)??0))}
  scrollIntoView() {
    this.reveal=++wishes
    touch()
  }
  animate() {return {cancel() {},finish() {},pause() {},play() {},finished:Promise.resolve(),onfinish:null,addEventListener() {}}}
  getAnimations() {return []}
  click() {
    if(this.props.type==='file') missing('input.file')
    else if(this.tag==='a'&&!this.isConnected) missing('a.download')
    else page.click?.(this)
  }
  submit() {this.requestSubmit()}
  requestSubmit() {page.submit?.(this)}
  reset() {}
  checkValidity() {return true}
  reportValidity() {return true}
  setCustomValidity() {}
  getContext() {missing('canvas');return null}
  play() {missing(this.tag);return Promise.reject(Error(this.tag+' is not available in this app'))}
  pause() {}
  load() {}
  canPlayType() {return ''}
  get paused() {return true}

  // Children outside of React exist only for the sheets in the head.
  append(...nodes) {
    for(const n of nodes) {
      if(!(n instanceof Element)) continue
      if(this!==page.head&&this!==page.html&&this!==page.body&&this.isConnected) {
        missing('element.append')
        continue
      }
      if(n.parent&&n.parent!==this) n.remove()
      n.parent=this
      if(!this.children.includes(n)) this.children.push(n)
      if(n.tag==='style') install(n,n.sheet??n.textContent)
      else if(this.isConnected&&n.tag!=='#') missing('document.'+n.tag)
      touch()
    }
  }
  appendChild(n) {this.append(n);return n}
  prepend(...nodes) {this.append(...nodes)}
  insertBefore(n) {this.append(n);return n}
  replaceChildren(...nodes) {
    for(const n of [...this.children]) if(this.contains(n)&&page.html.contains(n)) n.remove()
    this.append(...nodes)
  }
  removeChild(n) {n.remove();return n}
  remove() {
    if(page.root?.contains(this)) return missing('element.remove')
    const family=this.parent?.children
    if(family) family.splice(family.indexOf(this),1)
    this.parent=null
    if(this.tag==='style') uninstall(this)
    touch()
  }
  cloneNode() {return new Element(this.tag,this.props)}
}
const parsed=new Map()
function parseList(text) {
  if(!parsed.has(text)) {
    if(parsed.size>256) parsed.clear()
    parsed.set(text,String(text).split(/,(?![^(]*\))/).map(parseSelector).filter(Boolean))
  }
  return parsed.get(text)
}

page.html=new Element('html',{lang:'en'})
page.head=new Element('head')
page.body=new Element('body')
for(const n of [page.head,page.body]) {
  n.parent=page.html
  page.html.children.push(n)
}

// Observers report what the window really knows: the size of an element it draws, and nothing else.
const watched=new Map()
function sized(n) {
  const {width,height}=n.getBoundingClientRect(),box=[{inlineSize:width,blockSize:height}]
  return {target:n,contentRect:{x:0,y:0,top:0,left:0,width,height,right:width,bottom:height},contentBoxSize:box,borderBoxSize:box}
}
export function measured(n,box) {
  const old=n.box
  n.box=box
  if(old&&old.width===box.width&&old.height===box.height) return
  for(const [observer,set] of watched) if(set.has(n)) {
    set.set(n,true)
    attempt(observer.run,[sized(n)],observer)
  }
}
export class ResizeObserver {
  constructor(run) {this.run=run}
  observe(n) {
    if(!(n instanceof Element)) return
    if(!watched.has(this)) watched.set(this,new Map())
    const set=watched.get(this)
    set.set(n,false)
    n.getBoundingClientRect()
    // An element that is never drawn still gets its first answer.
    clock.setTimeout(()=>{if(watched.get(this)===set&&set.get(n)===false) this.run([sized(n)],this)},n.box?0:200)
  }
  unobserve(n) {watched.get(this)?.delete(n)}
  disconnect() {watched.delete(this)}
}
export class IntersectionObserver {
  #live=true
  constructor(run) {this.run=run}
  observe(n) {
    clock.setTimeout(()=>this.#live&&this.run([{target:n,isIntersecting:true,intersectionRatio:1,time:0,boundingClientRect:sized(n).contentRect}],this),0)
  }
  unobserve() {}
  disconnect() {this.#live=false}
  takeRecords() {return []}
}
export class MutationObserver {
  observe() {}
  disconnect() {}
  takeRecords() {return []}
}
