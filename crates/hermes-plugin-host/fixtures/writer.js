import React from 'react'
import {host,COMPOSER_AREAS} from '@hermes/plugin-sdk'
const h=React.createElement
const action=(label,run)=>h('button',{onClick:run},label)
export default {
 id:'writer',
 register(ctx){
   ctx.register({id:'tools',area:COMPOSER_AREAS.top,render:()=>h('row',{},
      action('Draft',()=>host.composer.setDraft(null,'First line')),
      action('Insert',()=>host.composer.insertText(null,'Second line')),
      action('Focus',()=>host.composer.focus()))})
   ctx.register({id:'submit',area:COMPOSER_AREAS.bottom,render:()=>
      action('Request send',()=>host.composer.submit(null,'Only this text'))})
 }
}
