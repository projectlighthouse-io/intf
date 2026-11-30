<script setup lang="ts">
/**
 * ⌘K palette: find a machine, act on it, or jump to a page. Machines come from the optional
 * `palette` prop, loaded the first time the palette opens. Arrow keys move, Enter opens.
 */
import { router, usePage } from '@inertiajs/vue3'
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from 'vue'
import Icon from './Icon.vue'
import StatusDot from './StatusDot.vue'
import type { IconName } from './icons'
import type { PaletteMachine, SharedProps } from '../types/shared'
import { useShared } from '../lib/shared'

const props = defineProps<{ pool?: string }>()
const emit = defineEmits<{ close: [] }>()

const page = usePage<SharedProps>()
const shared = useShared()
const query = ref('')
const active = ref(0)
const input = ref<HTMLInputElement>()
const list = ref<HTMLElement>()

interface Item {
  section: 'Machines' | 'Actions' | 'Go to'
  label: string
  href: string
  method?: 'post'
  icon?: IconName
  machine?: PaletteMachine
  hint?: string
  danger?: boolean
}

const machines = computed(() => page.props.palette ?? [])
const q = computed(() => query.value.trim().toLowerCase())
const matches = computed(() => (q.value ? machines.value.filter((m) => m.name.toLowerCase().includes(q.value) || m.mesh_ip.startsWith(q.value)) : machines.value).slice(0, 5))

const pages = computed(() => {
  const base = props.pool ? `/pools/${props.pool}` : null
  return [
    base && { label: 'Add machine', href: `${base}/machines/create`, hint: 'G then A' },
    base && { label: 'Machines', href: base, hint: 'G then M' },
    base && { label: 'Network', href: `${base}/network`, hint: 'G then N' },
    base && { label: 'Activity', href: `${base}/activity`, hint: 'G then L' },
    base && { label: 'Pool settings', href: `${base}/settings`, hint: 'G then S' },
    { label: 'Your account', href: '/account' },
  ].filter((p) => !!p)
})

const items = computed<Item[]>(() => {
  const out: Item[] = matches.value.map((m) => ({ section: 'Machines', label: m.name, href: machineUrl(m), machine: m }))
  const top = q.value ? matches.value[0] : undefined
  if (top) {
    const url = machineUrl(top)
    if (shared.value.team?.can_open_terminals) out.push({ section: 'Actions', label: `Open terminal on ${top.name}`, href: `${url}/terminal`, icon: 'terminal' })
    out.push({ section: 'Actions', label: `Edit ${top.name}`, href: `${url}/edit`, icon: 'edit' })
    if (top.hub_name) out.push({ section: 'Actions', label: `Ping ${top.name} from ${top.hub_name}`, href: `${url}/ping`, icon: 'ping' })
    out.push(
      { section: 'Actions', label: `Restart agent on ${top.name}`, href: `${url}/agent/restart`, method: 'post', icon: 'rotate' },
      { section: 'Actions', label: `Remove ${top.name}…`, href: `${url}/remove`, icon: 'trash', danger: true },
    )
  }
  // "Add machine" always stays: it's the most common way out of a search with no result.
  const go = pages.value.filter((p, i) => i === 0 || !q.value || p.label.toLowerCase().includes(q.value))
  out.push(...go.map((p) => ({ section: 'Go to' as const, ...p })))
  return out
})

function machineUrl(m: PaletteMachine): string {
  return `/pools/${m.pool_uuid}/machines/${m.uuid}`
}

/** Splits a label around the first match of the query, so the match can be bold. */
function parts(label: string): [string, string, string] {
  const i = q.value ? label.toLowerCase().indexOf(q.value) : -1
  if (i < 0) return [label, '', '']
  return [label.slice(0, i), label.slice(i, i + q.value.length), label.slice(i + q.value.length)]
}

function open(item: Item) {
  emit('close')
  if (item.method === 'post') router.post(item.href, {}, { preserveScroll: true })
  else router.visit(item.href)
}

function onKey(e: KeyboardEvent) {
  if (e.key === 'Escape') {
    emit('close')
  } else if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
    e.preventDefault()
    const n = items.value.length
    active.value = (active.value + (e.key === 'ArrowDown' ? 1 : n - 1)) % n
    nextTick(() => list.value?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: 'nearest' }))
  } else if (e.key === 'Enter') {
    const item = items.value[active.value]
    if (item) {
      e.preventDefault()
      open(item)
    }
  }
}

watch(query, () => (active.value = 0))

onMounted(() => {
  input.value?.focus()
  document.addEventListener('keydown', onKey)
  if (!page.props.palette) router.reload({ only: ['palette'] })
})
onUnmounted(() => document.removeEventListener('keydown', onKey))
</script>

<template>
  <div class="backdrop" @click.self="emit('close')">
    <div role="dialog" aria-modal="true" aria-label="Command palette" class="dialog">
      <div class="search">
        <Icon name="search" :size="16" class="muted-icon" />
        <input
          ref="input"
          v-model="query"
          aria-label="Search machines and actions"
          role="combobox"
          aria-expanded="true"
          aria-controls="palette-list"
          autocomplete="off"
          spellcheck="false"
        />
        <span class="mono key">esc</span>
      </div>
      <div id="palette-list" ref="list" role="listbox" class="list">
        <template v-for="(item, i) in items" :key="item.href">
          <div v-if="i === 0 || items[i - 1]?.section !== item.section" class="lbl section" :class="{ first: i === 0 }">{{ item.section }}</div>
          <a
            :href="item.href"
            role="option"
            :aria-selected="i === active"
            class="item"
            :class="{ active: i === active, danger: item.danger }"
            @click.prevent="open(item)"
            @mousemove="active = i"
          >
            <StatusDot v-if="item.machine" :tone="item.machine.online ? 'ok' : 'warn'" />
            <Icon v-else-if="item.icon" :name="item.icon" :size="14" />
            <span class="grow">{{ parts(item.label)[0] }}<span class="strong">{{ parts(item.label)[1] }}</span>{{ parts(item.label)[2] }}</span>
            <span v-if="item.machine" class="mono ip">{{ item.machine.mesh_ip }}</span>
            <span v-if="item.machine && i === active" class="mono key">↵</span>
            <span v-if="item.hint" class="mono hint">{{ item.hint }}</span>
          </a>
        </template>
      </div>
      <div class="foot">
        <span><span class="mono k">↑↓</span> move</span>
        <span><span class="mono k">↵</span> open</span>
        <span><span class="mono k">esc</span> close</span>
      </div>
    </div>
  </div>
</template>

<style scoped>
.backdrop {
  position: fixed;
  inset: 0;
  z-index: 10;
  overflow: auto;
  background: rgba(21, 23, 21, 0.32);
  display: flex;
  justify-content: center;
  align-items: flex-start;
  padding: 96px 16px 24px;
}

.dialog {
  width: 100%;
  max-width: 600px;
  background: var(--white);
  border: 1px solid var(--line-strong);
  border-radius: 12px;
  box-shadow: 0 24px 48px -12px rgba(21, 23, 21, 0.25);
  overflow: hidden;
}

.search {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 0 16px;
  height: 52px;
  border-bottom: 1px solid var(--line);
}

.muted-icon {
  color: var(--muted);
}

.search input {
  flex: 1;
  border: 0;
  outline: none;
  font: inherit;
  font-size: 15px;
  color: var(--ink);
  background: transparent;
}

.key {
  font-size: 11px;
  border: 1px solid var(--line);
  border-radius: 4px;
  padding: 1px 5px;
  color: var(--muted);
}

.list {
  padding: 8px;
  max-height: 420px;
  overflow: auto;
}

.section {
  padding: 12px 10px 4px;
}

.section.first {
  padding-top: 8px;
}

.item {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 8px 10px;
  border-radius: var(--radius);
}

/* Ring drawn with shadows, not a border, so moving the selection never shifts rows. */
.item.active {
  box-shadow: inset 0 0 0 1.5px var(--accent), 0 0 0 3px var(--accent-soft);
}

.item.danger {
  color: var(--danger-text);
}

.grow {
  flex: 1;
}

.strong {
  font-weight: 500;
}

.ip,
.hint {
  font-size: 12px;
  color: var(--muted);
}

.hint {
  font-size: 11px;
}

.foot {
  display: flex;
  gap: 16px;
  padding: 10px 16px;
  border-top: 1px solid var(--line);
  background: var(--tint);
  font-size: 12px;
  color: var(--muted);
  flex-wrap: wrap;
}

.k {
  border: 1px solid var(--line);
  border-radius: 4px;
  padding: 0 4px;
  background: var(--white);
}
</style>
