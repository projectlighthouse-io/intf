<script setup lang="ts">
/** Edit one alert rule: on or off, its threshold and duration where it has them, and its channels. */
import { useForm } from '@inertiajs/vue3'
import { computed } from 'vue'
import Button from './Button.vue'
import Checkbox from './Checkbox.vue'
import Modal from './Modal.vue'
import SettingField from './SettingField.vue'
import type { ChannelRow, RuleRow } from '../types/alerts'

const props = defineProps<{ action: string; rule: RuleRow; channels: ChannelRow[] }>()
const emit = defineEmits<{ close: [] }>()

const form = useForm({
  enabled: props.rule.enabled,
  threshold: props.rule.threshold_pct === null ? '' : String(props.rule.threshold_pct),
  minutes: props.rule.for_secs === null ? '' : String(Math.round(props.rule.for_secs / 60)),
  channels: [...props.rule.channels],
})

/** The server names fields as it receives them, not as this form holds them. */
const errors = computed(() => form.errors as Record<string, string | undefined>)

function toggle(uuid: string, on: boolean) {
  form.channels = on ? [...form.channels, uuid] : form.channels.filter((c) => c !== uuid)
}

function save() {
  form
    .transform((f) => ({
      enabled: f.enabled,
      threshold_pct: props.rule.threshold_pct === null ? null : Number(f.threshold),
      for_secs: props.rule.for_secs === null ? null : Math.round(Number(f.minutes) * 60),
      channels: f.channels,
    }))
    .patch(props.action, { preserveScroll: true, onSuccess: () => emit('close') })
}
</script>

<template>
  <Modal :title="rule.title" :width="460" @close="emit('close')">
    <template #default="{ titleId }">
      <form @submit.prevent="save">
        <div class="head">
          <h2 :id="titleId">{{ rule.title }}</h2>
          <p class="muted">{{ rule.help }}<template v-if="rule.for_secs !== null">…</template></p>
        </div>
        <div class="fields">
          <Checkbox v-model="form.enabled">On</Checkbox>
          <div v-if="rule.threshold_pct !== null || rule.for_secs !== null" class="pair">
            <SettingField
              v-if="rule.threshold_pct !== null"
              v-model="form.threshold"
              label="Threshold"
              suffix="%"
              mono
              inputmode="numeric"
              :error="errors.threshold_pct"
            />
            <SettingField
              v-if="rule.for_secs !== null"
              v-model="form.minutes"
              label="For at least"
              suffix="min"
              mono
              inputmode="numeric"
              :error="errors.for_secs"
            />
          </div>
          <div>
            <div class="lbl-strong">Send to</div>
            <p v-if="!channels.length" class="help">No channels yet. Add one below; the bell always gets it.</p>
            <div v-else class="list">
              <Checkbox
                v-for="c in channels"
                :key="c.uuid"
                :model-value="form.channels.includes(c.uuid)"
                @update:model-value="(on: boolean) => toggle(c.uuid, on)"
              >
                <span class="mono">{{ c.kind }}</span> · {{ c.name }}
              </Checkbox>
            </div>
            <p v-if="form.errors.channels" class="error">{{ form.errors.channels }}</p>
          </div>
        </div>
        <div class="dialog-actions">
          <Button variant="secondary" type="button" @click="emit('close')">Cancel</Button>
          <Button type="submit" :loading="form.processing">Save</Button>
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
  font-weight: 500;
  margin-bottom: 8px;
}

.help {
  margin: 0;
  color: var(--muted);
  font-size: 13px;
}

.list {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.error {
  margin: 6px 0 0;
  color: var(--danger-text);
  font-size: 13px;
}
</style>
