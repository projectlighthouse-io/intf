<script setup lang="ts">
/** "sam-home / pi-4 / Terminal". Every item but the last is a link. */
import { Link } from '@inertiajs/vue3'

defineProps<{ items: Array<{ label: string; href?: string }> }>()
</script>

<template>
  <nav aria-label="Breadcrumb" class="crumbs">
    <template v-for="(item, i) in items" :key="i">
      <span v-if="i > 0" aria-hidden="true">/</span>
      <Link v-if="item.href && i < items.length - 1" :href="item.href">{{ item.label }}</Link>
      <span v-else class="current" aria-current="page">{{ item.label }}</span>
    </template>
  </nav>
</template>

<style scoped>
.crumbs {
  display: flex;
  align-items: center;
  gap: 8px;
  color: var(--muted);
  font-size: 13px;
  margin-bottom: 12px;
}

a {
  color: var(--muted);
}

.current {
  color: var(--ink);
}
</style>
