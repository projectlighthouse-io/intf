<script setup lang="ts">
/** Second step of sign-in: the 6-digit authenticator code, or a backup code. */
import { Link, useForm } from '@inertiajs/vue3'
import AuthLayout from '../../layouts/AuthLayout.vue'
import Button from '../../components/Button.vue'
import Checkbox from '../../components/Checkbox.vue'
import CodeInput from '../../components/CodeInput.vue'
import Icon from '../../components/Icon.vue'

defineProps<{ trust_days: number }>()

const form = useForm({ code: '', trust_browser: false })
</script>

<template>
  <AuthLayout title="Two-factor check">
    <template #top><Link href="/login" class="back"><Icon name="arrowLeft" :size="14" />Back to log in</Link></template>

    <h2>Two-factor check</h2>
    <p class="sub">Enter the 6-digit code from your authenticator app.</p>
    <form @submit.prevent="form.post('/two-factor/challenge')">
      <CodeInput v-model="form.code" autofocus />
      <p v-if="form.errors.code" class="error">{{ form.errors.code }}</p>
      <Checkbox v-model="form.trust_browser">Trust this browser for {{ trust_days }} days</Checkbox>
      <Button type="submit" size="xl" block :loading="form.processing">Verify</Button>
    </form>
    <p class="backup">Lost your phone? <Link href="/two-factor/backup-code">Use a backup code</Link></p>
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

.backup a {
  color: var(--ink);
  font-weight: 500;
}
</style>
