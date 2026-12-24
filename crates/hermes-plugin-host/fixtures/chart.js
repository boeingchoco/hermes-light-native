import React from 'react'
import {CHAT_EMPTY_AREA} from '@hermes/plugin-sdk'
const h=React.createElement
export default {
 id:'chart',
 register(ctx){
   function Chart(){
     return h('row',{},
       h('svg',{viewBox:'0 0 160 56',width:160,height:56,fill:'none'},
         h('line',{x1:4,x2:154,y1:48,y2:48,stroke:'currentColor'}),
         h('path',{d:'M4 43 L27 24 L52 32 L75 12 L104 30 L145 8',stroke:'#0aa589',strokeWidth:3}),
         h('circle',{cx:145,cy:8,r:5,fill:'#0aa589'})),
       h('img',{alt:'Series colours',width:24,height:24,src:'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAABgAAAAYCAIAAABvFaqvAAAAL0lEQVR4nGMwSdtKED2bp0cQMYwaNGrQqEF4DbqebkMQSU2oJYhGDRo1aNQgvAgAQNQrTtCB+0IAAAAASUVORK5CYII='}),
       h('strong',{},'Weekly trend'))
   }
   ctx.register({id:'chart',area:CHAT_EMPTY_AREA,data:{render:Chart}})
 }
}
