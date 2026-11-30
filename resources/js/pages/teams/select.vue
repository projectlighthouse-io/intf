<script setup lang="ts">
/** Pick which team to work in. */
import { Link, router } from '@inertiajs/vue3'
import AuthLayout from '../../layouts/AuthLayout.vue'
import Button from '../../components/Button.vue'
import type { Uuid } from '../../types/shared'

defineProps<{ teams: Array<{ uuid: Uuid; name: string; role: 'owner' | 'admin' | 'member'; current: boolean }> }>()
</script>

<template>
  <AuthLayout title="Pick a team">
    <template #top><Link href="/teams/create">New team</Link></template>

    <h2>Pick a team</h2>
    <ul class="teams">
      <li v-for="t in teams" :key="t.uuid">
        <div>
          <div class="name">{{ t.name }}</div>
          <div class="muted small">{{ t.role }}{{ t.current ? ' · current' : '' }}</div>
        </div>
        <Button variant="secondary" size="sm" @click="router.post(`/teams/${t.uuid}/switch`)">Open</Button>
      </li>
    </ul>
  </AuthLayout>
</template>

<style scoped>
.teams {
  list-style: none;
  margin: 0;
  padding: 0;
  display: grid;
  gap: 8px;
}

.teams li {
  display: flex;
  justify-content: space-between;
  align-items: center;
  gap: 12px;
  padding: 12px 16px;
  border: 1px solid var(--line);
  border-radius: var(--radius-md, 8px);
}

.name {
  font-weight: 500;
}

.small {
  font-size: 12px;
}
</style>
