<script setup lang="ts">
/** Make an API token: a name, what it may do and when it expires. The secret shows once. */
import { Link, useForm } from '@inertiajs/vue3'
import AuthLayout from '../../layouts/AuthLayout.vue'
import Button from '../../components/Button.vue'
import Checkbox from '../../components/Checkbox.vue'
import Icon from '../../components/Icon.vue'
import TextField from '../../components/TextField.vue'

defineProps<{ scopes: string[] }>()

const expiries = [
  { value: 30, label: '30 days' },
  { value: 90, label: '90 days' },
  { value: 365, label: '1 year' },
  { value: null, label: 'Never' },
]

const form = useForm({ name: '', scopes: [] as string[], expires_in_days: 90 as number | null })

function toggle(scope: string, on: boolean) {
  form.scopes = on ? [...form.scopes, scope] : form.scopes.filter((s) => s !== scope)
}
</script>

<template>
  <AuthLayout title="Create API token">
    <template #top><Link href="/account" class="back"><Icon name="arrowLeft" :size="14" />Back to your account</Link></template>

    <h2>Create API token</h2>
    <p class="sub">You’ll see the token once, right after it’s made.</p>
    <form @submit.prevent="form.post('/account/tokens')">
      <TextField v-model="form.name" label="Name" placeholder="cli-macbook" :error="form.errors.name" />
      <fieldset class="scopes">
        <legend>What it may do</legend>
        <Checkbox v-for="s in scopes" :key="s" :model-value="form.scopes.includes(s)" @update:model-value="(on: boolean) => toggle(s, on)">
          <span class="mono">{{ s }}</span>
        </Checkbox>
        <p v-if="form.errors.scopes" class="error">{{ form.errors.scopes }}</p>
      </fieldset>
      <label for="tok-exp" class="lbl-strong">Expires in</label>
      <select id="tok-exp" v-model="form.expires_in_days">
        <option v-for="e in expiries" :key="e.label" :value="e.value">{{ e.label }}</option>
      </select>
      <Button type="submit" size="xl" block :loading="form.processing">Create token</Button>
    </form>
  </AuthLayout>
</template>

<style scoped>
.scopes {
  border: 0;
  padding: 0;
  margin: 0;
  display: grid;
  gap: 8px;
}

legend,
.lbl-strong {
  font-weight: 500;
  margin-bottom: 8px;
}

select {
  width: 100%;
  height: 40px;
  border: 1px solid var(--line-strong);
  border-radius: var(--radius-sm);
  font: inherit;
  padding: 0 10px;
}

.error {
  margin: 0;
  font-size: 12px;
  color: var(--danger-text);
}
</style>
