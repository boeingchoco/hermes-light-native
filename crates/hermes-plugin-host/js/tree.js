// The picture for the window: plain nodes with bounded texts and numbers. Looks are shared, because lists
// repeat them, and a part that is too big is cut instead of ending the plugin.
import {missing} from './report'
import {page} from './dom'
import {install,styleOf,uninstall} from './sheet'
import {view} from './view'
import {weight} from './window'

const DEPTH=46,SURFACE=1800,ALL=3600,BYTES=480000
const CLICKS=['onClick','onClickCapture','onMouseDown','onPointerDown','onMouseUp','onPointerUp','onDoubleClick']
const HOVERS=['onMouseEnter','onMouseLeave','onPointerEnter','onPointerLeave','onMouseOver','onMouseOut']
const KEYS=['onKeyDown','onKeyUp','onKeyPress','onKeyDownCapture']
const COPIED=['area','name','path','title','placeholder','type','ticket','kind','variant','tone','role','order','theme','defaults','keywords','icon','min','max','step','rows','size','spin']
const SHAPES=['svg','g','line','path','circle','ellipse','polyline','polygon','rect','text','tspan','defs','linearGradient','radialGradient','stop','title','desc','use','clipPath','mask','symbol']
const PAINT=['x','y','x1','x2','y1','y2','cx','cy','rx','ry','r','dx','dy','width','height','opacity','fill','stroke','strokeWidth','strokeLinecap','strokeLinejoin','strokeDasharray',
  'strokeDashoffset','strokeOpacity','fillOpacity','fillRule','transform','d','points','viewBox','offset','stopColor','textAnchor','dominantBaseline','fontSize','fontWeight','stopOpacity','preserveAspectRatio']
export const handles=new Map()
export const styles=new Set()

const scalar=v=>typeof v==='string'?v.slice(0,512):typeof v==='number'&&Number.isFinite(v)||typeof v==='boolean'?v:undefined
export const editable=n=>n.tag==='textarea'||n.tag==='SearchField'||n.tag==='input'&&!['checkbox','radio','range','color','file','button','submit','reset','hidden','image'].includes(n.own.type)
const toggles=n=>n.tag==='switch'||n.tag==='input'&&['checkbox','radio'].includes(n.own.type)
export function find(n,test) {
  for(const child of n.elements) {
    const hit=test(child)?child:find(child,test)
    if(hit) return hit
  }
  return null
}
const plain=html=>String(html).replace(/<(style|script)[^]*?<\/\1>/gi,'').replace(/<br\s*\/?>|<\/(p|div|li)>/gi,'\n').replace(/<[^>]*>/g,'')
  .replace(/&(lt|gt|quot|amp|nbsp|#39);/g,(_,name)=>({lt:'<',gt:'>',quot:'"',amp:'&',nbsp:' ','#39':"'"})[name])

function draw(n,up,frame) {
  handles.set(n.key,n)
  if(n.tag==='#') return {id:n.key,tag:'#',text:String(n.own.text).slice(0,65536)}
  const p=n.props,out={id:n.key,tag:n.tag},here={...up,depth:up.depth+1}
  for(const key of COPIED) {
    const v=p[key]
    if(v==null) continue
    out[key]=['theme','defaults','keywords'].includes(key)?v:scalar(v)
  }
  if(+p.colSpan>1) out.colSpan=Math.min(24,Math.floor(+p.colSpan))
  if(p['aria-label']!=null) out.label=scalar(p['aria-label'])
  if(n.tag==='surface') {
    if(p.selected) out.selected=true
    if(p.onClick) out.click=true
    here.width=n.box?.width||view.width
    here.left={n:SURFACE}
  } else {
    const {plain:style,hover,scope}=styleOf(n,up.scope,up.width)
    here.scope=scope
    out.look=frame.look(n.className,style,hover)
    const has=list=>list.some(key=>typeof p[key]==='function')
    here.keys=up.keys||has(KEYS)
    here.focus=up.focus||p.onFocus||p.onBlur
    if(p.disabled||up.disabled) out.disabled=true
    if(n.tag==='fieldset'&&p.disabled) here.disabled=true
    if(p['aria-pressed']===true||p['aria-pressed']==='true'||p['aria-selected']===true||p['aria-current']) out.pressed=true
    if(has(CLICKS)||n.hears('click')||n.tag==='button'||n.tag==='Button'||n.tag==='summary'||n.tag==='a'&&p.href||n.tag==='label'&&find(n,toggles)) out.click=true
    if(has(HOVERS)) out.hover=true
    if(p.onContextMenu) out.menu=true
    // What a plugin holds a reference to is measured before it asks, but not followed while it scrolls.
    if(n.measure) out.measure=true
    else if(n.held) out.measure='size'
    if(page.focus===n) out.focus=page.asked
    if(n.wish) out.scroll=n.wish
    if(n.reveal) out.reveal=n.reveal
  }
  if(editable(n)) {
    out.value=String(p.value??n.value??'').slice(0,65536)
    out.held=p.value!=null
    out.seq=n.seq??0
    if(here.keys||up.form) out.keys=true
    if(here.focus) out.watch=true
  } else if(toggles(n)) out.selected=!!(p.selected??p.checked??n.checked)
  else if(n.tag==='input'||n.tag==='progress'||n.tag==='meter') {
    out.value=scalar(p.value??n.value)
    if(p.type==='file') missing('input.file')
  } else if(n.tag==='select') {
    // Options can sit in groups and wrappers. The window shows them in a menu of its own.
    const options=[]
    const walk=c=>{for(const o of c.elements) if(o.tag==='option') options.push(o);else walk(o)}
    walk(n)
    out.options=options.slice(0,500).map(o=>({value:String(o.props.value??o.textContent),label:o.textContent.trim().slice(0,200),disabled:!!o.props.disabled}))
    out.value=String(p.value??(n.value||(n.touched||p.defaultValue!=null?'':out.options[0]?.value??'')))
    const hint=find(n,c=>c.tag==='placeholder')
    if(hint) out.placeholder=scalar(hint.props.text)
    return out
  } else if(n.tag==='option'||n.tag==='placeholder') return null
  else if(n.tag==='img') {
    out.alt=scalar(p.alt)
    if(typeof p.src==='string'&&p.src.length<=131072&&/^data:image\/(png|jpeg);base64,/.test(p.src)) Object.assign(out,{src:p.src,width:scalar(p.width),height:scalar(p.height)})
    else missing('img')
    return out
  } else if(n.tag==='markdown') {
    out.text=String(p.text).slice(0,65536)
    return out
  } else if(SHAPES.includes(n.tag)) {
    for(const key of PAINT) {
      const v=p[key]??p[key.replace(/[A-Z]/g,c=>'-'+c.toLowerCase())]
      if(v!=null) out[key]=typeof v==='string'?v.slice(0,32768):scalar(v)
    }
    if(n.tag.endsWith('Gradient')) out.mark=scalar(p.id)
  }
  if(n.tag==='details') {
    const open=n.open??!!p.open
    out.open=open
    if(!open) here.only='summary'
  }
  if(n.tag==='form') here.form=true

  const raw=p.dangerouslySetInnerHTML?.__html
  if(raw!=null) {
    missing('innerHTML')
    if(SHAPES.includes(n.tag)) return out
    out.children=[{id:frame.spare(),tag:'#',text:plain(raw).slice(0,65536)}]
    return out
  }
  const only=here.only
  here.only=undefined
  const children=[]
  for(const child of n.children) {
    if(child.hidden||child.props?.hidden===true||child.props?.hidden===''||child.tag==='style'||child.tag==='script'||only&&child.tag!==only) continue
    const full=here.left&&--here.left.n<0||--frame.left<0
    if(here.depth>=DEPTH||full) {
      missing('large view')
      if(!full||!here.left?.cut) children.push({id:frame.spare(),tag:'cut'})
      if(full&&here.left) here.left.cut=true
      break
    }
    const view=draw(child,here,frame)
    if(view) children.push(view)
  }
  if(children.length) out.children=children
  return out
}

/// The whole tree with its looks, small enough for one message.
export function picture(root) {
  for(const n of styles) {
    if(n.isConnected) install(n,n.textContent||n.own.dangerouslySetInnerHTML?.__html||'')
    else {
      uninstall(n)
      styles.delete(n)
    }
  }
  for(let left=ALL;;left=Math.floor(left/3)) {
    handles.clear()
    const looks=[],index=new Map()
    let spare=0xffffffff
    const frame={left,spare:()=>spare--,look(name,style,hover) {
      const key=JSON.stringify([name,style,hover])
      if(key==='["",{},{}]') return undefined
      if(!index.has(key)) {
        index.set(key,looks.length)
        looks.push({class:name.slice(0,2048),style,hover})
      }
      return index.get(key)
    }}
    const outer=styleOf(page.body,styleOf(page.html,{},view.width).scope,view.width)
    const tree=draw(root,{scope:outer.scope,width:view.width,depth:0},frame)
    const text=JSON.stringify({tree,looks})
    if(left<100||text.length*3<BYTES||weight(text)<BYTES) return {tree,looks}
  }
}
