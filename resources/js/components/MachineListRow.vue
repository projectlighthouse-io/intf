<script setup lang="ts">
/** One machine in a pool list: identity on the left, address, usage and status on the right. */
import { Link } from '@inertiajs/vue3'
import { computed } from 'vue'
import IconTile from './IconTile.vue'
import Meter from './Meter.vue'
import Pill from './Pill.vue'
import StatusDot from './StatusDot.vue'
import { gb, pct, percentOf } from '../lib/format'
import { factsLine, kindIcon, statusLabel, statusTone } from '../lib/machines'
import type { MachineRow } from '../types/models'

const props = defineProps<{
  machine: MachineRow
  href: string
  /** No border of its own, when a parent box draws it (e.g. offline machines). */
  flat?: boolean
}>()

const offline = computed(() => props.machine.status === 'offline')

const memPct = computed(() => percentOf(props.machine.usage.mem_used_bytes, props.machine.usage.mem_total_bytes) ?? 0)
</script>

<template>
  <Link :href="href" class="row hover-tint" :class="{ flat }">
    <div class="who">
      <IconTile :icon="kindIcon(machine.kind)" />
      <div class="text">
        <div class="name-line">
          <span class="name">{{ machine.name }}</span>
          <Pill v-if="machine.is_hub" tone="accent">hub</Pill>
          <Pill v-if="machine.maintenance" tone="warn">maintenance</Pill>
          <Pill v-if="machine.public_ip">public</Pill>
          <Pill v-for="label in machine.labels" :key="label">{{ label }}</Pill>
        </div>
        <div class="facts">
          {{ factsLine(machine).join(' · ') }}
          <template v-if="machine.facts.vm"> + Linux VM <span class="mono addr">{{ machine.facts.vm }}</span></template>
          <template v-if="machine.public_ip"> · <span class="mono addr">{{ machine.public_ip }}</span></template>
          <template v-else-if="machine.behind_nat"> · behind NAT</template>
        </div>
      </div>
    </div>
    <div class="stats">
      <div class="ip">
        <div class="mono value">{{ machine.mesh_ip }}</div>
        <div class="caption">mesh IP</div>
      </div>
      <template v-if="offline">
        <div class="usage">
          <div class="value unknown">— CPU</div>
          <Meter :value="0" :height="3" class="bar" />
        </div>
        <div class="usage">
          <div class="value unknown">— GB</div>
          <Meter :value="0" :height="3" class="bar" />
        </div>
      </template>
      <template v-else>
        <div class="usage">
          <div class="value">{{ pct(machine.usage.cpu_pct) }} <span class="muted">CPU</span></div>
          <Meter :value="machine.usage.cpu_pct ?? 0" :height="3" class="bar" />
        </div>
        <div class="usage">
          <div class="value">
            {{ gb(machine.usage.mem_used_bytes) }} / {{ gb(machine.usage.mem_total_bytes) }} <span class="muted">GB</span>
          </div>
          <Meter :value="memPct" :height="3" class="bar" />
        </div>
      </template>
      <div class="status">
        <StatusDot :tone="statusTone(machine.status)" />
        <span class="value" :class="{ warn: offline }">{{ statusLabel(machine.status) }}</span>
      </div>
    </div>
  </Link>
</template>

<style scoped>
.row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 16px;
  padding: 12px 14px;
  border: 1px solid var(--line);
  border-radius: var(--radius);
}

.row.flat {
  border: 0;
  border-radius: 0;
}

.unknown {
  color: var(--faint);
}

.warn {
  color: var(--warn-text);
  font-weight: 500;
}

.who {
  flex: 1 1 320px;
  min-width: 0;
  display: flex;
  align-items: center;
  gap: 14px;
}

.text {
  min-width: 0;
}

.name-line {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}

.name {
  font-weight: 500;
}

.facts {
  color: var(--muted);
  font-size: 13px;
  margin-top: 2px;
}

.addr {
  font-size: 12px;
}

.stats {
  display: flex;
  align-items: center;
  gap: 24px;
  flex-wrap: wrap;
}

.value {
  font-size: 13px;
}

.caption {
  color: var(--muted);
  font-size: 12px;
}

.ip {
  width: 110px;
}

.usage {
  width: 96px;
}

.bar {
  margin-top: 5px;
}

.status {
  width: 84px;
  display: flex;
  align-items: center;
  gap: 6px;
}
</style>
