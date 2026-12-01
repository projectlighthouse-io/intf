<script setup lang="ts">
/** Add or edit an access rule: a name, who starts the connection, who accepts it, protocol and ports. */
import { useForm } from '@inertiajs/vue3'
import { computed } from 'vue'
import Button from './Button.vue'
import Checkbox from './Checkbox.vue'
import Modal from './Modal.vue'
import SettingField from './SettingField.vue'
import type { MachineOption, Protocol, RuleView } from '../types/access'

const props = defineProps<{
  /** POST here for a new rule, PATCH for an edit. */
  action: string
  /** The rule being edited; none for a new one. */
  rule?: RuleView
  machines: MachineOption[]
  labels: string[]
}>()
const emit = defineEmits<{ close: [] }>()

const protocols: Array<{ value: Protocol; label: string }> = [
  { value: 'tcp', label: 'TCP' },
  { value: 'udp', label: 'UDP' },
  { value: 'icmp', label: 'ICMP (ping)' },
  { value: 'any', label: 'Any' },
]

const form = useForm({
  name: props.rule?.name ?? '',
  from: props.rule?.from.value ?? 'any',
  to: props.rule?.to.value ?? 'any',
  protocol: props.rule?.protocol ?? ('tcp' as Protocol),
  ports: props.rule?.ports ?? '',
  enabled: props.rule?.enabled ?? true,
})

const hasPorts = computed(() => form.protocol === 'tcp' || form.protocol === 'udp')

function save() {
  const done = { preserveScroll: true, onSuccess: () => emit('close') }
  if (props.rule) form.patch(props.action, done)
  else form.post(props.action, done)
}
</script>

<template>
  <Modal :title="rule ? 'Edit rule' : 'Add rule'" :width="500" @close="emit('close')">
    <template #default="{ titleId }">
      <form @submit.prevent="save">
        <div class="head">
          <h2 :id="titleId">{{ rule ? 'Edit rule' : 'Add rule' }}</h2>
          <p class="muted">Rules only allow. Replies to an allowed connection always get back.</p>
        </div>
        <div class="fields">
          <SettingField v-model="form.name" label="Name" help="e.g. “ssh from mac”." :error="form.errors.name" />
          <div class="pair">
            <div v-for="end in (['from', 'to'] as const)" :key="end">
              <label :for="`rule-${end}`" class="lbl-strong">{{ end === 'from' ? 'From' : 'To' }}</label>
              <p class="help">{{ end === 'from' ? 'Who starts the connection.' : 'Who accepts it.' }}</p>
              <select :id="`rule-${end}`" v-model="form[end]" :aria-invalid="!!form.errors[end]">
                <option value="any">Any machine</option>
                <optgroup v-if="machines.length" label="Machine">
                  <option v-for="m in machines" :key="m.uuid" :value="`machine:${m.uuid}`">{{ m.name }}</option>
                </optgroup>
                <optgroup v-if="labels.length" label="Label">
                  <option v-for="l in labels" :key="l" :value="`label:${l}`">label {{ l }}</option>
                </optgroup>
              </select>
              <p v-if="form.errors[end]" class="error">{{ form.errors[end] }}</p>
            </div>
          </div>
          <div class="pair">
            <div>
              <label for="rule-protocol" class="lbl-strong">Protocol</label>
              <p class="help">What may cross.</p>
              <select id="rule-protocol" v-model="form.protocol">
                <option v-for="p in protocols" :key="p.value" :value="p.value">{{ p.label }}</option>
              </select>
            </div>
            <SettingField
              v-if="hasPorts"
              v-model="form.ports"
              label="Ports"
              help="Empty for all. 22, 8000-8100"
              mono
              :error="form.errors.ports"
            />
          </div>
          <Checkbox v-model="form.enabled">Enabled</Checkbox>
        </div>
        <div class="dialog-actions">
          <Button variant="secondary" type="button" @click="emit('close')">Cancel</Button>
          <Button type="submit" :loading="form.processing">{{ rule ? 'Save rule' : 'Add rule' }}</Button>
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

.pair {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 12px;
}

@media (max-width: 480px) {
  .pair {
    grid-template-columns: 1fr;
  }
}

.lbl-strong {
  display: block;
  font-weight: 500;
}

.help {
  margin: 2px 0 8px;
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

select:focus {
  border-color: var(--accent);
  box-shadow: 0 0 0 4px var(--accent-soft);
  outline: none;
}
</style>
