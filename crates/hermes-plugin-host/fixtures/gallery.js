// What plugins draw with: a style sheet of their own, inline styles, the icons, shapes, a table, markdown and every
// kind of field. Our own fixture for looking at, it copies no plugin.
import React, {useEffect, useRef, useState} from 'react'
import {
  Badge, Button, Codicon, ColorSwatches, ConfirmDialog, ContextMenu, ContextMenuContent, ContextMenuItem, ContextMenuTrigger, DisclosureCaret, GlyphSpinner, KbdGroup,
  Loader, LogView, MessageTextContent, PanelPill, PROFILE_SWATCHES, SegmentedControl, Separator, StatusDot, ToggleRow, Tooltip, TooltipContent, TooltipTrigger, icons, profileColor
} from '@hermes/plugin-sdk'
const h = React.createElement

const CSS = `
.gal { --gal-line: color-mix(in srgb, var(--ui-accent) 35%, transparent); display: flex; flex-direction: column; gap: 18px; }
.gal h2 { font-size: 13px; font-weight: 600; margin: 0 0 6px; color: var(--ui-text-secondary); }
.gal-grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(170px, 1fr)); gap: 10px; }
.gal-tile { padding: 10px 12px; border: 1px solid var(--gal-line); border-radius: 10px; background: var(--ui-bg-elevated); cursor: pointer; }
.gal-tile:hover { background: var(--chrome-action-hover); }
.gal-tile .name { font-weight: 600; font-size: 12px; }
.gal-tile > small { color: var(--ui-text-tertiary); font-size: 11px; }
.gal-tile.on { border-color: var(--ui-accent); box-shadow: 0 2px 8px rgb(0 0 0 / 12%); }
.gal-label { display: grid; grid-template-columns: 84px 1fr auto; gap: 6px 12px; align-items: center; font-size: 12px; }
.gal table { width: 100%; border-collapse: collapse; font-size: 12px; }
.gal td, .gal th { padding: 5px 8px; border-bottom: 1px solid var(--ui-stroke-tertiary); text-align: left; }
.gal td:last-child, .gal th:last-child { text-align: right; font-variant-numeric: tabular-nums; }
@media (max-width: 700px) { .gal h2 { color: var(--ui-red); } }
`
const ROWS = [['Seoul', '맑음', 3, 71], ['Osaka', 'Rain in the evening', 9, 88], ['Lisbon', 'Clear', 16, 54]]
const ICONS = ['add', 'close', 'check', 'search', 'refresh', 'trash', 'edit', 'copy', 'link-external', 'settings-gear', 'folder', 'file', 'git-branch', 'graph', 'calendar',
  'history', 'bell', 'lock', 'eye', 'play', 'debug-pause', 'unmute', 'mute', 'flame', 'beaker', 'hubot', 'sparkle', 'cloud-download', 'terminal', 'made-up-name']
const TEXT = 'A **note** with `code`, a [link](https://example.org/a) and a list:\n\n- one\n- 둘\n\n![picture](https://example.org/p.png)'

const Part = ({title, children}) => h('section', null, h('h2', null, title), children)

function Tiles() {
  const [on, set] = useState('Row')
  return h('div', {className: 'gal-grid'}, ['Row', 'Column', '타일', 'Overflow with a very long name that cannot fit'].map(name =>
    h('div', {key: name, className: 'gal-tile' + (name === on ? ' on' : ''), onClick: () => set(name)},
      h('div', {className: 'name', style: {overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap'}}, name), h('small', null, name === on ? 'chosen' : 'choose'))))
}

function Fields() {
  const [level, setLevel] = useState(40), [tone, setTone] = useState('b'), [on, setOn] = useState(true), [text, setText] = useState('Type here'), [color, setColor] = useState(PROFILE_SWATCHES[4])
  const field = useRef(null)
  return h('div', {className: 'gal-label'},
    h('span', null, 'Level'), h('input', {type: 'range', min: 0, max: 100, step: 5, value: level, onChange: e => setLevel(+e.target.value), 'aria-label': 'Level'}), h('b', null, level + '%'),
    h('span', null, 'Bar'), h('progress', {max: 100, value: level}), h('span', null, '진행'),
    h('span', null, 'Choice'), h('div', {style: {display: 'flex', gap: 14}}, ['a', 'b', 'c'].map(v => h('label', {key: v, style: {display: 'flex', gap: 5, alignItems: 'center'}},
      h('input', {type: 'radio', name: 'tone', checked: tone === v, onChange: () => setTone(v)}), 'Tone ' + v))), h('span', null, tone),
    h('span', null, 'Text'), h('input', {ref: field, value: text, onChange: e => setText(e.target.value.toUpperCase()), onKeyDown: e => {if (e.key === 'Escape') setText('')}}),
    h(Button, {size: 'sm', variant: 'secondary', onClick: () => {setText(''); field.current.focus()}}, 'Clear'),
    h('span', null, 'Switch'), h(SegmentedControl, {value: on ? 'on' : 'off', onChange: v => setOn(v === 'on'), options: [{id: 'on', label: 'On'}, {id: 'off', label: 'Off'}]}), h(StatusDot, {tone: on ? 'good' : 'bad'}),
    h('span', null, 'Colour'), h(ColorSwatches, {swatches: PROFILE_SWATCHES.slice(0, 8), value: color, onChange: setColor, clearLabel: 'None'}), h('span', {style: {color: color ?? undefined}}, '●'))
}

// A log that follows its newest line until the reader scrolls up, and a list that brings its row into view.
function Scrolling() {
  const [lines, add] = useState(12), [row, pick] = useState(0)
  const log = useRef(null), chosen = useRef(null)
  useEffect(() => {log.current.scrollTop = log.current.scrollHeight}, [lines])
  useEffect(() => {if (row) chosen.current?.scrollIntoView({block: 'nearest'})}, [row])
  const button = (label, onClick) => h(Button, {size: 'sm', variant: 'secondary', onClick}, label)
  return h('div', {className: 'grid grid-cols-2 gap-3 text-xs'},
    h('div', null, h('pre', {ref: log, className: 'h-24 overflow-y-auto rounded border p-2 font-mono'}, Array.from({length: lines}, (_, i) => 'line ' + (i + 1)).join('\n')), button('Add lines', () => add(n => n + 3))),
    h('div', null, h('ul', {className: 'h-24 overflow-y-auto rounded border p-1'}, Array.from({length: 20}, (_, i) =>
      h('li', {key: i, ref: i === row ? chosen : undefined, className: 'rounded px-2 py-0.5' + (i === row ? ' bg-(--ui-row-active-background)' : '')}, '항목 ' + (i + 1)))), button('Further down', () => pick(n => (n + 7) % 20))))
}

function Gallery() {
  const [open, setOpen] = useState(false), [ask, setAsk] = useState(false), [note, setNote] = useState('right click me')
  return h('div', {className: 'gal'}, h('style', null, CSS),
    h(Part, {title: 'Tiles from a style sheet'}, h(Tiles)),
    h(Part, {title: 'Fields'}, h(Fields)),
    h(Part, {title: 'Icons and shapes'},
      h('div', {className: 'flex flex-wrap gap-2.5 text-(--ui-text-secondary)'}, ICONS.map(name => h(Codicon, {key: name, name, size: 18, title: name})), h(icons.Trash2, {size: 18, className: 'text-destructive'}), h(GlyphSpinner)),
      h('div', {className: 'mt-3 flex items-end gap-4'},
        h('svg', {viewBox: '0 0 120 40', width: 180, height: 60, fill: 'none'},
          h('defs', null, h('linearGradient', {id: 'fade'}, h('stop', {offset: 0, stopColor: 'var(--ui-accent)'}), h('stop', {offset: 1, stopColor: 'transparent'}))),
          h('path', {d: 'M0 32 L20 20 L40 26 L60 8 L80 16 L100 4 L120 12 V40 H0 Z', fill: 'var(--ui-accent)', opacity: 0.15}),
          h('polyline', {points: '0,32 20,20 40,26 60,8 80,16 100,4 120,12', stroke: 'var(--ui-accent)', strokeWidth: 2, strokeLinecap: 'round'}),
          h('circle', {cx: 100, cy: 4, r: 3, fill: 'var(--ui-red)'})),
        h('svg', {viewBox: '0 0 36 36', className: 'size-14 text-(--ui-green)'},
          h('circle', {cx: 18, cy: 18, r: 15, fill: 'none', stroke: 'currentColor', strokeOpacity: 0.2, strokeWidth: 4}),
          h('circle', {cx: 18, cy: 18, r: 15, fill: 'none', stroke: 'currentColor', strokeWidth: 4, strokeDasharray: '66 94', transform: 'rotate(-90 18 18)'})),
        h('div', {style: {width: 90, height: 44, borderRadius: 8, background: 'linear-gradient(90deg, #ff7a45, #7c5cff)'}}),
        h('div', {className: 'relative h-11 w-24 rounded-md bg-(--ui-bg-secondary)'}, h('span', {className: 'absolute right-1 top-1 rounded-full bg-destructive px-1.5 text-[0.625rem] text-white'}, '3'), h('span', {className: 'absolute bottom-1 left-2 text-xs'}, 'corner')))),
    h(Part, {title: 'Table'}, h('table', null, h('thead', null, h('tr', null, ['City', 'Sky', '°C', 'Humidity'].map(t => h('th', {key: t}, t)))),
      h('tbody', null, ROWS.map(r => h('tr', {key: r[0], className: 'hover:bg-(--ui-row-hover-background)'}, r.map((v, i) => h('td', {key: i}, i === 3 ? v + '%' : v)))), h('tr', null, h('td', {colSpan: 3}, 'All cities'), h('td', null, '71%'))))),
    h(Part, {title: 'Scrolling'}, h(Scrolling)),
    h(Part, {title: 'Text'},
      h('p', {className: 'leading-relaxed'}, 'A sentence with ', h('b', null, 'weight'), ', ', h('em', null, 'emphasis'), ', ', h('code', null, 'code'), ', a ', h('a', {href: 'https://example.org/'}, 'link'), ', a ', h(Badge, {variant: 'outline'}, 'badge'), ' and ', h('span', {className: 'text-amber-500 underline'}, 'colour'), '. 한국어 문장도 같은 줄에서 자연스럽게 이어져요.'),
      h(MessageTextContent, {text: TEXT}),
      h(LogView, {className: 'mt-2 max-h-24'}, '$ run --all\n  3 files\n  ' + 'wide '.repeat(40)),
      h('div', {className: 'mt-2 line-clamp-2 text-xs uppercase tracking-wide text-(--ui-text-tertiary)'}, 'Two lines at most. '.repeat(30))),
    h(Part, {title: 'Parts of the SDK'},
      h('div', {className: 'flex flex-wrap items-center gap-2'}, ['default', 'secondary', 'outline', 'ghost', 'destructive', 'link'].map(v => h(Button, {key: v, variant: v, size: 'sm', onClick: () => v === 'destructive' && setAsk(true)}, v)),
        h(KbdGroup, {keys: ['Ctrl', 'K']}), h(PanelPill, {tone: 'warn'}, 'waiting'), h('span', {style: {color: profileColor('work')}}, 'work')),
      h('details', {className: 'mt-2'}, h('summary', null, 'More'), h('p', {className: 'pl-4 text-xs'}, 'Hidden until it is opened.')),
      h('button', {onClick: () => setOpen(!open), className: 'mt-2 flex items-center gap-1 text-xs'}, h(DisclosureCaret, {open}), 'Own disclosure'), open && h(Loader, {}),
      h(Separator, {className: 'my-2'}),
      h(ToggleRow, {label: 'A setting', description: 'With a line that says what it does.', checked: open, onChange: setOpen}),
      h(ContextMenu, {}, h(ContextMenuTrigger, {asChild: true}, h('div', {className: 'rounded border border-dashed p-3 text-center text-xs'}, note)),
        h(ContextMenuContent, {}, h(ContextMenuItem, {onSelect: () => setNote('chosen')}, 'Choose'), h(ContextMenuItem, {disabled: true}, 'Not now')))),
    h(ConfirmDialog, {open: ask, onClose: () => setAsk(false), onConfirm: () => {throw Error('It did not work this time')}, destructive: true, title: 'Delete it?', description: 'This cannot be undone.', confirmLabel: 'Delete'}))
}

export default {
  id: 'gallery',
  name: 'Gallery',
  register(ctx) {
    ctx.registerMany([
      {id: 'page', area: 'routes', title: 'Gallery', data: {path: '/gallery'}, render: () => h(Gallery)},
      {id: 'nav', area: 'sidebar.nav', title: 'Gallery', data: {path: '/gallery', codicon: 'symbol-color'}},
      {id: 'pane', area: 'panes', title: 'Gallery at the side', render: () => h(Gallery)}
    ])
  }
}
