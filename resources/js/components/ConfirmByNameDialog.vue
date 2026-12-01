<script setup lang="ts">
/** A disruptive action (restart the agent, reboot) that needs the machine's name typed back. */
import { useForm } from '@inertiajs/vue3'
import Button from './Button.vue'
import Modal from './Modal.vue'
import SettingField from './SettingField.vue'

const props = defineProps<{ action: string; name: string; title: string; body: string; button: string }>()
const emit = defineEmits<{ close: [] }>()

const form = useForm({ confirm: '' })

function go() {
  form.post(props.action, { preserveScroll: true, onSuccess: () => emit('close') })
}
</script>

<template>
  <Modal :title="title" :width="440" @close="emit('close')">
    <template #default="{ titleId }">
      <form @submit.prevent="go">
        <div class="head">
          <h2 :id="titleId">{{ title }}</h2>
          <p class="muted">{{ body }} You may be asked for your password first.</p>
        </div>
        <div class="fields">
          <SettingField v-model="form.confirm" :label="`Type ${name} to confirm`" mono :error="form.errors.confirm" />
        </div>
        <div class="dialog-actions">
          <Button variant="secondary" type="button" @click="emit('close')">Cancel</Button>
          <Button type="submit" danger :disabled="form.confirm.trim() !== name" :loading="form.processing">{{ button }}</Button>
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
}
</style>
