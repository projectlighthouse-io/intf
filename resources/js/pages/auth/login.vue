<script setup lang="ts">
/** Sign in with email and password (then 2FA if enabled), or with a passkey. */
import { Link, useForm, usePage } from '@inertiajs/vue3'
import { computed, ref } from 'vue'
import AuthLayout from '../../layouts/AuthLayout.vue'
import Button from '../../components/Button.vue'
import Checkbox from '../../components/Checkbox.vue'
import Icon from '../../components/Icon.vue'
import OrDivider from '../../components/OrDivider.vue'
import TextField from '../../components/TextField.vue'
import { signIn } from '../../lib/passkeys'
import type { SharedProps } from '../../types/shared'

const props = defineProps<{ email?: string; can_register: boolean }>()

const host = computed(() => usePage<SharedProps>().props.panel_host)
const form = useForm({ email: props.email ?? '', password: '', remember: true })

const passkeyError = ref('')
/** A refused passkey comes back in the page's error bag, not the password form's. */
const passkeyRefused = computed(() => (usePage().props.errors as Record<string, string> | undefined)?.passkey ?? '')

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
    <Button variant="secondary" size="xl" block @click="signIn((m) => (passkeyError = m))"><Icon name="passkey" />Use a passkey</Button>
    <p v-if="passkeyError || passkeyRefused" class="error">{{ passkeyError || passkeyRefused }}</p>
  </AuthLayout>
</template>

<style scoped>
.error {
  margin: 8px 0 0;
  font-size: 12px;
  color: var(--danger-text);
}

.aside-link {
  font-size: 13px;
  color: var(--muted);
}
</style>
