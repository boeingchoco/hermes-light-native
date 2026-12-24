// Parse declarations before consent. Never call plugin code to read metadata.
import {parse} from 'acorn'

export function inspect(source) {
 const constants = new Map()
 const imports = new Set()
 let plugin
 try {
   const module = parse(source, {ecmaVersion:'latest',sourceType:'module'})
   for (const statement of module.body) {
     if (statement.type==='VariableDeclaration' && statement.kind==='const') {
       for (const {id,init} of statement.declarations) constants.set(id.name,init)
     }
     if (statement.type==='ExportDefaultDeclaration') plugin=statement.declaration
     if (statement.type==='ImportDeclaration' && statement.source.value==='@hermes/plugin-sdk') {
       for (const spec of statement.specifiers) if(spec.imported) imports.add(spec.imported.name)
     }
   }
 } catch {}
 function resolve(n) {return n?.type==='Identifier'?constants.get(n.name):n}
 function literal(n) {
   n=resolve(n)
   if(n?.type==='Literal') return n.value
   if(n?.type==='UnaryExpression' && n.operator==='!' && n.argument.type==='Literal') return !n.argument.value
 }
 const fields=new Map()
 let certain=resolve(plugin)?.type==='ObjectExpression'
 for(const prop of resolve(plugin)?.properties||[]) {
   if(prop.computed || prop.type!=='Property') certain=false
   else fields.set(prop.key.name??prop.key.value,prop.value)
 }
 const id=literal(fields.get('id'))
 const enabled=certain && (!fields.has('defaultEnabled') || literal(fields.get('defaultEnabled'))===true)
 let capabilities=resolve(fields.get('capabilities'))?.elements?.map(literal)
 if(!fields.has('capabilities')) capabilities=[]
 if(!certain || !capabilities?.every(v=>typeof v==='string')) capabilities=null
 return {id:typeof id==='string'?id:null,enabled,capabilities,imports:[...imports]}
}
