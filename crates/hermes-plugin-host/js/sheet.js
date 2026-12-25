// The style sheets a plugin installs for itself. They match only the plugin's own elements. What a value
// means is decided by the window. Here rules find their elements and variables get their values.
import {view} from './view'

const KNOWN=/^(display|visibility|position|inset|top|right|bottom|left|order|opacity|color|cursor|gap|rowGap|columnGap|(min|max)?([wW]idth|[hH]eight)|flex.*|grid.*|align(Items|Self|Content)|justify.*|place.*|padding.*|margin.*|border.*|background|background(Color|Image)|overflow.*|font.*|line.*|text(Align|Overflow|Transform|Decoration.*)|letterSpacing|whiteSpace|word(Break|Wrap)|Webkit(LineClamp|BoxOrient)|aspectRatio|fill|stroke.*|listStyle.*)$/
const GROUPS={inset:['top','right','bottom','left'],gap:['rowGap','columnGap'],flex:['flexGrow','flexShrink','flexBasis'],background:['backgroundColor','backgroundImage']}
const sheets=new Map()
let serial=0,index=new Map(),stale=false

export const camel=name=>name.trim().replace(/-([a-z])/g,(_,c)=>c.toUpperCase())
// A later shorthand also replaces the single values before it.
function put(style,key,value) {
  for(const old of Object.keys(style)) {
    if(old!==key&&(GROUPS[key]?.includes(old)||['padding','margin','border','font','overflow'].includes(key)&&old.startsWith(key))) delete style[old]
  }
  delete style[key]
  style[key]=value
}

// Splits at a mark that stands outside of brackets and quotes.
function split(text,mark) {
  const out=[]
  let depth=0,quote='',from=0
  for(let i=0;i<text.length;i++) {
    const c=text[i]
    if(c==='\\') i++
    else if(quote) {if(c===quote) quote=''}
    else if(c==='"'||c==="'") quote=c
    else if('([{'.includes(c)) depth++
    else if(')]}'.includes(c)) depth--
    else if(c===mark&&depth===0) {
      out.push(text.slice(from,i))
      from=i+1
    }
  }
  out.push(text.slice(from))
  return out
}

function parseSimple(text) {
  const out={tag:'',id:'',classes:[],attrs:[],tests:[],hover:false,weight:0}
  const token=/^(?:(\*|&)|([a-z][\w-]*)|#((?:[\w-]|\\.)+)|\.((?:[\w-]|\\.|[^\x00-\x7f])+)|\[\s*([\w-]+)\s*(?:([~|^$*]?=)\s*(?:"([^"]*)"|'([^']*)'|([^\]\s]+))\s*i?)?\s*\]|:([\w-]+)(?:\((.*?)\)(?=$|[.:[#]))?)/i
  while(text) {
    const m=token.exec(text)
    if(!m) return null
    text=text.slice(m[0].length)
    if(m[2]) {out.tag=m[2].toLowerCase();out.weight+=1}
    if(m[3]) {out.id=m[3].replace(/\\/g,'');out.weight+=10000}
    if(m[4]) out.classes.push(m[4].replace(/\\/g,''))
    if(m[5]) out.attrs.push([m[5],m[6],m[7]??m[8]??m[9]])
    if(m[4]||m[5]||m[10]) out.weight+=100
    if(!m[10]) continue
    const name=m[10].toLowerCase()
    if(name==='hover') out.hover=true
    else if(name==='root'||name==='host') out.tests.push(n=>n.tag==='html')
    else if(name==='first-child') out.tests.push((n,at)=>at===0)
    else if(name==='last-child') out.tests.push((n,at,all)=>at===all-1)
    else if(name==='only-child') out.tests.push((n,at,all)=>all===1)
    else if(name==='empty') out.tests.push(n=>!n.children.length)
    else if(name==='disabled') out.tests.push(n=>!!n.props.disabled)
    else if(name==='enabled') out.tests.push(n=>!n.props.disabled)
    else if(name==='checked') out.tests.push(n=>!!(n.props.checked??n.props.selected))
    else if(name==='nth-child') {
      const p=/^(?:(odd)|(even)|(-?\d*)n\s*(?:([+-])\s*(\d+))?|(\d+))$/.exec((m[11]??'').trim())
      if(!p) return null
      const a=p[1]||p[2]?2:p[6]?0:p[3]===''?1:p[3]==='-'?-1:Number(p[3])
      const b=p[1]?1:p[6]?Number(p[6]):p[5]?Number(p[4]+p[5]):0
      out.tests.push((n,at)=>a?(at+1-b)%a===0&&(at+1-b)/a>=0:at+1===b)
    } else if(name==='is'||name==='where'||name==='not') {
      const inner=split(m[11]??'',',').map(parseSelector)
      if(inner.some(s=>!s||s[0].simple.hover)) return null
      out.tests.push(n=>inner.some(s=>matches(n,s))===(name!=='not'))
    } else return null
  }
  return out
}
// From the element itself outwards, each part with the sign that leads to the next one.
export function parseSelector(text) {
  const parts=[]
  let rest=text.trim().replace(/\s+/g,' ').replace(/\s*([>+~])\s*(?![^[]*\])/g,'$1'),sign=''
  for(const word of split(rest,' ')) {
    if(!word) continue
    let from=0,depth=0
    if(parts.length) sign=' '
    for(let i=0;i<=word.length;i++) {
      if(word[i]==='('||word[i]==='[') depth++
      if(word[i]===')'||word[i]===']') depth--
      if(i<word.length&&(depth||!'>+~'.includes(word[i]))) continue
      if(i>from) {
        const simple=parseSimple(word.slice(from,i))
        if(!simple) return null
        parts.unshift({simple,sign})
      }
      sign=word[i]
      from=i+1
    }
  }
  if(!parts.length||parts.slice(1).some(p=>p.simple.hover)) return null
  return parts
}
function fits(n,s) {
  if(s.tag&&s.tag!==n.tag||s.id&&s.id!==n.id) return false
  for(const name of s.classes) if(!n.classes.has(name)) return false
  for(const [name,sign,value] of s.attrs) {
    const own=n.getAttribute(name)
    if(own===null) return false
    if(!sign) continue
    const hit=sign==='='?own===value:sign==='^='?own.startsWith(value):sign==='$='?own.endsWith(value):sign==='*='?own.includes(value):
      sign==='~='?own.split(/\s+/).includes(value):own===value||own.startsWith(value+'-')
    if(!hit) return false
  }
  if(!s.tests.length) return true
  const family=n.parent?.elements??[n]
  return s.tests.every(test=>test(n,family.indexOf(n),family.length))
}
export function matches(n,parts,from=0) {
  if(!fits(n,parts[from].simple)) return false
  if(from===parts.length-1) return true
  // The sign belongs to the inner part: it says how the inner part hangs on the outer one.
  const sign=parts[from].sign
  if(sign==='+'||sign==='~') {
    const family=n.parent?.elements??[]
    for(let i=family.indexOf(n)-1;i>=0;i--) {
      if(matches(family[i],parts,from+1)) return true
      if(sign==='+') return false
    }
    return false
  }
  for(let up=n.parent;up;up=up.parent) {
    if(matches(up,parts,from+1)) return true
    if(sign==='>') return false
  }
  return false
}

const pixels=text=>{
  const m=/^([\d.]+)(px|rem|em)$/.exec(text.trim())
  return m?Number(m[1])*(m[2]==='px'?1:16):NaN
}
// One query is a list of conditions. width comes from the window, or from the surface for a container.
export function asks(query,width=view.width) {
  return split(query,',').some(part=>{
    const not=/^\s*not\b/.test(part)
    let known=true
    const hit=[...part.matchAll(/\(([^()]*)\)/g)].every(([,text])=>{
      const [name,value='']=text.split(':').map(s=>s.trim())
      if(name==='max-width'||name==='max-inline-size') return width<=pixels(value)
      if(name==='min-width'||name==='min-inline-size') return width>=pixels(value)
      const range=/^(width|inline-size)\s*([<>]=?)\s*(.+)$/.exec(text.trim())
      if(range) return range[2][0]==='<'?width<=pixels(range[3]):width>=pixels(range[3])
      if(name==='max-height') return view.height<=pixels(value)
      if(name==='min-height') return view.height>=pixels(value)
      if(name==='prefers-color-scheme') return (value==='dark')===view.dark
      if(name==='prefers-reduced-motion') return value!=='no-preference'
      if(name==='hover'||name==='any-hover') return value!=='none'
      if(name==='pointer'||name==='any-pointer') return value!=='coarse'
      known=false
      return false
    })
    return known&&!/\bprint\b/.test(part)&&hit!==not
  })
}

function parse(css) {
  const rules=[]
  function block(text,parents,when) {
    const own={}
    let depth=0,quote='',from=0,open=-1
    function item(end) {
      const declaration=text.slice(from,end),at=declaration.indexOf(':')
      if(at>0&&parents) {
        const name=declaration.slice(0,at).trim(),value=declaration.slice(at+1).replace(/!important\s*$/,'').trim()
        if(name.startsWith('--')) own[name]=value
        else if(KNOWN.test(camel(name))) put(own,camel(name),value)
      }
    }
    for(let i=0;i<text.length;i++) {
      const c=text[i]
      if(c==='\\') i++
      else if(quote) {if(c===quote) quote=''}
      else if(c==='"'||c==="'") quote=c
      else if(c==='('||c==='[') depth++
      else if(c===')'||c===']') depth--
      else if(c==='{') {if(depth++===0) open=i}
      else if(c==='}') {
        if(--depth) continue
        const head=text.slice(from,open).trim(),body=text.slice(open+1,i)
        const rule=/^@([\w-]+)\s*([^]*)$/.exec(head)
        if(!rule) {
          const heads=split(head,',').map(s=>s.trim()).filter(Boolean)
          const names=parents?parents.flatMap(p=>heads.map(s=>s.includes('&')?s.replace(/&/g,p):p+' '+s)):heads
          block(body,names,when)
        } else if(['media','container'].includes(rule[1])) block(body,parents,[...when,[rule[1],rule[2].replace(/^[\w-]+\s+(?=\()/,'')]])
        else if(['layer','supports','scope'].includes(rule[1])) block(body,parents,when)
        from=i+1
      } else if(c===';'&&depth===0) {
        item(i)
        from=i+1
      }
    }
    item(text.length)
    if(!parents||!Object.keys(own).length) return
    for(const name of parents) {
      const parts=parseSelector(name)
      if(!parts||rules.length>=4096) continue
      rules.push({parts,hover:parts[0].simple.hover,weight:parts.reduce((sum,p)=>sum+p.simple.weight,0),order:rules.length,when,style:own})
    }
  }
  block(css.replace(/\/\*[^]*?\*\//g,' '),null,[])
  return rules
}

export function install(sheet,css) {
  if(typeof css!=='string'||css.length>262144||sheets.size>=32&&!sheets.has(sheet)) return
  if(sheets.get(sheet)?.css===css) return
  sheets.set(sheet,{css,rules:parse(css),serial:sheets.get(sheet)?.serial??++serial})
  stale=true
}
export function uninstall(sheet) {
  if(sheets.delete(sheet)) stale=true
}
// Look up rules by the most telling part of their last element, so a big sheet does not cost per element.
function candidates(n) {
  if(stale) {
    index=new Map()
    for(const {rules,serial} of sheets.values()) for(const rule of rules) {
      const s=rule.parts[0].simple,key=s.id?'#'+s.id:s.classes.length?'.'+s.classes[0]:s.tag||'*'
      rule.rank=serial*4096+rule.order
      if(!index.has(key)) index.set(key,[])
      index.get(key).push(rule)
    }
    stale=false
  }
  const out=[...index.get('*')??[],...index.get(n.tag)??[]]
  if(n.id) out.push(...index.get('#'+n.id)??[])
  for(const name of n.classes) out.push(...index.get('.'+name)??[])
  return out
}

// Variables of the plugin get their values here. Those of the app stay for the window, with their fallback.
export function resolve(value,scope,depth=0) {
  if(typeof value!=='string'||!value.includes('var(')) return value
  if(depth>8||value.length>2048) return undefined
  let out='',rest=value
  for(;;) {
    const at=rest.indexOf('var(')
    if(at<0) return out+rest
    let end=at+4
    for(let level=1;level&&end<rest.length;end++) level+=rest[end]==='('?1:rest[end]===')'?-1:0
    const [name,...more]=split(rest.slice(at+4,end-1),','),key=name.trim()
    const fallback=more.length?resolve(more.join(',').trim(),scope,depth+1):undefined
    if(key in scope) {
      const known=resolve(scope[key],scope,depth+1)
      if(known===undefined) return undefined
      out+=rest.slice(0,at)+known
    } else out+=rest.slice(0,at)+`var(${key}${fallback===undefined?'':','+fallback})`
    rest=rest.slice(end)
  }
}
const EMPTY={}
export function styleOf(n,scope,width) {
  const hits=candidates(n).filter(r=>r.when.every(([kind,query])=>asks(query,kind==='container'?width:view.width))&&matches(n,r.parts))
    .sort((a,b)=>a.weight-b.weight||a.rank-b.rank)
  const plain={},hover={},inline=n.props.style
  for(const rule of hits) for(const [key,value] of Object.entries(rule.style)) put(rule.hover?hover:plain,key,value)
  for(const own of [typeof inline==='object'&&inline,n.css]) for(const [key,value] of Object.entries(own||EMPTY)) {
    if(value!=null&&(key.startsWith('--')||KNOWN.test(key))) put(plain,key,value)
  }
  let inner=scope
  for(const key of Object.keys(plain)) if(key.startsWith('--')) {
    if(inner===scope) inner=Object.create(scope)
    // A variable that names itself means the one from outside.
    inner[key]=String(plain[key]).includes(`var(${key}`)?resolve(plain[key],scope):plain[key]
    delete plain[key]
  }
  for(const style of [plain,hover]) for(const key of Object.keys(style)) {
    const value=resolve(style[key],inner)
    if(value===undefined||key.startsWith('--')||typeof value==='string'&&value.length>512) delete style[key]
    else style[key]=value
  }
  return {plain,hover,scope:inner}
}
