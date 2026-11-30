<script setup lang="ts">
/** Change (or, for passkey-only accounts, explain how to set) the password. */
import { Link, useForm } from '@inertiajs/vue3'
import AuthLayout from '../../layouts/AuthLayout.vue'
import Button from '../../components/Button.vue'
import Icon from '../../components/Icon.vue'
import Notice from '../../components/Notice.vue'
import PasswordStrength from '../../components/PasswordStrength.vue'
import TextField from '../../components/TextField.vue'

defineProps<{ has_password: boolean; min_password_length: number }>()

const form = useForm({ current_password: '', password: '', password_confirmation: '' })

function submit() {
  form.post('/account/password', { onFinish: () => form.reset() })
}
</script>

<template>
  <AuthLayout title="Change password">
    <template #top><Link href="/account" class="back"><Icon name="arrowLeft" :size="14" />Back to your account</Link></template>

    <h2>Change password</h2>
    <template v-if="has_password">
      <p class="sub">Other browsers stay signed in; “keep me signed in” stops working everywhere.</p>
      <form @submit.prevent="submit">
        <TextField v-model="form.current_password" label="Current password" type="password" autocomplete="current-password" :error="form.errors.current_password" />
        <TextField v-model="form.password" label="New password" type="password" autocomplete="new-password" :error="form.errors.password">
          <template #below><PasswordStrength :password="form.password" :min-length="min_password_length" show-minimum /></template>
        </TextField>
        <TextField v-model="form.password_confirmation" label="Confirm new password" type="password" autocomplete="new-password" :error="form.errors.password_confirmation" />
        <Button type="submit" size="xl" block :loading="form.processing">Change password</Button>
      </form>
    </template>
    <Notice v-else title="No password yet">
      You sign in with a passkey or GitHub/Google. To add a password, use <Link href="/forgot-password">forgot password</Link>.
    </Notice>
  </AuthLayout>
</template>
