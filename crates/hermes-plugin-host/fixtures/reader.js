import React from 'react'
import {CHAT_EMPTY_AREA,TRANSCRIPT_DIRECTIVE_AREA} from '@hermes/plugin-sdk'
const h=React.createElement
export default {
 id:'reader',
 register(ctx){
   ctx.register({id:'welcome',area:CHAT_EMPTY_AREA,data:{render:({sessionId})=>
     h('strong',{},sessionId==='new'?'New notebook':'Empty notebook')}})
   ctx.register({id:'note',area:TRANSCRIPT_DIRECTIVE_AREA,data:{name:'note',
      render:({attrs})=>h('section',{},h('strong',{},'Note'),h('p',{},attrs.title))}})
 }
}
