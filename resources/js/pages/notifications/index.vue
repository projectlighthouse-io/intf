<script setup lang="ts">
/** Everything in the bell, newest first, with "Mark all read" and "Load older". */
import { router } from '@inertiajs/vue3'
import { ref } from 'vue'
import AppLayout from '../../layouts/AppLayout.vue'
import Button from '../../components/Button.vue'
import { ago } from '../../lib/format'
import type { NotificationRow, NotificationsPage } from '../../types/shared'

const props = defineProps<NotificationsPage>()
const loading = ref(false)

function markAll() {
  router.post('/notifications/read', {}, { preserveScroll: true })
}

function open(n: NotificationRow) {
  const go = () => n.link && router.visit(n.link)
  if (n.read) return go()
  router.post('/notifications/read', { uuid: n.uuid }, { preserveScroll: true, onFinish: go })
}

function older() {
  const last = props.items.at(-1)
  if (!last) return
  loading.value = true
  router.get('/notifications', { before: last.uuid }, { onFinish: () => (loading.value = false) })
}
</script>

<template>
  <AppLayout title="Notifications" width="narrow">
    <section class="card">
      <div class="head">
        <h1>Notifications</h1>
        <Button variant="secondary" size="sm" @click="markAll">Mark all read</Button>
      </div>
      <p v-if="!items.length" class="empty muted">Nothing yet. Alerts and sign-ins from new devices show up here.</p>
      <ul v-else>
        <li v-for="n in items" :key="n.uuid">
          <button type="button" class="item hover-tint" :class="{ unread: !n.read }" @click="open(n)">
            <span class="dot" :class="n.read ? 'read' : n.tone" aria-hidden="true" />
            <span class="text">
              <span>{{ n.title }}</span>
              <span v-if="n.body" class="muted small">{{ n.body }}</span>
            </span>
            <span class="mono muted when">{{ ago(n.at) }}</span>
          </button>
        </li>
      </ul>
      <div v-if="has_older" class="more">
        <Button variant="secondary" :loading="loading" @click="older">Load older</Button>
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

.head {
  padding: 20px 24px;
  border-bottom: 1px solid var(--line);
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 16px;
}

h1 {
  margin: 0;
  font-size: 18px;
  font-weight: 500;
  letter-spacing: -0.02em;
}

ul {
  list-style: none;
  margin: 0;
  padding: 0;
}

li + li {
  border-top: 1px solid var(--line);
}

.item {
  width: 100%;
  border: 0;
  background: none;
  display: flex;
  gap: 12px;
  align-items: flex-start;
  padding: 16px 24px;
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
  margin-top: 7px;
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

.small {
  font-size: 13px;
}

.when {
  font-size: 11px;
  flex: none;
}

.empty {
  margin: 0;
  padding: 24px;
}

.more {
  padding: 16px 24px;
  border-top: 1px solid var(--line);
}
</style>
