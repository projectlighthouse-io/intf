<script setup lang="ts">
/**
 * Error page for 4xx and 5xx. 404 points back to the pool; 5xx shows what to give support.
 * The panel being down never affects the mesh, and the 500 copy says so.
 */
import { copyText } from '../../lib/clipboard'
import { router } from '@inertiajs/vue3'
import { computed, ref } from 'vue'
import AppLayout from '../../layouts/AppLayout.vue'
import Button from '../../components/Button.vue'
import PixelCode from '../../components/PixelCode.vue'
import { openPalette } from '../../lib/palette'

const props = defineProps<{
  status: number
  /** Method and path that failed, e.g. "GET /pools/…". */
  request: string
  back: { label: string; href: string } | null
  /** Set for server errors only. */
  request_id: string | null
  version: string
  at: string
}>()

const isServer = computed(() => props.status >= 500)

const copy = computed(() => {
  switch (props.status) {
    case 404:
      return {
        title: 'There’s nothing at this address.',
        body: 'The machine or page may have been removed or renamed. Check the URL, or search with ⌘K.',
      }
    case 403:
      return { title: 'You don’t have access to this.', body: 'Ask an owner or admin of this team for access.' }
    case 419:
      return { title: 'This page expired.', body: 'Reload the page and try again.' }
    case 429:
      return { title: 'Too many requests.', body: 'Slow down for a moment, then try again.' }
    default:
      return {
        title: 'something broke...\non our side',
        body: 'Your machines and the mesh are fine. They don’t depend on the panel to stay connected. Try again in a moment.',
      }
  }
})

const copied = ref(false)
function copyDetails() {
  const text = `status ${props.status}\nrequest_id ${props.request_id}\n${props.at} · panel ${props.version}\n${props.request}`
  void copyText(text).then((ok) => {
    if (!ok) return
    copied.value = true
    setTimeout(() => (copied.value = false), 1200)
  })
}
</script>

<template>
  <AppLayout :title="`Error ${status}`">
    <section class="card">
      <div class="text">
        <div class="lbl accent">Error {{ status }}</div>
        <h1>{{ copy.title }}</h1>
        <p class="body">{{ copy.body }}</p>
        <div class="actions">
          <template v-if="isServer">
            <Button @click="router.reload()">Try again</Button>
            <Button variant="secondary" @click="copyDetails">{{ copied ? 'Copied' : 'Copy error details' }}</Button>
          </template>
          <template v-else>
            <Button v-if="back" :href="back.href">{{ back.label }}</Button>
            <Button variant="secondary" @click="openPalette()">Search</Button>
          </template>
        </div>
        <div v-if="isServer" class="mono details">
          <div>request_id <span class="ink">{{ request_id }}</span></div>
          <div>{{ at }} · panel {{ version }}</div>
          <div>logs: <span class="ink">journalctl -u intf-panel</span></div>
        </div>
        <p v-else class="mono request">{{ request }}</p>
      </div>
      <div class="art" aria-hidden="true">
        <PixelCode :code="String(status)" :tone="isServer ? 'danger' : 'ok'" />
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
  display: flex;
  flex-wrap: wrap;
}

.text {
  flex: 1 1 420px;
  padding: 72px 48px;
  box-shadow: 1px 0 0 var(--line);
}

.accent {
  color: var(--accent-text);
}

h1 {
  margin-top: 10px;
  font-size: 32px;
  font-weight: 500;
  letter-spacing: -0.02em;
  line-height: 1.2;
  max-width: 20ch;
  white-space: pre-line;
}

.body {
  margin-top: 12px;
  color: var(--muted);
  font-size: 16px;
  max-width: 44ch;
}

.actions {
  margin-top: 28px;
  display: flex;
  gap: 8px;
  flex-wrap: wrap;
}

.request {
  margin-top: 28px;
  font-size: 12px;
  color: var(--muted);
}

.details {
  margin-top: 28px;
  border: 1px solid var(--line);
  border-radius: var(--radius);
  background: var(--tint);
  padding: 10px 12px;
  font-size: 12px;
  color: var(--muted);
  line-height: 1.7;
}

.ink {
  color: var(--ink);
}

.art {
  flex: 1 1 420px;
  min-height: 320px;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 48px;
  background-color: var(--tint);
  background-image: radial-gradient(#e2e3e0 1px, transparent 1px);
  background-size: 16px 16px;
}
</style>
