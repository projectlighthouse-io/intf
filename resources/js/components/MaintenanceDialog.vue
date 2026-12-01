<script setup lang="ts">
/** Start (or change) a machine's maintenance window, or end it. */
import { router, useForm } from '@inertiajs/vue3'
import Button from './Button.vue'
import Checkbox from './Checkbox.vue'
import Modal from './Modal.vue'
import SettingField from './SettingField.vue'
import type { MaintenanceView } from '../types/models'

const props = defineProps<{ url: string; name: string; isHub: boolean; current: MaintenanceView | null }>()
const emit = defineEmits<{ close: [] }>()

const lengths = [
  { value: 60, label: '1 hour' },
  { value: 240, label: '4 hours' },
  { value: 1440, label: '1 day' },
  { value: 0, label: 'Until I end it' },
]

const form = useForm({ minutes: 60, note: props.current?.note ?? '', isolate: props.current?.isolated ?? false })

function start() {
  form
    .transform((f) => ({ minutes: f.minutes || null, note: f.note, isolate: f.isolate }))
    .post(`${props.url}/maintenance`, { preserveScroll: true, onSuccess: () => emit('close') })
}

function end() {
  router.delete(`${props.url}/maintenance`, { preserveScroll: true, onSuccess: () => emit('close') })
}
</script>

<template>
  <Modal title="Maintenance" :width="440" @close="emit('close')">
    <template #default="{ titleId }">
      <form @submit.prevent="start">
        <div class="head">
          <h2 :id="titleId">{{ current ? `${name} is in maintenance` : `Put ${name} in maintenance` }}</h2>
          <p class="muted">No alerts while it lasts: power it off, swap a disk, move it.</p>
        </div>
        <div class="fields">
          <div>
            <label for="mt-len" class="lbl-strong">For</label>
            <select id="mt-len" v-model="form.minutes">
              <option v-for="l in lengths" :key="l.value" :value="l.value">{{ l.label }}</option>
            </select>
            <p v-if="form.errors.minutes" class="error">{{ form.errors.minutes }}</p>
          </div>
          <SettingField v-model="form.note" label="Note" help="Optional, e.g. “disk swap”." />
          <div>
            <Checkbox v-if="!isHub" v-model="form.isolate">Isolate: keep only its link to the hub</Checkbox>
            <p v-else class="help">The hub can’t be isolated: every machine goes through it.</p>
            <p v-if="form.errors.isolate" class="error">{{ form.errors.isolate }}</p>
          </div>
        </div>
        <div class="dialog-actions">
          <Button v-if="current" variant="secondary" type="button" @click="end">End maintenance</Button>
          <Button v-else variant="secondary" type="button" @click="emit('close')">Cancel</Button>
          <Button type="submit" :loading="form.processing">{{ current ? 'Update' : 'Start' }}</Button>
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
  margin: 6px 0 0;
}

.fields {
  padding: 0 24px 20px;
  display: flex;
  flex-direction: column;
  gap: 16px;
}

.lbl-strong {
  display: block;
  font-weight: 500;
  margin-bottom: 8px;
}

.help {
  margin: 4px 0 0;
  color: var(--muted);
  font-size: 13px;
}

.error {
  margin: 6px 0 0;
  color: var(--danger-text);
  font-size: 13px;
}

select {
  box-sizing: border-box;
  width: 100%;
  height: 40px;
  padding: 0 10px;
  border: 1px solid var(--line-strong);
  border-radius: var(--radius-sm);
  background: var(--white);
  font: inherit;
  color: var(--ink);
}
</style>
