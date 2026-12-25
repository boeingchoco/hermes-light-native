// Read the declaration before consent. Never call plugin code to learn about it.
import {Parser} from 'acorn'

// Reading a longer source would take a worker more than a few seconds.
const LONG=2000000

// The tree of a bundle does not fit into the memory of a worker. What is inside a body says nothing about the declaration.
const Outline=Parser.extend(Base=>class extends Base {
  parseFunctionBody(node,...rest) {
    super.parseFunctionBody(node,...rest)
    node.body=null
  }
  parseBlock(...rest) {
    const node=super.parseBlock(...rest)
    node.body=[]
    return node
  }
})

const NAME='[\\w$]+'
const FROM=/(?<![\w$.])import\s*([^'"`();=]{1,20000}?)\s*from\s*(["'])@hermes\/plugin-sdk\2/g
// The names a plugin takes from the SDK. A match inside a text only adds a name that nobody asks for.
export function imported(source) {
  const names=new Set()
  for(const [,clause] of source.matchAll(FROM)) {
    const whole=clause.match(new RegExp('\\*\\s*as\\s+('+NAME+')'))?.[1]
    if(whole) for(const [,name] of source.matchAll(new RegExp('(?<![\\w$.])'+whole.replace(/\$/g,'\\$')+'\\??\\.('+NAME+')','g'))) names.add(name)
    for(const part of clause.match(/\{([^}]*)\}/)?.[1].replace(/\/\*[^]*?\*\/|\/\/.*/g,'').split(',')??[]) {
      const name=part.trim().split(/\s+as\s+/)[0]
      if(/^[A-Za-z_$][\w$]*$/.test(name)) names.add(name)
    }
  }
  names.delete('default')
  return names
}

export function inspect(source) {
  if(source.length>LONG) return {id:null,enabled:false,capabilities:null,large:true}
  const known=new Map()
  let plugin
  try {
    for(const statement of Outline.parse(source,{ecmaVersion:'latest',sourceType:'module'}).body) {
      if(statement.type==='VariableDeclaration') for(const {id,init} of statement.declarations) known.set(id.name,init)
      if(statement.type==='ExportDefaultDeclaration') plugin=statement.declaration
      // Bundlers write `export {plugin as default}`.
      if(statement.type==='ExportNamedDeclaration'&&!statement.source) {
        plugin??=statement.specifiers.find(s=>s.exported.name==='default')?.local
      }
    }
  } catch {}
  const resolve=n=>n?.type==='Identifier'?known.get(n.name):n
  function literal(n) {
    n=resolve(n)
    if(n?.type==='Literal') return n.value
    if(n?.type==='TemplateLiteral'&&n.quasis.length===1) return n.quasis[0].value.cooked
    if(n?.type==='UnaryExpression'&&n.operator==='!'&&n.argument.type==='Literal') return !n.argument.value
  }
  const fields=new Map()
  let certain=resolve(plugin)?.type==='ObjectExpression'
  for(const prop of resolve(plugin)?.properties??[]) {
    if(prop.computed||prop.type!=='Property') certain=false
    else fields.set(prop.key.name??prop.key.value,prop.value)
  }
  const id=literal(fields.get('id'))
  const enabled=certain&&(!fields.has('defaultEnabled')||literal(fields.get('defaultEnabled'))===true)
  let capabilities=resolve(fields.get('capabilities'))?.elements?.map(literal)
  if(!fields.has('capabilities')) capabilities=[]
  if(!certain||!capabilities?.every(v=>typeof v==='string')) capabilities=null
  return {id:typeof id==='string'?id:null,enabled,capabilities,large:false}
}
