// A small planner in the way real plugins are written: classes of the desktop app, components of the SDK, the lists of
// the gateway. Our own fixture, it copies no plugin.
import React, {useMemo, useState} from 'react'
import * as sdk from '@hermes/plugin-sdk'
const {
  Badge, Button, Checkbox, Codicon, CopyButton, Dialog, DialogContent, DialogFooter, DialogTitle, DialogTrigger, DropdownMenu,
  DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger, EmptyState, ErrorState, Input, Kbd, Popover, PopoverContent,
  PopoverTrigger, SearchField, Select, SelectContent, SelectItem, SelectTrigger, SelectValue, Skeleton, StatusDot, Switch, Tabs,
  TabsContent, TabsList, TabsTrigger, Textarea, cn, compactNumber, host, relativeTime, useQuery, useTheme, useValue, icons
} = sdk
const h = React.createElement

const START = [
  {id: 1, title: 'Collect the numbers for the quarter', tag: 'finance', done: true, due: 'Mon', share: 1},
  {id: 2, title: 'Write the summary and send it to the team before the meeting on Thursday', tag: 'writing', done: false, due: 'Wed', share: 0.45},
  {id: 3, title: '회의 자료를 정리하고 질문 목록을 만들기', tag: 'meeting', done: false, due: 'Thu', share: 0.1}
]
const TONES = {finance: 'success', writing: 'warn', meeting: 'default'}

function Card({label, value, note, icon}) {
  return h('div', {className: 'rounded-lg border border-(--ui-stroke-secondary) bg-(--ui-bg-elevated) p-3'},
    h('div', {className: 'flex items-center justify-between text-xs text-(--ui-text-tertiary)'}, label, h(Codicon, {name: icon, size: '0.875rem'})),
    h('div', {className: 'mt-1 text-xl font-semibold tabular-nums'}, value),
    h('div', {className: 'truncate text-[0.6875rem] text-(--ui-text-quaternary)'}, note))
}

function Task({task, change}) {
  return h('li', {className: 'group flex items-center gap-2 rounded-md px-2 py-1.5 hover:bg-(--chrome-action-hover)'},
    h(Checkbox, {checked: task.done, 'aria-label': task.title, onCheckedChange: done => change({...task, done})}),
    h('span', {className: cn('min-w-0 flex-1 truncate', task.done && 'text-(--ui-text-tertiary) line-through')}, task.title),
    h('div', {className: 'h-1.5 w-20 shrink-0 overflow-hidden rounded-full bg-(--ui-bg-tertiary)'},
      h('div', {className: 'h-full rounded-full bg-(--ui-accent)', style: {width: `${task.share * 100}%`}})),
    h(Badge, {variant: TONES[task.tag]}, task.tag),
    h('span', {className: 'w-8 shrink-0 text-right font-mono text-[0.6875rem] text-(--ui-text-tertiary)'}, task.due),
    h(DropdownMenu, {},
      h(DropdownMenuTrigger, {asChild: true}, h(Button, {variant: 'ghost', size: 'icon-xs', 'aria-label': 'More for ' + task.id}, h(Codicon, {name: 'ellipsis'}))),
      h(DropdownMenuContent, {align: 'end'},
        h(DropdownMenuItem, {onSelect: () => change({...task, share: 1, done: true})}, h(Codicon, {name: 'check'}), 'Finish'),
        h(DropdownMenuItem, {variant: 'destructive', onSelect: () => change(null, task.id)}, h(Codicon, {name: 'trash'}), 'Delete'))))
}

function Chats() {
  const profile = useValue(host.state.profile)
  const {data, error, isLoading} = useQuery({
    queryKey: ['chats', profile], queryFn: () => host.request('session.list', {limit: 5}), refetchInterval: 15000
  })
  if (isLoading) return h('div', {className: 'space-y-2'}, [0, 1, 2].map(n => h(Skeleton, {key: n, className: 'h-7 w-full'})))
  if (error) return h(ErrorState, {title: 'No list', description: error.message})
  if (!data.sessions.length) return h(EmptyState, {title: 'No chats yet', description: 'The next one shows up here.'})
  return h('div', {className: 'divide-y'}, data.sessions.map(s => h('button', {
    key: s.id, onClick: () => host.openSession(s.id).catch(() => {}), className: 'flex w-full items-baseline gap-2 rounded-md px-2 py-1.5 text-left hover:bg-(--chrome-action-hover)'
  }, h('span', {className: 'min-w-0 flex-1 truncate'}, s.title || s.preview || 'Untitled'),
    h('span', {className: 'shrink-0 text-[0.6875rem] text-(--ui-text-quaternary)'}, `${s.message_count} · ${relativeTime(s.started_at * 1000)}`))))
}

function Page() {
  const [tasks, setTasks] = useState(START), [query, setQuery] = useState(''), [draft, setDraft] = useState(''), [sort, setSort] = useState('due'), [quiet, setQuiet] = useState(false)
  const {resolvedMode} = useTheme()
  const gateway = useValue(host.state.gateway)
  const shown = useMemo(() => tasks.filter(t => t.title.toLowerCase().includes(query.toLowerCase())).sort((a, b) => String(a[sort]).localeCompare(String(b[sort]))), [tasks, query, sort])
  const change = (next, id = next.id) => setTasks(all => next ? all.map(t => t.id === id ? next : t) : all.filter(t => t.id !== id))
  const add = e => {
    e.preventDefault()
    if (!draft.trim()) return
    setTasks(all => [...all, {id: Date.now(), title: draft.trim(), tag: 'writing', done: false, due: 'Fri', share: 0}])
    setDraft('')
  }
  return h('div', {className: 'mx-auto flex h-full w-full max-w-3xl flex-col gap-4'},
    h('div', {className: 'flex flex-wrap items-center justify-between gap-2'},
      h('p', {className: 'text-sm text-(--ui-text-secondary)'}, 'You have ', h('strong', null, tasks.filter(t => !t.done).length), ' open tasks. The server is ', h('code', null, gateway), ` and the window is ${resolvedMode}.`),
      h('div', {className: 'flex items-center gap-2'}, h('span', {className: 'text-xs text-(--ui-text-tertiary)'}, 'Quiet'), h(Switch, {checked: quiet, onCheckedChange: setQuiet, 'aria-label': 'Quiet'}))),
    h('div', {className: 'grid grid-cols-1 gap-3 sm:grid-cols-3'},
      h(Card, {label: 'Open', value: tasks.filter(t => !t.done).length, note: 'of ' + tasks.length + ' in all', icon: 'checklist'}),
      h(Card, {label: 'Words', value: compactNumber(12840), note: 'written in this week, more than in the last one', icon: 'edit'}),
      h(Card, {label: 'Streak', value: '4 days', note: '가장 긴 기록은 9일', icon: 'flame'})),
    h(Tabs, {defaultValue: 'tasks'},
      h('div', {className: 'mb-2 flex flex-wrap items-center gap-2'},
        h(TabsList, {}, h(TabsTrigger, {value: 'tasks'}, 'Tasks'), h(TabsTrigger, {value: 'chats'}, 'Chats')),
        h('div', {className: 'ml-auto flex items-center gap-2'},
          h(SearchField, {value: query, onChange: setQuery, placeholder: 'Filter', 'aria-label': 'Filter tasks'}),
          h(Select, {value: sort, onValueChange: setSort}, h(SelectTrigger, {'aria-label': 'Sort'}, h(SelectValue, {placeholder: 'Sort'})),
            h(SelectContent, {}, h(SelectItem, {value: 'due'}, 'By day'), h(SelectItem, {value: 'title'}, 'By name'))))),
      h(TabsContent, {value: 'tasks'},
        h('ul', {className: 'space-y-0.5'}, shown.map(task => h(Task, {key: task.id, task, change}))),
        !shown.length && h(EmptyState, {title: 'Nothing here', description: 'No task has these words.'}),
        h('form', {onSubmit: add, className: 'mt-2 flex gap-2 border-t border-(--ui-stroke-tertiary) pt-3'},
          h(Input, {value: draft, onChange: e => setDraft(e.target.value), placeholder: 'Add a task and press Enter', className: 'flex-1'}),
          h(Button, {type: 'submit', disabled: !draft.trim()}, 'Add'))),
      h(TabsContent, {value: 'chats'}, h(Chats))),
    h('div', {className: 'flex flex-wrap items-center gap-2 text-xs text-(--ui-text-tertiary)'},
      h(Kbd, {}, 'Ctrl'), h(Kbd, {}, 'Alt'), h(Kbd, {}, 'P'), 'opens this page.',
      h(CopyButton, {text: shown.map(t => t.title).join('\n'), label: 'Copy the list'}),
      h(Dialog, {}, h(DialogTrigger, {asChild: true}, h(Button, {variant: 'outline', size: 'sm'}, 'Note…')),
        h(DialogContent, {}, h(DialogTitle, {}, 'A note for the week'), h(Textarea, {rows: 4, placeholder: 'What matters most?', 'aria-label': 'Note'}),
          h(DialogFooter, {}, h(Button, {variant: 'secondary'}, 'Later'), h(Button, {}, 'Keep'))))))
}

function Status() {
  const usage = useValue(host.state.focusedUsage), busy = useValue(host.state.busy)
  return h(Popover, {},
    h(PopoverTrigger, {asChild: true}, h('button', {className: 'flex h-6 items-center gap-1.5 rounded px-1.5 text-[0.6875rem] hover:bg-(--chrome-action-hover)'},
      h(StatusDot, {tone: busy ? 'warn' : 'good'}), '2 tasks today')),
    h(PopoverContent, {side: 'top', className: 'w-64 gap-2 text-xs'},
      h('div', {className: 'font-medium'}, 'Today'),
      h('dl', {className: 'grid grid-cols-[auto_1fr] gap-x-3 gap-y-1 text-(--ui-text-secondary)'},
        h('dt', null, 'Tasks'), h('dd', {className: 'text-right'}, '2 of 3'), h('dt', null, 'Context'), h('dd', {className: 'text-right'}, usage ? `${usage.context_percent ?? 0}%` : '–')),
      h(Button, {size: 'sm', onClick: () => host.navigate('/planner')}, h(icons.ArrowRight, {size: 14}), 'Open the planner')))
}

export default {
  id: 'planner',
  name: 'Planner',
  register(ctx) {
    ctx.registerMany([
      {id: 'page', area: 'routes', title: 'Planner', data: {path: '/planner'}, render: () => h(Page)},
      {id: 'nav', area: 'sidebar.nav', title: 'Planner', data: {path: '/planner', codicon: 'checklist'}},
      {id: 'status', area: 'statusBar.right', render: () => h(Status)},
      {id: 'hint', area: 'statusBar.left', data: {label: 'Focus time', detail: '25 min', icon: h(Codicon, {name: 'watch', size: 12}), onSelect: () => host.notify({message: 'Started'})}},
      {id: 'open', area: 'palette', title: 'Open the planner', data: {run: () => host.navigate('/planner'), keywords: ['tasks']}},
      {id: 'key', area: 'keybinds', title: 'Planner', data: {defaults: ['mod+alt+p'], run: () => host.navigate('/planner')}}
    ])
  }
}
