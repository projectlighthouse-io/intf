<script setup lang="ts">
/** Create a join token: a name, how many machines may use it, when it expires and labels to apply. */
import { useForm } from '@inertiajs/vue3'
import Button from './Button.vue'
import LabelInput from './LabelInput.vue'
import Modal from './Modal.vue'
import SettingField from './SettingField.vue'

const props = defineProps<{ action: string }>()
const emit = defineEmits<{ close: [] }>()

const expiries = [
  { value: 900, label: '15 minutes' },
  { value: 3600, label: '1 hour' },
  { value: 86_400, label: '1 day' },
  { value: 604_800, label: '7 days' },
]

const form = useForm({ name: '', max_uses: '1', expires_in_s: 900, labels: [] as string[] })

function create() {
  form.post(props.action, { preserveScroll: true, onSuccess: () => emit('close') })
}
</script>

<template>
  <Modal title="Create join token" :width="460" @close="emit('close')">
    <template #default="{ titleId }">
      <form @submit.prevent="create">
        <div class="head">
          <h2 :id="titleId">Create join token</h2>
          <p class="muted">You’ll see the token once, right after it’s made.</p>
        </div>
        <div class="fields">
          <SettingField v-model="form.name" label="Name" help="So you know what it was for." :error="form.errors.name" />
          <div class="pair">
            <SettingField v-model="form.max_uses" label="Uses" help="1 is single use." mono inputmode="numeric" :error="form.errors.max_uses" />
            <div>
              <label for="tok-exp" class="lbl-strong">Expires in</label>
              <p class="help">Unused tokens stop working.</p>
              <select id="tok-exp" v-model="form.expires_in_s">
                <option v-for="e in expiries" :key="e.value" :value="e.value">{{ e.label }}</option>
              </select>
            </div>
          </div>
          <div>
            <label for="tok-labels" class="lbl-strong">Labels</label>
            <p class="help">Added to every machine that joins with it.</p>
            <LabelInput id="tok-labels" v-model="form.labels" removable size="md" />
          </div>
        </div>
        <div class="dialog-actions">
          <Button variant="secondary" type="button" @click="emit('close')">Cancel</Button>
          <Button type="submit" :loading="form.processing">Create token</Button>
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

.lbl-strong {
  display: block;
  font-weight: 500;
}

.help {
  margin: 2px 0 8px;
  color: var(--muted);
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
