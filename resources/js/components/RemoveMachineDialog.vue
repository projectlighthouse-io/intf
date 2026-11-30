<script setup lang="ts">
/** Confirm removing a machine by typing its name. Lists exactly what happens. */
import { useForm } from '@inertiajs/vue3'
import { computed, ref } from 'vue'
import Button from './Button.vue'
import Modal from './Modal.vue'
import { kindNoun } from '../lib/join'
import type { MachineDetail } from '../types/models'

const props = defineProps<{ machine: MachineDetail; poolName: string; peers: string[]; action: string }>()
const emit = defineEmits<{ close: [] }>()

const typed = ref('')
const confirmed = computed(() => typed.value === props.machine.name)
const form = useForm({})

function remove() {
  if (confirmed.value) form.delete(props.action)
}
</script>

<template>
  <Modal :title="`Remove ${machine.name}`" @close="emit('close')">
    <template #default="{ titleId }">
      <form @submit.prevent="remove">
        <div class="head">
          <h2 :id="titleId">Remove {{ machine.name }} from {{ poolName }}?</h2>
          <p class="muted">The machine leaves the mesh right away. Nothing on its disk is deleted.</p>
        </div>
        <ul class="effects">
          <li><span class="mono n">01</span><span>Its WireGuard key is revoked</span></li>
          <li v-if="peers.length"><span class="mono n">02</span><span>{{ peers.join(' and ') }} drop it as a peer</span></li>
          <li><span class="mono n">{{ peers.length ? '03' : '02' }}</span><span>Mesh IP <span class="mono">{{ machine.mesh_ip }}</span> is released</span></li>
          <li>
            <span class="mono n">{{ peers.length ? '04' : '03' }}</span>
            <span>The agent uninstalls itself if the {{ kindNoun(machine.kind) }} is online</span>
          </li>
        </ul>
        <div class="confirm">
          <label for="rm-confirm">Type <span class="mono strong">{{ machine.name }}</span> to confirm</label>
          <input id="rm-confirm" v-model="typed" class="mono" autocomplete="off" spellcheck="false" />
        </div>
        <div class="dialog-actions">
          <Button variant="secondary" :href="action" in-place @click="emit('close')">Cancel</Button>
          <Button type="submit" danger :disabled="!confirmed" :loading="form.processing">Remove machine</Button>
        </div>
      </form>
    </template>
  </Modal>
</template>

<style scoped>
.head {
  padding: 24px 24px 16px;
}

.head p {
  margin-top: 6px;
}

.effects {
  margin: 0;
  padding: 0 24px 16px;
  list-style: none;
  display: flex;
  flex-direction: column;
  gap: 8px;
  font-size: 13px;
}

.effects li {
  display: flex;
  gap: 10px;
}

.n {
  color: var(--faint);
}

.confirm {
  padding: 16px 24px;
  border-top: 1px solid var(--line);
  background: var(--tint);
}

.confirm label {
  display: block;
  font-size: 13px;
}

.strong {
  font-weight: 500;
}

.confirm input {
  box-sizing: border-box;
  margin-top: 6px;
  width: 100%;
  height: 40px;
  padding: 0 12px;
  border: 1px solid var(--line-strong);
  border-radius: var(--radius-sm);
  font-size: 13px;
  background: var(--white);
}

.confirm input:focus {
  border: 1.5px solid var(--accent);
  box-shadow: 0 0 0 4px var(--accent-soft);
  outline: none;
}
</style>
