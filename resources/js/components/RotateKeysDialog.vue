<script setup lang="ts">
/** Confirm a mesh key rotation. States the cost before anything happens. */
import { useForm } from '@inertiajs/vue3'
import Button from './Button.vue'
import Modal from './Modal.vue'

const props = defineProps<{ machines: number; offline: number; action: string; cancelHref: string }>()
const emit = defineEmits<{ close: [] }>()

const form = useForm({})

function rotate() {
  form.post(props.action)
}
</script>

<template>
  <Modal title="Rotate mesh keys" :width="460" @close="emit('close')">
    <template #default="{ titleId }">
      <div class="head">
        <h2 :id="titleId">Rotate mesh keys?</h2>
        <p class="muted">Every machine makes a new key pair and the hub hands out new peer lists.</p>
      </div>
      <ul class="facts">
        <li><span>Machines</span><span class="mono">{{ machines }}</span></li>
        <li><span>Expected downtime per link</span><span class="mono">~2 s</span></li>
        <li><span>Offline machines</span><span>{{ offline ? `${offline} rotate when they reconnect` : 'rotate when they reconnect' }}</span></li>
      </ul>
      <div class="dialog-actions">
        <Button variant="secondary" :href="cancelHref" in-place @click="emit('close')">Cancel</Button>
        <Button :loading="form.processing" @click="rotate">Rotate now</Button>
      </div>
    </template>
  </Modal>
</template>

<style scoped>
.head {
  padding: 24px 24px 16px;
}

.head p {
  margin: 6px 0 0;
}

.facts {
  margin: 0;
  padding: 0 24px 20px;
  list-style: none;
  display: flex;
  flex-direction: column;
  gap: 8px;
  font-size: 13px;
}

.facts li {
  display: flex;
  justify-content: space-between;
  gap: 12px;
}
</style>
