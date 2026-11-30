/** Entry for the real app: the Rust server renders resources/views/app.html and Inertia takes over. */
import '../css/app.css'
import { createInertiaApp } from '@inertiajs/vue3'
import { createApp, createSSRApp, h, type DefineComponent } from 'vue'

const pages = import.meta.glob<DefineComponent>('./pages/**/*.vue')

createInertiaApp({
  defaults: {
    // Page changes animate the content area (see `view-transition` in app.css). Partial
    // reloads, polls and form posts that keep state swap instantly.
    visitOptions: (_href, options) => {
      const navigation = (options.method ?? 'get') === 'get' && !options.only?.length && !options.preserveState
      return navigation ? { viewTransition: true } : {}
    },
  },
  resolve: (name) => {
    const page = pages[`./pages/${name}.vue`]
    if (!page) throw new Error(`No page component "${name}"`)
    return page()
  },
  setup({ el, App, props, plugin }) {
    // Hydrate markup the SSR server rendered; otherwise render from scratch.
    const create = el?.hasAttribute('data-server-rendered') ? createSSRApp : createApp
    create({ render: () => h(App, props) })
      .use(plugin)
      .mount(el)
  },
})
