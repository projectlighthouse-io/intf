<script setup lang="ts">
/** Create an account. Email verification follows. */
import { Link, useForm, usePage } from '@inertiajs/vue3'
import { computed } from 'vue'
import AuthLayout from '../../layouts/AuthLayout.vue'
import Button from '../../components/Button.vue'
import Checkbox from '../../components/Checkbox.vue'
import Icon from '../../components/Icon.vue'
import OrDivider from '../../components/OrDivider.vue'
import PasswordStrength from '../../components/PasswordStrength.vue'
import TextField from '../../components/TextField.vue'
import type { SharedProps } from '../../types/shared'

const props = defineProps<{ name?: string; email?: string; min_password_length: number }>()

const host = computed(() => usePage<SharedProps>().props.panel_host)
const form = useForm({ name: props.name ?? '', email: props.email ?? '', password: '', terms: false })

function submit() {
  form.post('/register', { onFinish: () => form.reset('password') })
}
</script>

<template>
  <AuthLayout title="Create your account" side="steps" note="Self-hosted. Your data stays on your server.">
    <template #top>Have an account? <Link href="/login">Log in</Link></template>

    <h2>Create your account</h2>
    <p class="sub">on <span class="mono host">{{ host }}</span></p>
    <form @submit.prevent="submit">
      <TextField v-model="form.name" label="Name" autocomplete="name" :error="form.errors.name" />
      <TextField v-model="form.email" label="Email" type="email" autocomplete="email" :error="form.errors.email" />
      <TextField
        v-model="form.password"
        label="Password"
        type="password"
        autocomplete="new-password"
        :error="form.errors.password"
      >
        <template #below><PasswordStrength :password="form.password" :min-length="min_password_length" show-minimum /></template>
      </TextField>
      <Checkbox v-model="form.terms" class="terms">
        I agree to the <a href="/terms">terms</a> and <a href="/privacy">privacy notice</a>
      </Checkbox>
      <Button type="submit" size="xl" block :loading="form.processing">Create account</Button>
    </form>
    <OrDivider />
    <Button href="/register/passkey" variant="secondary" size="xl" block><Icon name="passkey" />Sign up with a passkey</Button>
  </AuthLayout>
</template>

<style scoped>
.terms {
  align-items: flex-start;
}

.terms :deep(input) {
  margin-top: 2px;
}
</style>
