<script setup lang="ts">
/** Sudo mode: confirm it's you before a change that hands over the account. */
import { Link, useForm } from '@inertiajs/vue3'
import { ref } from 'vue'
import AuthLayout from '../../layouts/AuthLayout.vue'
import Button from '../../components/Button.vue'
import Icon from '../../components/Icon.vue'
import TextField from '../../components/TextField.vue'
import { confirm } from '../../lib/passkeys'

defineProps<{ email: string; has_password: boolean }>()

const form = useForm({ password: '' })
const passkeyError = ref('')
</script>

<template>
  <AuthLayout title="Confirm it’s you">
    <template #top><Link href="/account" class="back"><Icon name="arrowLeft" :size="14" />Back to your account</Link></template>

    <h2>Confirm it’s you</h2>
    <p class="sub">For the next 15 minutes you won’t be asked again.</p>
    <form v-if="has_password" @submit.prevent="form.post('/account/confirm-password', { onFinish: () => form.reset() })">
      <TextField v-model="form.password" label="Password" type="password" autocomplete="current-password" :error="form.errors.password" />
      <Button type="submit" size="xl" block :loading="form.processing">Confirm</Button>
    </form>
    <Button variant="secondary" size="xl" block class="passkey" @click="confirm((m) => (passkeyError = m))"><Icon name="passkey" />Use a passkey</Button>
    <p v-if="passkeyError" class="error">{{ passkeyError }}</p>
  </AuthLayout>
</template>

<style scoped>
.passkey {
  margin-top: 12px;
}

.error {
  margin: 8px 0 0;
  font-size: 12px;
  color: var(--danger-text);
}
</style>
