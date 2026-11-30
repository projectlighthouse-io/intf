<script setup lang="ts">
/** Second step of sign-in: the 6-digit authenticator code, a backup code, or a passkey. */
import { Link, useForm } from '@inertiajs/vue3'
import { ref } from 'vue'
import AuthLayout from '../../layouts/AuthLayout.vue'
import Button from '../../components/Button.vue'
import Checkbox from '../../components/Checkbox.vue'
import CodeInput from '../../components/CodeInput.vue'
import Icon from '../../components/Icon.vue'
import TextField from '../../components/TextField.vue'
import { secondFactor } from '../../lib/passkeys'

defineProps<{ trust_days: number }>()

const backup = ref(false)
const passkeyError = ref('')
const form = useForm({ code: '', backup_code: '', trust_browser: false })

function submit() {
  form
    .transform((d) => (backup.value ? { backup_code: d.backup_code, trust_browser: d.trust_browser } : { code: d.code, trust_browser: d.trust_browser }))
    .post('/two-factor/challenge')
}
</script>

<template>
  <AuthLayout title="Two-factor check">
    <template #top><Link href="/login" class="back"><Icon name="arrowLeft" :size="14" />Back to log in</Link></template>

    <h2>Two-factor check</h2>
    <p class="sub">{{ backup ? 'Enter one of your backup codes.' : 'Enter the 6-digit code from your authenticator app.' }}</p>
    <form @submit.prevent="submit">
      <TextField v-if="backup" v-model="form.backup_code" label="Backup code" autocomplete="one-time-code" :error="form.errors.backup_code" />
      <template v-else>
        <CodeInput v-model="form.code" autofocus />
        <p v-if="form.errors.code" class="error">{{ form.errors.code }}</p>
      </template>
      <Checkbox v-model="form.trust_browser">Trust this browser for {{ trust_days }} days</Checkbox>
      <Button type="submit" size="xl" block :loading="form.processing">Verify</Button>
    </form>
    <Button variant="secondary" size="xl" block class="passkey" @click="secondFactor(form.trust_browser, (m) => (passkeyError = m))"><Icon name="passkey" />Use a passkey</Button>
    <p v-if="passkeyError" class="error">{{ passkeyError }}</p>
    <p class="backup">
      <template v-if="!backup">Lost your phone? <button type="button" class="link" @click="backup = true">Use a backup code</button></template>
      <button v-else type="button" class="link" @click="backup = false">Use the authenticator app</button>
    </p>
  </AuthLayout>
</template>

<style scoped>
.error {
  margin: -8px 0 0;
  font-size: 12px;
  color: var(--danger-text);
}

.backup {
  margin-top: 20px;
  font-size: 13px;
  color: var(--muted);
}

.passkey {
  margin-top: 12px;
}

.link {
  border: 0;
  padding: 0;
  background: none;
  font: inherit;
  cursor: pointer;
}

.backup .link {
  color: var(--ink);
  font-weight: 500;
}
</style>
