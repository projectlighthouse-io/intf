<script setup lang="ts">
/** Sign in with email and password (then 2FA if enabled), or with a passkey. */
import { Link, useForm, usePage } from '@inertiajs/vue3'
import { computed } from 'vue'
import AuthLayout from '../../layouts/AuthLayout.vue'
import Button from '../../components/Button.vue'
import Checkbox from '../../components/Checkbox.vue'
import Icon from '../../components/Icon.vue'
import OrDivider from '../../components/OrDivider.vue'
import TextField from '../../components/TextField.vue'
import type { SharedProps } from '../../types/shared'

const props = defineProps<{ email?: string; can_register: boolean }>()

const host = computed(() => usePage<SharedProps>().props.panel_host)
const form = useForm({ email: props.email ?? '', password: '', remember: true })

function submit() {
  form.post('/login', { onFinish: () => form.reset('password') })
}
</script>

<template>
  <AuthLayout title="Log in">
    <template v-if="can_register" #top>No account? <Link href="/register">Create one</Link></template>

    <h2>Log in</h2>
    <p class="sub">to <span class="mono host">{{ host }}</span></p>
    <form @submit.prevent="submit">
      <TextField v-model="form.email" label="Email" type="email" autocomplete="username" :error="form.errors.email" />
      <TextField
        v-model="form.password"
        label="Password"
        type="password"
        autocomplete="current-password"
        :error="form.errors.password"
      >
        <template #aside><Link href="/forgot-password" class="aside-link">Forgot?</Link></template>
      </TextField>
      <Checkbox v-model="form.remember">Keep me signed in for 30 days</Checkbox>
      <Button type="submit" size="xl" block :loading="form.processing">Log in</Button>
    </form>
    <OrDivider />
    <Button href="/login/passkey" variant="secondary" size="xl" block><Icon name="passkey" />Use a passkey</Button>
  </AuthLayout>
</template>

<style scoped>
.aside-link {
  font-size: 13px;
  color: var(--muted);
}
</style>
