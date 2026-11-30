<script setup lang="ts">
/** Rename a machine, change its labels and note. The mesh IP never changes with a rename. */
import { useForm } from '@inertiajs/vue3'
import { computed } from 'vue'
import Button from './Button.vue'
import LabelInput from './LabelInput.vue'
import Modal from './Modal.vue'
import type { MachineDetail } from '../types/models'

const props = defineProps<{ machine: MachineDetail; poolSlug: string; action: string }>()
const emit = defineEmits<{ close: [] }>()

const form = useForm({ name: props.machine.name, labels: props.machine.labels, note: props.machine.note ?? '', is_hub: props.machine.is_hub })
const hostname = computed(() => `${form.name || props.machine.name}.${props.poolSlug}.intf`)

function save() {
  form.patch(props.action, { preserveScroll: true, onSuccess: () => emit('close') })
}
</script>

<template>
  <Modal :title="`Edit ${machine.name}`" :width="520" @close="emit('close')">
    <template #default="{ titleId }">
      <form @submit.prevent="save">
        <div class="head"><h2 :id="titleId">Edit {{ machine.name }}</h2></div>
        <div class="fields">
          <div>
            <label for="mn" class="label">Name</label>
            <input id="mn" v-model="form.name" class="mono text" autocomplete="off" />
            <p v-if="form.errors.name" class="help error">{{ form.errors.name }}</p>
            <p v-else class="help">
              Hostname becomes <span class="mono ink">{{ hostname }}</span>. The mesh IP stays
              <span class="mono">{{ machine.mesh_ip }}</span>.
            </p>
          </div>
          <div>
            <label for="ml" class="label">Labels</label>
            <LabelInput id="ml" v-model="form.labels" removable size="lg" class="labels" />
          </div>
          <div>
            <label for="md" class="label">Note</label>
            <textarea id="md" v-model="form.note" rows="2" />
          </div>
          <label class="hub" :class="{ disabled: !machine.can_be_hub }">
            <input v-model="form.is_hub" type="checkbox" :disabled="!machine.can_be_hub" />
            <span>
              <span class="hub-title">Can be the hub</span>
              <template v-if="!machine.can_be_hub">Needs a public IP. {{ machine.name }} is behind NAT.</template>
              <template v-else>Other machines connect through it when they can’t reach each other directly.</template>
            </span>
          </label>
        </div>
        <div class="dialog-actions">
          <Button variant="secondary" :href="action" in-place @click="emit('close')">Cancel</Button>
          <Button type="submit" :loading="form.processing">Save</Button>
        </div>
      </form>
    </template>
  </Modal>
</template>

<style scoped>
.head {
  padding: 24px 24px 8px;
}

.fields {
  padding: 12px 24px 20px;
  display: flex;
  flex-direction: column;
  gap: 16px;
}

.label {
  display: block;
  font-weight: 500;
  font-size: 13px;
}

.text,
textarea {
  box-sizing: border-box;
  margin-top: 6px;
  width: 100%;
  border: 1px solid var(--line-strong);
  border-radius: var(--radius-sm);
  font: inherit;
  color: var(--ink);
}

.text {
  height: 42px;
  padding: 0 12px;
  font-family: var(--mono);
  font-size: 13px;
}

textarea {
  padding: 10px 12px;
  resize: vertical;
}

.text:focus,
textarea:focus {
  border: 1.5px solid var(--accent);
  box-shadow: 0 0 0 4px var(--accent-soft);
  outline: none;
}

.labels {
  margin-top: 6px;
}

.help {
  margin: 6px 0 0;
  font-size: 12px;
  color: var(--muted);
}

.help.error {
  color: var(--danger-text);
}

.ink {
  color: var(--ink);
}

.hub {
  display: flex;
  gap: 10px;
  align-items: flex-start;
  font-size: 13px;
  color: var(--muted);
}

.hub.disabled {
  color: var(--faint);
}

.hub input {
  margin: 2px 0 0;
}

.hub-title {
  display: block;
  color: var(--muted);
  font-weight: 500;
}
</style>
