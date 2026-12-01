<script setup lang="ts">
/** Add an alert channel: email, Discord, Slack, ntfy or a signed webhook. */
import { useForm } from '@inertiajs/vue3'
import { computed } from 'vue'
import Button from './Button.vue'
import Modal from './Modal.vue'
import SettingField from './SettingField.vue'
import type { ChannelKind } from '../types/alerts'

const props = defineProps<{ action: string }>()
const emit = defineEmits<{ close: [] }>()

const kinds: Array<{ value: ChannelKind; label: string; hint: string }> = [
  { value: 'email', label: 'Email', hint: 'One address.' },
  { value: 'discord', label: 'Discord', hint: 'Channel settings → Integrations → Webhooks → Copy URL.' },
  { value: 'slack', label: 'Slack', hint: 'An incoming webhook URL (hooks.slack.com).' },
  { value: 'ntfy', label: 'ntfy', hint: 'The topic URL, e.g. https://ntfy.sh/your-topic.' },
  { value: 'webhook', label: 'Webhook', hint: 'Any URL. intf POSTs JSON signed with HMAC-SHA256.' },
]

const form = useForm({ kind: 'email' as ChannelKind, email: '', url: '', token: '', label: '' })
const hint = computed(() => kinds.find((k) => k.value === form.kind)?.hint ?? '')

function add() {
  form.post(props.action, { preserveScroll: true, onSuccess: () => emit('close') })
}
</script>

<template>
  <Modal title="Add a channel" :width="460" @close="emit('close')">
    <template #default="{ titleId }">
      <form @submit.prevent="add">
        <div class="head">
          <h2 :id="titleId">Add a channel</h2>
          <p class="muted">Where this pool’s alerts go. Its settings are stored encrypted.</p>
        </div>
        <div class="fields">
          <div>
            <label for="ch-kind" class="lbl-strong">Kind</label>
            <p class="help">{{ hint }}</p>
            <select id="ch-kind" v-model="form.kind">
              <option v-for="k in kinds" :key="k.value" :value="k.value">{{ k.label }}</option>
            </select>
          </div>
          <SettingField v-if="form.kind === 'email'" v-model="form.email" label="Address" :error="form.errors.email" />
          <template v-else>
            <SettingField v-model="form.url" label="URL" mono :error="form.errors.url" />
            <SettingField v-if="form.kind === 'ntfy'" v-model="form.token" label="Access token" help="Only for a protected topic." mono />
            <SettingField v-model="form.label" label="Name" help="Optional, e.g. #homelab." :error="form.errors.label" />
          </template>
        </div>
        <div class="dialog-actions">
          <Button variant="secondary" type="button" @click="emit('close')">Cancel</Button>
          <Button type="submit" :loading="form.processing">Add channel</Button>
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
