import React from 'react'
const h=React.createElement

// Compound controls share a value even when a plugin supplies its own
// wrapper. A menu or dialog uses the window's closable sheet.
function choices(){
 const scope=React.createContext(null)
 function Group(p){
   const [local,set]=React.useState(p.defaultValue)
   const select=v=>{set(v);p.onValueChange?.(v)}
   return h(scope.Provider,{value:{current:p.value??local,select}},p.children)
 }
 function Option(p){
   const group=React.useContext(scope)
   return h('button',{disabled:p.disabled,selected:group.current===p.value,onClick:()=>group.select(p.value)},p.children)
 }
 function Value(p){
   return React.useContext(scope).current??p.placeholder
 }
 return {Group,Option,Value}
}
const select=choices(),tabs=choices()
const pop=React.createContext(null)
function Popup(p){
 const [local,set]=React.useState(p.defaultOpen??false)
 const change=v=>{set(v);p.onOpenChange?.(v)}
 return h(pop.Provider,{value:{open:p.open??local,change}},p.children)
}
function Trigger(p){
 const {open,change}=React.useContext(pop)
 const toggle=()=>change(!open)
 if(!p.asChild) return h('button',{onClick:toggle},p.children)
 return React.cloneElement(p.children,{onClick:e=>{p.children.props.onClick?.(e);toggle()}})
}
function Content(p){
 const {open,change}=React.useContext(pop)
 return open?h('popover',{title:p['aria-label'],onClick:()=>change(false)},p.children):null
}
function Item(p){
 const {change}=React.useContext(pop)
 return h('button',{disabled:p.disabled,onClick:e=>{p.onSelect?.(e);p.onClick?.(e);change(false)}},p.children)
}
function Switch(p){
 const [local,set]=React.useState(p.defaultChecked??false)
 const selected=p.checked??local
 function onClick(){
   set(!selected)
   ;(p.onCheckedChange??p.onChange)?.(!selected)
 }
 return h('switch',{selected,onClick,disabled:p.disabled},p.children??p['aria-label'])
}
const pass=p=>p.children
export const controls={
 Switch,Textarea:'textarea',Badge:'span',ScrollArea:'section',Separator:'hr',
 EmptyState:p=>h('section',{},p.title,p.description,p.children),
 Codicon:p=>h('icon',{title:p.name}),StatusDot:()=>'●',
 Select:select.Group,SelectItem:select.Option,SelectValue:select.Value,SelectTrigger:pass,SelectGroup:'section',SelectContent:'row',SelectLabel:'label',
 Tabs:tabs.Group,TabsList:'row',TabsTrigger:tabs.Option,
 Popover:Popup,PopoverTrigger:Trigger,PopoverContent:Content,
 Dialog:Popup,DialogTrigger:Trigger,DialogContent:Content,DialogHeader:'header',DialogFooter:'row',DialogTitle:'h2',DialogDescription:'p',
 DropdownMenu:Popup,DropdownMenuTrigger:Trigger,DropdownMenuContent:Content,DropdownMenuItem:Item,DropdownMenuSeparator:'hr'
}
