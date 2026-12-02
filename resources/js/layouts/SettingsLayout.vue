<script setup lang="ts">
/** Settings pages: the pool tabs with Settings active, a side nav, and the page's sections. */
import { Link } from '@inertiajs/vue3'
import { computed } from 'vue'
import AppLayout from './AppLayout.vue'
import { useFeatures } from '../lib/shared'

export type SettingsPage = 'general' | 'tokens' | 'alerts' | 'updates' | 'account'

/** `pool` is unset on the account page before the team has a pool: then only "Your account". */
const props = defineProps<{ title: string; pool?: string; page: SettingsPage }>()
const features = useFeatures()

const items = computed(() =>
  [
    props.pool ? { key: 'general', label: 'General & mesh', href: `/pools/${props.pool}/settings` } : null,
    props.pool ? { key: 'tokens', label: 'Join tokens', href: `/pools/${props.pool}/settings/tokens` } : null,
    props.pool && features.value.alerts ? { key: 'alerts', label: 'Alerts', href: `/pools/${props.pool}/settings/alerts` } : null,
    props.pool ? { key: 'updates', label: 'Agent updates', href: `/pools/${props.pool}/updates` } : null,
    { key: 'account', label: 'Your account', href: '/account' },
  ].filter((i) => i !== null),
)
</script>

<template>
  <AppLayout :title="title" :pool="pool" tab="settings">
    <div class="wrap">
      <nav aria-label="Settings" class="side">
        <Link
          v-for="item in items"
          :key="item.key"
          :href="item.href"
          :class="{ current: item.key === page }"
          :aria-current="item.key === page ? 'page' : undefined"
        >
          {{ item.label }}
        </Link>
      </nav>
      <div class="body vt-page">
        <slot />
      </div>
    </div>
    <template #overlay><slot name="overlay" /></template>
  </AppLayout>
</template>

<style scoped>
.wrap {
  display: flex;
  flex-wrap: wrap;
  gap: 24px;
  align-items: flex-start;
}

.side {
  flex: 1 1 200px;
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.side a {
  padding: 8px 12px;
  border-radius: var(--radius-sm);
  color: var(--muted);
}

.side a:hover {
  background: var(--tint);
  color: var(--ink);
}

.side a.current {
  background: var(--accent-soft);
  color: var(--ink);
  font-weight: 500;
}

@media (max-width: 640px) {
  .side {
    flex-direction: row;
    overflow-x: auto;
    white-space: nowrap;
  }
}

.body {
  flex: 999 1 560px;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 24px;
}
</style>
