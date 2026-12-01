<script setup lang="ts">
/**
 * The bell's panel: the latest notifications (loaded when it opens), mark all read, and
 * links to the full list and the pool's alert settings.
 */
import { Link, router, usePage } from '@inertiajs/vue3'
import { computed, onMounted } from 'vue'
import { ago } from '../lib/format'
import type { NotificationRow, SharedProps } from '../types/shared'

const props = defineProps<{ /** Current pool, for "Alert settings". */ pool?: string }>()
const emit = defineEmits<{ close: [] }>()

const items = computed(() => usePage<SharedProps>().props.notifications ?? null)

onMounted(() => {
  // Each visit drops them again (they're only sent when asked for), so this is fresh.
  if (items.value === null) router.reload({ only: ['notifications', 'unread_notifications'] })
})

function markAll() {
  router.post('/notifications/read', {}, { preserveScroll: true, preserveState: true, only: ['notifications', 'unread_notifications'] })
}

function open(n: NotificationRow) {
  emit('close')
  const go = () => n.link && router.visit(n.link)
  if (n.read) return go()
  router.post('/notifications/read', { uuid: n.uuid }, { preserveScroll: true, preserveState: true, onFinish: go })
}

const settings = computed(() => (props.pool ? `/pools/${props.pool}/settings/alerts` : null))
</script>

<template>
  <div class="panel" role="dialog" aria-label="Notifications">
    <div class="head">
      <span class="strong">Notifications</span>
      <button type="button" class="link" @click="markAll">Mark all read</button>
    </div>
    <p v-if="items === null" class="empty muted">Loading…</p>
    <p v-else-if="!items.length" class="empty muted">Nothing yet. Alerts and new sign-ins show up here.</p>
    <ul v-else>
      <li v-for="n in items" :key="n.uuid">
        <button type="button" class="item hover-tint" :class="{ unread: !n.read }" @click="open(n)">
          <span class="dot" :class="n.read ? 'read' : n.tone" aria-hidden="true" />
          <span class="text">
            <span class="title">{{ n.title }}</span>
            <span v-if="n.body" class="body muted">{{ n.body }}</span>
          </span>
          <span class="mono when muted">{{ ago(n.at).replace(' ago', '') }}</span>
        </button>
      </li>
    </ul>
    <div class="foot">
      <Link href="/notifications" class="strong" @click="emit('close')">All notifications</Link>
      <Link v-if="settings" :href="settings" class="muted" @click="emit('close')">Alert settings</Link>
    </div>
  </div>
</template>

<style scoped>
.panel {
  position: absolute;
  top: calc(100% + 8px);
  right: 0;
  width: min(380px, calc(100vw - 32px));
  background: var(--white);
  border: 1px solid var(--line);
  border-radius: var(--radius-lg);
  box-shadow: 0 12px 32px rgba(21, 23, 21, 0.12);
  overflow: hidden;
  z-index: 30;
  text-align: left;
}

@media (max-width: 480px) {
  .panel {
    position: fixed;
    top: 60px;
    left: 16px;
    right: 16px;
    width: auto;
  }
}

.head,
.foot {
  display: flex;
  justify-content: space-between;
  align-items: center;
  padding: 14px 16px;
  font-size: 13px;
}

.head {
  border-bottom: 1px solid var(--line);
}

.foot {
  border-top: 1px solid var(--line);
  background: var(--page);
}

.link {
  border: 0;
  background: none;
  color: var(--muted);
  font: inherit;
  padding: 0;
}

ul {
  list-style: none;
  margin: 0;
  padding: 0;
  max-height: 360px;
  overflow-y: auto;
}

li + li {
  border-top: 1px solid var(--line);
}

.item {
  width: 100%;
  border: 0;
  background: none;
  display: flex;
  gap: 10px;
  align-items: flex-start;
  padding: 14px 16px;
  text-align: left;
  font: inherit;
  color: var(--ink);
}

.item.unread {
  background: rgba(77, 182, 160, 0.05);
}

.dot {
  flex: none;
  width: 7px;
  height: 7px;
  border-radius: 50%;
  margin-top: 6px;
  background: var(--ink);
}

.dot.warn {
  background: var(--warn);
}

.dot.danger {
  background: var(--danger);
}

.dot.ok {
  background: var(--accent);
}

.dot.read {
  background: var(--line-strong);
}

.text {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.title {
  font-size: 14px;
}

.body {
  font-size: 13px;
}

.when {
  font-size: 11px;
  flex: none;
}

.empty {
  margin: 0;
  padding: 20px 16px;
  font-size: 13px;
}
</style>
