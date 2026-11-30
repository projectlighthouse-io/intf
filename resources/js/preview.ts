/**
 * Preview: renders any page with sample data, no backend needed. Open /preview.html for the list,
 * or /preview.html#Main for one screen. Links between pages work by URL.
 */
import '../css/app.css'
import { createInertiaApp, router } from '@inertiajs/vue3'
import { createApp, h, nextTick, type DefineComponent } from 'vue'
import { pinClock } from './lib/clock'
import { NOW } from './preview/fixtures'
import Index from './preview/Index.vue'
import { screens, shared } from './preview/screens'

const pages = import.meta.glob<DefineComponent>('./pages/**/*.vue')
const params = new URLSearchParams(location.search)
/** The preview's own address; pages keep it so reloads and relative assets still work. */
const entry = location.pathname
// #Main, or ?screen=Main for the pixel-diff tooling.
const screen = screens.find((s) => s.key === (params.get('screen') ?? location.hash.slice(1)))
addEventListener('hashchange', () => location.reload())

pinClock(NOW)

// Pages put their real URL in the address bar (e.g. after closing a dialog). The preview can't
// load those, so keep its own address and let the page's state through.
for (const name of ['pushState', 'replaceState'] as const) {
  const original = history[name].bind(history)
  history[name] = (state: unknown, title: string) => original(state, title, location.href)
}

if (!screen) {
  createApp(Index, { screens }).mount('#app')
} else {
  // No server here: a visit to a URL some screen is served at opens that screen; anything
  // else (a save, a page the preview doesn't have) shows a note and stays put.
  router.on('before', (event) => {
    const { url, method } = event.detail.visit
    go(url.pathname, method)
    return false
  })

  // Plain <a href="/…"> links (not Inertia Links, not ones a page handled) would leave the preview.
  document.addEventListener('click', (e) => {
    if (e.defaultPrevented || e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey) return
    const a = (e.target as HTMLElement).closest?.('a')
    const href = a?.getAttribute('href')
    if (!a || !href || href.startsWith('#') || a.target === '_blank') return
    const url = new URL(href, location.href)
    if (url.origin !== location.origin && !href.startsWith('/')) return
    e.preventDefault()
    go(href.startsWith('/') ? url.pathname : href, 'get')
  })

  mountBar()

  void createInertiaApp({
    page: {
      component: screen.component,
      props: { ...(screen.shared ?? shared), ...screen.props },
      // The real URL is screen.url; the preview keeps its own so the address bar stays loadable.
      url: `${entry}${location.search}${location.hash}`,
      version: null,
    } as never,
    resolve: (name) => {
      const page = pages[`./pages/${name}.vue`]
      if (!page) throw new Error(`No page component "${name}"`)
      return page()
    },
    setup({ el, App, props, plugin }) {
      createApp({ render: () => h(App, props) })
        .use(plugin)
        .mount(el)
    },
  }).then(() => setTimeout(() => void applyDesignState(screen.fill ?? [], screen.focus), 50))
}

/** Type values into fields and focus one, so a screen looks like the design's frozen moment. */
async function applyDesignState(fill: Array<[string, string]>, focus?: string) {
  for (const [selector, value] of fill) {
    const [css, nth] = selector.split(' >> nth=')
    const el = document.querySelectorAll<HTMLInputElement>(css ?? '')[Number(nth ?? 0)]
    if (!el) continue
    if (value === '@click' || el.type === 'checkbox') {
      el.click()
    } else {
      // A trailing newline means "then press Enter", e.g. to add a label chip.
      el.value = value.replace(/\n$/, '')
      el.dispatchEvent(new Event('input', { bubbles: true }))
      if (value.endsWith('\n')) el.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }))
    }
    await nextTick()
  }
  await nextTick()
  if (focus) document.querySelector<HTMLElement>(focus)?.focus({ preventScroll: true })
}

/** Opens the screen served at `path`, or says why nothing happened. */
function go(path: string, method: string) {
  // Sign-in forms walk through the flow as the real server would redirect.
  const flow: Record<string, string> = {
    '/logout': 'Login',
    '/login': 'TwoFactor',
    '/two-factor/challenge': 'Main',
    '/register': 'VerifyEmail',
    '/reset-password': 'Login',
  }
  if (method !== 'get' && flow[path]) return void (location.hash = flow[path])
  if (path === '/forgot-password' && method !== 'get') return note('Preview: a reset link would be emailed.')
  if (method !== 'get') return note('Preview only: nothing is saved.')
  const next = screens.find((s) => s.url === (path === '/' ? screens[0]!.url : path))
  if (next) location.hash = next.key
  else note(`Not in the preview: ${path}`)
}

let noteTimer = 0
function note(text: string) {
  const el = document.getElementById('preview-note')!
  el.textContent = text
  el.hidden = false
  clearTimeout(noteTimer)
  noteTimer = window.setTimeout(() => (el.hidden = true), 2400)
}

/** A small bar to get back: the viewer may not show browser controls. */
function mountBar() {
  const bar = document.createElement('div')
  bar.className = 'preview-bar'
  bar.innerHTML =
    '<button type="button" data-act="back">← Back</button><a href="#">All screens</a><span id="preview-note" role="status" hidden></span>'
  bar.querySelector('[data-act=back]')!.addEventListener('click', () => history.back())
  document.body.append(bar)
}
