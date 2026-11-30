<script setup lang="ts">
/** Browser terminal on a machine, over the mesh. Several sessions can be open as tabs. */
import { router } from '@inertiajs/vue3'
import { computed, ref } from 'vue'
import AppLayout from '../../layouts/AppLayout.vue'
import Breadcrumbs from '../../components/Breadcrumbs.vue'
import Button from '../../components/Button.vue'
import Icon from '../../components/Icon.vue'
import StatusDot from '../../components/StatusDot.vue'
import TerminalView from '../../components/TerminalView.vue'
import { clockTime } from '../../lib/format'
import { openPalette } from '../../lib/palette'

interface Session {
  uuid: string
  machine_uuid: string
  machine_name: string
  unix_user: string
}

const props = defineProps<{
  pool: { uuid: string; name: string }
  machine: { uuid: string; name: string; mesh_ip: string }
  sessions: Session[]
  current: Session & { ws_url: string | null; started_at: string; scrollback: string }
  idle_minutes: number
}>()

const base = computed(() => `/pools/${props.pool.uuid}`)
const state = ref<'connecting' | 'open' | 'closed'>(props.current.ws_url ? 'connecting' : 'open')

function openSession(s: Session) {
  router.visit(`${base.value}/machines/${s.machine_uuid}/terminal/${s.uuid}`)
}

function disconnect() {
  router.delete(`${base.value}/machines/${props.machine.uuid}/terminal/${props.current.uuid}`)
}
</script>

<template>
  <AppLayout :title="`Terminal · ${machine.name}`" :pool="pool.uuid" tab="machines">
    <Breadcrumbs
      :items="[
        { label: pool.name, href: base },
        { label: machine.name, href: `${base}/machines/${machine.uuid}` },
        { label: 'Terminal' },
      ]"
    />
    <section class="card">
      <div class="bar">
        <div role="tablist" aria-label="Open sessions" class="tabs">
          <button
            v-for="s in sessions"
            :key="s.uuid"
            role="tab"
            :aria-selected="s.uuid === current.uuid"
            class="tab"
            :class="{ active: s.uuid === current.uuid }"
            @click="s.uuid !== current.uuid && openSession(s)"
          >
            <StatusDot />{{ s.machine_name }}<span class="mono user">{{ s.unix_user }}</span>
          </button>
          <button class="tab add" aria-label="Open another terminal" @click="openPalette()">
            <Icon name="plus" :size="14" />
          </button>
        </div>
        <div class="conn">
          <span v-if="state === 'closed'">Disconnected</span>
          <span v-else>Connected over the mesh · <span class="mono ip">{{ machine.mesh_ip }}</span></span>
          <Button variant="secondary" size="sm" @click="disconnect">Disconnect</Button>
        </div>
      </div>
      <TerminalView
        :ws-url="current.ws_url"
        :scrollback="current.scrollback"
        :label="`Terminal output for ${machine.name}`"
        @status="state = $event"
      />
      <div class="foot">
        <span>
          Started <span class="mono">{{ clockTime(current.started_at).slice(0, 5) }}</span> · closes after {{ idle_minutes }} min idle · no SSH port open
          to the internet
        </span>
        <span><span class="mono kbd">⌘K</span> run on another machine</span>
      </div>
    </section>
  </AppLayout>
</template>

<style scoped>
.card {
  background: var(--white);
  border: 1px solid var(--line);
  border-radius: var(--radius-lg);
  overflow: hidden;
}

.bar {
  display: flex;
  align-items: stretch;
  justify-content: space-between;
  gap: 12px;
  border-bottom: 1px solid var(--line);
  flex-wrap: wrap;
}

.tabs {
  display: flex;
  align-items: stretch;
  overflow-x: auto;
}

.tab {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 0 16px;
  height: 44px;
  border: 0;
  border-right: 1px solid var(--line);
  background: var(--tint);
  color: var(--muted);
  transition: background 120ms;
}

.tab:hover {
  background: var(--white);
}

.tab.active {
  background: var(--white);
  color: var(--ink);
  box-shadow: inset 0 -2px 0 var(--ink);
  font-weight: 500;
}

.user {
  font-size: 11px;
  color: var(--muted);
  font-weight: 400;
}

.add {
  width: 44px;
  padding: 0;
  justify-content: center;
  color: var(--ink);
}

.conn {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 0 16px;
  font-size: 13px;
  color: var(--muted);
  flex-wrap: wrap;
}

.ip {
  font-size: 12px;
  color: var(--ink);
}

.foot {
  display: flex;
  justify-content: space-between;
  gap: 12px;
  flex-wrap: wrap;
  padding: 10px 16px;
  border-top: 1px solid var(--line);
  font-size: 12px;
  color: var(--muted);
}

.kbd {
  border: 1px solid var(--line);
  border-radius: 4px;
  padding: 0 5px;
  background: var(--white);
}
</style>
