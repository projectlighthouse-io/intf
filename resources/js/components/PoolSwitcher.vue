<script setup lang="ts">
/** Dropdown under the team name: the team's pools, the current one ringed, and "New pool". */
import { Link } from '@inertiajs/vue3'
import { onMounted, onUnmounted, ref } from 'vue'
import Icon from './Icon.vue'
import StatusDot from './StatusDot.vue'
import type { SharedPoolLink } from '../types/shared'

defineProps<{ team: string; pools: SharedPoolLink[]; current?: string }>()
const emit = defineEmits<{ close: [] }>()
const panel = ref<HTMLElement>()

function onKey(e: KeyboardEvent) {
  if (e.key === 'Escape') emit('close')
}

onMounted(() => {
  document.addEventListener('keydown', onKey)
  panel.value?.querySelector<HTMLElement>('a')?.focus({ preventScroll: true })
})
onUnmounted(() => document.removeEventListener('keydown', onKey))
</script>

<template>
  <div class="scrim" @click.self="emit('close')">
    <div class="anchor" @click.self="emit('close')">
      <div ref="panel" role="dialog" aria-label="Switch pool" class="panel">
        <div class="pools">
          <div class="lbl head">{{ team }} · pools</div>
          <Link
            v-for="p in pools"
            :key="p.uuid"
            :href="`/pools/${p.uuid}`"
            class="pool"
            :class="{ current: p.uuid === current }"
            :aria-current="p.uuid === current ? 'page' : undefined"
            @click="emit('close')"
          >
            <span class="grow">
              <span class="name">{{ p.name }}</span>
              <span class="meta">{{ p.machine_count }} {{ p.machine_count === 1 ? 'machine' : 'machines' }} · <span class="mono">{{ p.mesh_cidr }}</span></span>
            </span>
            <Icon v-if="p.uuid === current" name="checkSmall" :size="14" class="tick" />
            <span v-else-if="p.machine_count" class="state">
              <StatusDot :tone="p.offline_count ? 'warn' : 'ok'" class="small-dot" />{{ p.offline_count ? `${p.offline_count} offline` : 'up' }}
            </span>
          </Link>
        </div>
        <Link href="/pools/create" class="new" @click="emit('close')"><Icon name="plus" :size="14" />New pool</Link>
        <p class="note">Pools have separate meshes. Machines in different pools can’t reach each other.</p>
      </div>
    </div>
  </div>
</template>

<style scoped>
.scrim {
  position: fixed;
  inset: 0;
  z-index: 10;
  background: rgba(21, 23, 21, 0.06);
}

.anchor {
  position: relative;
  max-width: var(--content);
  margin: 0 auto;
  padding: 0 24px;
  height: 100%;
}

.panel {
  position: absolute;
  top: 50px;
  left: 150px;
  width: 300px;
  background: var(--white);
  border: 1px solid var(--line-strong);
  border-radius: 12px;
  box-shadow: 0 24px 48px -12px rgba(21, 23, 21, 0.22);
  overflow: hidden;
}

.pools {
  padding: 8px;
}

.head {
  padding: 8px 10px 4px;
}

.pool {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 9px 10px;
  border-radius: var(--radius);
}

.pool:hover {
  background: var(--tint);
}

.pool.current {
  border: 1.5px solid var(--accent);
  box-shadow: 0 0 0 3px var(--accent-soft);
}

.pool:focus-visible {
  outline: 2px solid var(--accent);
  outline-offset: -2px;
}

.pool.current:focus-visible {
  outline: none;
}

.grow {
  flex: 1;
}

.name {
  display: block;
  font-weight: 500;
}

.meta {
  display: block;
  font-size: 12px;
  color: var(--muted);
}

.tick {
  color: var(--accent-text);
}

.state {
  display: flex;
  align-items: center;
  gap: 5px;
  font-size: 12px;
  color: var(--muted);
}

.small-dot {
  width: 6px;
  height: 6px;
}

.new {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 12px 18px;
  border-top: 1px solid var(--line);
  font-weight: 500;
}

.new:hover {
  background: var(--tint);
}

.note {
  margin: 0;
  padding: 0 18px 14px;
  font-size: 12px;
  color: var(--muted);
}

@media (max-width: 640px) {
  .panel {
    left: 16px;
    right: 16px;
    width: auto;
  }
}
</style>
