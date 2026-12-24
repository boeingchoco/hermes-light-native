// A small desktop plugin for testing native navigation, commands and the API boundary.
import React from 'react'
import {atom,useValue,host,Button,ROUTES_AREA,SIDEBAR_NAV_AREA,PALETTE_AREA,KEYBINDS_AREA,PANES_AREA} from '@hermes/plugin-sdk'
const h=React.createElement
export default {
 id:'board',
 register(ctx){
   const state=atom('Ready')
   const open=()=>host.navigate('/board')
   const pane=()=>host.revealPane('details')
   const show=()=>host.openWorkspace('summary',{title:'Summary',render:()=>h('p',{},'Workspace content'),onClose:()=>state.set('Closed')})
   const button=(label,onClick)=>h(Button,{onClick},label)
   function Board(){
     return h('section',{},
       h('h2',{},'Fixture board'),
       h('p',{},useValue(state)),
       button('Show details',pane),
       button('Summary',show),
       button('Ping',async()=>state.set((await host.request('ping')).pong?'Connected':'Failed')),
       button('Check API',async()=>{try{await ctx.rest('/status');state.set('API present')}catch{state.set('Backend missing')}}),
       button('Rejected call',async()=>{try{await host.request('cli.exec')}catch(e){state.set(e.message)}}),
       button('Visit',()=>ctx.os.openExternal('https://example.org/')),
       button('Notify',()=>host.notify({message:'Test notification'})))
   }
   ctx.registerMany([
    {id:"ocean",area:"themes",data:{name:"board-ocean",label:"Board Ocean",colors:{background:"#e7f6f5",foreground:"#183536",primary:"#0e7871"}}},
    {id:'board',area:ROUTES_AREA,data:{path:'/board',title:'Board'},render:Board},
    {id:'nav',area:SIDEBAR_NAV_AREA,data:{path:'/board',label:'My board'}},
    {id:'open',area:PALETTE_AREA,data:{label:'Show board',keywords:['cards'],run:open}},
    {id:'shortcut',area:KEYBINDS_AREA,data:{label:'Open details',defaults:['mod+alt+d'],run:pane}},
    {id:'details',area:PANES_AREA,data:{title:'Details'},render:()=>h('article',{},'Fixture pane')},
   ])
   ctx.onEvent('message.complete',e=>state.set(e.type))
 }
}
