#!/usr/bin/env node
// Writes the built-in themes of the desktop app as JSON, from its own source:
//
//   node tools/themes.mjs ~/hermes-agent >assets/themes.json
//
// Needs Node 22.15 or later and nothing installed. Run it again for each release of Hermes Agent.
import { registerHooks } from 'node:module'
import { resolve } from 'node:path'
import { pathToFileURL } from 'node:url'

const apps = resolve(process.argv[2] ?? '', 'apps')
const file = path => pathToFileURL(resolve(apps, path)).href

registerHooks({
  resolve(name, context, next) {
    if (name === '@hermes/shared') return next(file('shared/src/theme-presets.ts'), context)
    if (name.startsWith('@hermes/shared/')) return next(file(`shared/src/${name.slice(15)}.ts`), context)
    return next(/^\.\.?\//.test(name) && !name.endsWith('.ts') ? `${name}.ts` : name, context)
  }
})

const { BUILTIN_THEME_LIST } = await import(file('desktop/src/themes/presets.ts'))

// The only thing the style sheet of a built-in theme says that this app can draw: the colour of the window canvas.
const canvas = (css = '') => [...css.matchAll(/--portal-skin-window: (#[0-9a-f]{6})/g)].map(match => match[1])

const themes = BUILTIN_THEME_LIST.map(({ name, label, description, colors, darkColors, customCSS }) => {
  const [light, dark] = canvas(customCSS)
  return {
    name,
    label,
    description,
    colors: { ...colors, window: light },
    darkColors: darkColors && { ...darkColors, window: dark }
  }
})

console.log(JSON.stringify(themes, null, 2))
