<script setup lang="ts">
/** Choose a new password from a reset link. */
import { Link, useForm } from '@inertiajs/vue3'
import { computed } from 'vue'
import AuthLayout from '../../layouts/AuthLayout.vue'
import Button from '../../components/Button.vue'
import Checkbox from '../../components/Checkbox.vue'
import Icon from '../../components/Icon.vue'
import PasswordStrength from '../../components/PasswordStrength.vue'
import TextField from '../../components/TextField.vue'

const props = defineProps<{ email: string; token: string; min_password_length: number }>()

const form = useForm({ token: props.token, email: props.email, password: '', password_confirmation: '', sign_out_others: true })
const matches = computed(() => form.password_confirmation !== '' && form.password === form.password_confirmation)

function submit() {
  form.post('/reset-password', { onFinish: () => form.reset('password', 'password_confirmation') })
}
</script>

<template>
  <AuthLayout title="Choose a new password">
    <template #top><Link href="/login" class="back"><Icon name="arrowLeft" :size="14" />Back to log in</Link></template>

    <h2>Choose a new password</h2>
    <p class="sub">for <span class="mono host">{{ email }}</span></p>
    <form @submit.prevent="submit">
      <TextField v-model="form.password" label="New password" type="password" autocomplete="new-password" :error="form.errors.password">
        <template #below><PasswordStrength :password="form.password" :min-length="min_password_length" /></template>
      </TextField>
      <TextField v-model="form.password_confirmation" label="Confirm password" type="password" autocomplete="new-password">
        <template #below><p v-if="matches" class="match">Passwords match</p></template>
      </TextField>
      <Checkbox v-model="form.sign_out_others">Sign out all other sessions</Checkbox>
      <Button type="submit" size="xl" block :loading="form.processing">Set new password</Button>
    </form>
  </AuthLayout>
</template>

<style scoped>
.match {
  margin: 6px 0 0;
  font-size: 12px;
  color: var(--accent-text);
}
</style>
