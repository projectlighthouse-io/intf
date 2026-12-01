<script setup lang="ts">
/** Ship one more log from this machine: a journald unit or a file under the agent's allowed directories. */
import { useForm } from '@inertiajs/vue3'
import Button from './Button.vue'
import Modal from './Modal.vue'
import SettingField from './SettingField.vue'
import type { LogSourceKind } from '../types/logs'

const props = defineProps<{ action: string; /** Default kind: journald on Linux, a file on a Mac. */ kind: LogSourceKind }>()
const emit = defineEmits<{ close: [] }>()

const form = useForm({ kind: props.kind, target: '' })

function add() {
  form.post(props.action, { preserveScroll: true, onSuccess: () => emit('close') })
}
</script>

<template>
  <Modal title="Add a log" :width="440" @close="emit('close')">
    <template #default="{ titleId }">
      <form @submit.prevent="add">
        <div class="head">
          <h2 :id="titleId">Add a log</h2>
          <p class="muted">The agent tails it from now on and ships new lines.</p>
        </div>
        <div class="fields">
          <div>
            <label for="log-kind" class="lbl-strong">From</label>
            <select id="log-kind" v-model="form.kind">
              <option value="journald_unit">A systemd unit’s journal</option>
              <option value="file">A file</option>
            </select>
          </div>
          <SettingField
            v-model="form.target"
            :label="form.kind === 'file' ? 'Path' : 'Unit'"
            :help="form.kind === 'file' ? 'Under /var/log unless the machine allows more (INTF_LOG_PATHS).' : 'e.g. nginx.service'"
            mono
            :error="form.errors.target"
          />
        </div>
        <div class="dialog-actions">
          <Button variant="secondary" type="button" @click="emit('close')">Cancel</Button>
          <Button type="submit" :loading="form.processing">Add</Button>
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
