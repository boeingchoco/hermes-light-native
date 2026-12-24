// Addresses are only taken apart here. Nothing in the worker can load one.
import {deny} from './report'

const PORTS={'http:':'80','https:':'443','ws:':'80','wss:':'443','ftp:':'21'}
const quote=(text,also='')=>encodeURI(text).replace(/%25([0-9a-f]{2})/gi,'%$1').replace(/["<>`]/g,encodeURIComponent)
  .replace(new RegExp(`[${also||'\0'}]`,'g'),encodeURIComponent)
const encode=text=>encodeURIComponent(text).replace(/%20/g,'+').replace(/[!'()~]/g,c=>'%'+c.charCodeAt(0).toString(16).toUpperCase())
function decode(text) {
  try {return decodeURIComponent(text.replace(/\+/g,' '))} catch {return text}
}

export class URLSearchParams {
  #list=[]
  #changed=()=>{}
  constructor(init='',changed) {
    if(changed) this.#changed=changed
    if(typeof init==='string') {
      for(const pair of init.replace(/^\?/,'').split('&')) {
        if(!pair) continue
        const at=pair.indexOf('=')
        this.#list.push(at<0?[decode(pair),'']:[decode(pair.slice(0,at)),decode(pair.slice(at+1))])
      }
    } else for(const [key,value] of init?.[Symbol.iterator]?init:Object.entries(init??{})) this.#list.push([String(key),String(value)])
  }
  get size() {return this.#list.length}
  get(key) {return this.#list.find(p=>p[0]===key)?.[1]??null}
  getAll(key) {return this.#list.filter(p=>p[0]===key).map(p=>p[1])}
  has(key) {return this.#list.some(p=>p[0]===key)}
  append(key,value) {this.#list.push([String(key),String(value)]);this.#changed()}
  delete(key) {this.#list=this.#list.filter(p=>p[0]!==key);this.#changed()}
  set(key,value) {
    const at=this.#list.findIndex(p=>p[0]===String(key))
    if(at<0) return this.append(key,value)
    this.#list=this.#list.filter((p,i)=>i<=at||p[0]!==String(key))
    this.#list[at]=[String(key),String(value)]
    this.#changed()
  }
  sort() {this.#list.sort((a,b)=>a[0]<b[0]?-1:a[0]>b[0]?1:0);this.#changed()}
  forEach(fn) {for(const [key,value] of this.#list) fn(value,key,this)}
  entries() {return this.#list.map(p=>[...p])[Symbol.iterator]()}
  keys() {return this.#list.map(p=>p[0])[Symbol.iterator]()}
  values() {return this.#list.map(p=>p[1])[Symbol.iterator]()}
  [Symbol.iterator]() {return this.entries()}
  toString() {return this.#list.map(p=>encode(p[0])+'='+encode(p[1])).join('&')}
}

function dots(path) {
  const out=[],parts=path.split('/').slice(1)
  parts.forEach((part,i)=>{
    const last=i===parts.length-1
    if(part==='..') out.pop()
    else if(part!=='.') out.push(part)
    if(last&&(part==='.'||part==='..')) out.push('')
  })
  return '/'+out.join('/')
}
export class URL {
  static canParse(href,base) {
    try {return !!new URL(href,base)} catch {return false}
  }
  static parse(href,base) {return URL.canParse(href,base)?new URL(href,base):null}
  static createObjectURL() {return deny('URL.createObjectURL')}
  static revokeObjectURL() {}
  constructor(href,base) {
    let text=String(href).trim()
    if(!/^[a-z][a-z\d+.-]*:/i.test(text)) {
      if(base===undefined) throw TypeError('Invalid URL')
      const from=new URL(String(base))
      if(!from.host&&!text.startsWith('#')) throw TypeError('Invalid URL')
      if(text.startsWith('//')) text=from.protocol+text
      else if(text.startsWith('/')) text=from.origin+text
      else if(text.startsWith('?')) text=from.origin+from.pathname+text
      else if(text.startsWith('#')||!text) text=from.href.split('#')[0]+text
      else text=from.origin+from.pathname.replace(/[^/]*$/,'')+text
    }
    const [,scheme,rest]=/^([a-z][a-z\d+.-]*:)([^]*)$/i.exec(text)
    this.protocol=scheme.toLowerCase()
    const [,before,query,hash]=/^([^?#]*)(\?[^#]*)?(#[^]*)?$/.exec(rest)
    this.username=this.password=this.hostname=this.port=''
    if(this.protocol in PORTS||before.startsWith('//')) {
      const m=/^[\\/]*(?:([^/@:]*)(?::([^/@]*))?@)?(\[[\da-f:.]+\]|[^/:\\]*)(?::(\d{0,5}))?([\\/][^]*)?$/i.exec(before)
      if(!m||!m[3]&&this.protocol in PORTS||/[\s<>^|%]/.test(m[3])||m[4]>65535) throw TypeError('Invalid URL')
      this.username=m[1]??''
      this.password=m[2]??''
      this.hostname=m[3].toLowerCase()
      this.port=m[4]&&m[4]!==PORTS[this.protocol]?String(Number(m[4])):''
      this.pathname=quote(dots((m[5]??'/').replace(/\\/g,'/')))
    } else this.pathname=before
    this.search=!query||query==='?'?'':quote(query,"'")
    this.hash=!hash||hash==='#'?'':quote(hash)
    this.searchParams=new URLSearchParams(this.search,()=>{
      const next=this.searchParams.toString()
      this.search=next&&'?'+next
    })
  }
  get host() {return this.hostname+(this.port&&':'+this.port)}
  get origin() {return this.protocol in PORTS?this.protocol+'//'+this.host:'null'}
  get href() {
    const user=this.username?this.username+(this.password&&':'+this.password)+'@':''
    return this.protocol+(this.host||this.protocol==='file:'?'//'+user+this.host:'')+this.pathname+this.search+this.hash
  }
  toString() {return this.href}
  toJSON() {return this.href}
}
