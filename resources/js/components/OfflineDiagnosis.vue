<script setup lang="ts">
/** What we know about an offline machine and what to do, shown under its row in the pool list. */
import Button from './Button.vue'
import { clockTime, since } from '../lib/format'
import { kindNoun } from '../lib/join'
import { useFeatures } from '../lib/shared'
import type { OfflineMachine } from '../types/models'

defineProps<{ machine: OfflineMachine; detailHref: string }>()
defineEmits<{ mute: [] }>()

const features = useFeatures()
</script>

<template>
  <div class="diag">
    <div class="facts">
      <div class="title">No handshake for {{ since(machine.last_handshake_at, 'long') }}</div>
      <ul>
        <li v-if="machine.last_endpoint">
          Last seen from <span class="mono ink">{{ machine.last_endpoint }}</span> at
          <span class="mono ink">{{ clockTime(machine.last_handshake_at) }}</span>
        </li>
        <li v-if="machine.unreachable_from.length">
          {{ machine.unreachable_from.join(', ') }}, on the same home network, can’t reach it either
        </li>
        <li v-if="machine.cause === 'lost_power_or_network'">
          Likely the {{ kindNoun(machine.kind) }} lost power or Wi-Fi. The hub and your internet are fine.
        </li>
        <li v-else-if="machine.cause === 'hub_unreachable'">The hub can’t be reached either. Check the hub first.</li>
      </ul>
    </div>
    <div class="actions">
      <Button variant="secondary" size="md" :href="detailHref">Open diagnostics</Button>
      <Button v-if="features.alerts" variant="secondary" size="md" @click="$emit('mute')">Mute alerts 1 h</Button>
    </div>
  </div>
</template>

<style scoped>
.diag {
  border-top: 1px solid #fedf89;
  background: #fffcf5;
  padding: 16px 14px 16px 70px;
  display: flex;
  flex-wrap: wrap;
  gap: 24px;
  align-items: flex-start;
  justify-content: space-between;
}

.facts {
  flex: 1 1 360px;
  min-width: 0;
}

.title {
  font-weight: 500;
}

ul {
  margin: 8px 0 0;
  padding: 0;
  list-style: none;
  display: flex;
  flex-direction: column;
  gap: 4px;
  color: var(--muted);
  font-size: 13px;
}

.ink {
  font-size: 12px;
  color: var(--ink);
}

.actions {
  display: flex;
  gap: 8px;
  flex-wrap: wrap;
}

@media (max-width: 640px) {
  .diag {
    padding-left: 14px;
  }
}
</style>
