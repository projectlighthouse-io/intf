<script setup lang="ts">
/** Confirm deleting a pool by typing its name. Machines leave the mesh first. */
import { useForm } from '@inertiajs/vue3'
import { computed, ref } from 'vue'
import Button from './Button.vue'
import Modal from './Modal.vue'

const props = defineProps<{ name: string; machines: number; action: string; cancelHref: string }>()
const emit = defineEmits<{ close: [] }>()

const typed = ref('')
const confirmed = computed(() => typed.value === props.name)
const form = useForm({})

function remove() {
  if (confirmed.value) form.delete(props.action)
}
</script>

<template>
  <Modal :title="`Delete ${name}`" @close="emit('close')">
    <template #default="{ titleId }">
      <form @submit.prevent="remove">
        <div class="head">
          <h2 :id="titleId">Delete {{ name }}?</h2>
          <p class="muted">
            <template v-if="machines">All {{ machines }} machines leave the mesh and their agents uninstall. </template>
            Nothing on their disks is deleted. This can’t be undone.
          </p>
        </div>
        <div class="confirm">
          <label for="pool-confirm">Type <span class="mono strong">{{ name }}</span> to confirm</label>
          <input id="pool-confirm" v-model="typed" class="mono" autocomplete="off" spellcheck="false" />
        </div>
        <div class="dialog-actions">
          <Button variant="secondary" :href="cancelHref" in-place @click="emit('close')">Cancel</Button>
          <Button type="submit" danger :disabled="!confirmed" :loading="form.processing">Delete pool</Button>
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
