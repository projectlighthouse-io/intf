<script setup lang="ts">
/** Tabs under the top bar for one pool: Machines, Network, Rules, Activity, Settings. */
import { Link } from '@inertiajs/vue3'
import { computed } from 'vue'

export type PoolTab = 'machines' | 'network' | 'rules' | 'activity' | 'settings'

const props = defineProps<{ /** Pool uuid. */ pool: string; active: PoolTab }>()

const tabs = computed(() => [
  { key: 'machines', label: 'Machines', href: `/pools/${props.pool}` },
  { key: 'network', label: 'Network', href: `/pools/${props.pool}/network` },
  { key: 'rules', label: 'Rules', href: `/pools/${props.pool}/rules` },
  { key: 'activity', label: 'Activity', href: `/pools/${props.pool}/activity` },
  { key: 'settings', label: 'Settings', href: `/pools/${props.pool}/settings` },
])
</script>

<template>
  <nav aria-label="Pool" class="tabs">
    <div class="inner">
      <Link
        v-for="tab in tabs"
        :key="tab.key"
        :href="tab.href"
        class="tab"
        :class="{ current: tab.key === active }"
        :aria-current="tab.key === active ? 'page' : undefined"
      >
        {{ tab.label }}
      </Link>
    </div>
  </nav>
</template>

<style scoped>
.tabs {
  background: var(--white);
  border-bottom: 1px solid var(--line);
}

.inner {
  max-width: var(--content);
  margin: 0 auto;
  padding: 0 24px;
  display: flex;
  gap: 24px;
  overflow-x: auto;
}

.tab {
  padding: 12px 0 10px;
  border-bottom: 2px solid transparent;
  color: var(--muted);
  transition: color 120ms;
}

.tab:hover {
  color: var(--ink);
}

.tab.current {
  border-bottom-color: var(--ink);
  color: var(--ink);
  font-weight: 500;
}
</style>
