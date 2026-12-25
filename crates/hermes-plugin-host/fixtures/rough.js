// Breaks in every place where a plugin can break, beside views that work. For the note, the row and the rest.
import React from 'react'
import {host,atom,useValue,Button,ROUTES_AREA,SIDEBAR_NAV_AREA,STATUSBAR_AREAS} from '@hermes/plugin-sdk'
const h=React.createElement
export default {
  id:'rough',
  register(ctx) {
    const ticks=atom(0),resized=atom(0),heard=atom('')
    ctx.setInterval(()=>ticks.set(ticks.get()+1),20)
    ctx.setTimeout(()=>{throw TypeError('a broken timer')},5)
    ctx.addEventListener(window,'resize',()=>resized.set(resized.get()+1))
    ctx.addEventListener(window,'rough:hello',()=>{throw Error('a broken listener')})
    ctx.addEventListener(window,'rough:hello',e=>heard.set(e.detail))
    ctx.setTimeout(()=>window.dispatchEvent(new CustomEvent('rough:hello',{detail:'heard'})),5)
    Promise.reject(Error('a broken promise'))
    ctx.onDispose(()=>{throw Error('a broken end')})

    const Broken=()=>{throw Error('nothing to show')}
    function Page() {
      const [bad,setBad]=React.useState(false)
      if(bad) throw Error('broken by a click')
      return h('section',{className:'flex flex-col gap-3 p-4'},
        h('p',{},`Ticks ${useValue(ticks)>2?'go on':'start'}, ${useValue(heard)||'nothing heard'}, resized ${useValue(resized)}`),
        h('div',{className:'flex gap-2'},
          h(Button,{onClick:()=>setBad(true)},'Break this page'),
          h(Button,{variant:'secondary',onClick:()=>{throw Error('a broken button')}},'Break a button'),
          h(Button,{variant:'secondary',onClick:async()=>{await null;host.sessions.list()}},'Ask for something missing')))
    }
    ctx.registerMany([
      {id:'broken',area:STATUSBAR_AREAS.right,render:Broken},
      {id:'fine',area:STATUSBAR_AREAS.right,render:()=>h('span',{},'still here')},
      {id:'hidden',area:STATUSBAR_AREAS.left,when:()=>{throw Error('a broken condition')},render:()=>h('span',{},'never')},
      {id:'page',area:ROUTES_AREA,data:{path:'/rough'},title:'Rough edges',render:Page},
      {id:'nav',area:SIDEBAR_NAV_AREA,data:{path:'/rough',label:'Rough edges',codicon:'warning'}}
    ])
    ctx.noSuchThing()
  }
}
