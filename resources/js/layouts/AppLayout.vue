<script setup lang="ts">
/**
 * Layout for signed-in pages: top bar, optional pool tabs, centred content, commit footer.
 * Pages put their content in the default slot; overlays (palette, dialogs) go in `overlay`.
 */
import { Head, router, usePage } from '@inertiajs/vue3'
import { computed, onMounted, onUnmounted, ref } from 'vue'
import AppHeader from '../components/AppHeader.vue'
import CommandPalette from '../components/CommandPalette.vue'
import CommitFooter from '../components/CommitFooter.vue'
import PoolSwitcher from '../components/PoolSwitcher.vue'
import PoolTabs, { type PoolTab } from '../components/PoolTabs.vue'
import { closePalette, openPalette, paletteOpen } from '../lib/palette'
import type { SharedProps } from '../types/shared'

const props = defineProps<{
  title: string
  /** Pool uuid; when set, the pool tabs are shown. */
  pool?: string
  tab?: PoolTab
  /** Content width; `narrow` is for focused pages like setup. */
  width?: 'normal' | 'narrow'
}>()

const shared = computed(() => usePage<SharedProps>().props)
const switching = ref(false)

/** "G then A" style jumps; only for the current pool, never while typing in a field. */
const jumps: Record<string, string> = { a: '/machines/create', m: '', n: '/network', r: '/rules', l: '/activity', s: '/settings' }
let pendingG = 0

function typing(e: KeyboardEvent): boolean {
  const el = e.target as HTMLElement | null
  return !!el && (el.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(el.tagName) || !!el.closest('.xterm'))
}

function onKey(e: KeyboardEvent) {
  if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') {
    e.preventDefault()
    paletteOpen.value ? closePalette() : openPalette()
    return
  }
  if (typing(e) || e.metaKey || e.ctrlKey || e.altKey || paletteOpen.value) return
  const key = e.key.toLowerCase()
  if (key === 'g') {
    pendingG = Date.now()
  } else if (props.pool && pendingG && Date.now() - pendingG < 1000 && key in jumps) {
    pendingG = 0
    router.visit(`/pools/${props.pool}${jumps[key]}`)
  }
}

onMounted(() => document.addEventListener('keydown', onKey))
onUnmounted(() => {
  document.removeEventListener('keydown', onKey)
  closePalette()
})
</script>

<template>
  <Head :title="title" />
  <div class="page">
    <AppHeader
      :team="shared.team"
      :user="shared.user"
      :unread="shared.unread_notifications"
      :pool="pool"
      @search="openPalette()"
      @switch-pool="switching = true"
    />
    <PoolTabs v-if="pool && tab" :pool="pool" :active="tab" />
    <main class="vt-page" :class="width ?? 'normal'">
      <slot />
    </main>
    <CommitFooter :commit="shared.commit" />
    <slot name="overlay" />
    <PoolSwitcher v-if="switching && shared.team" :team="shared.team.name" :pools="shared.pools" :current="pool" @close="switching = false" />
    <CommandPalette v-if="paletteOpen" :pool="pool" @close="closePalette()" />
  </div>
</template>

<style scoped>
.page {
  min-height: 100vh;
  display: flex;
  flex-direction: column;
}

main {
  width: 100%;
  box-sizing: border-box;
  max-width: var(--content);
  margin: 0 auto;
  padding: 24px;
}
</style>
