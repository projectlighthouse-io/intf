<script setup lang="ts">
/** Add a passkey: name it, then the browser makes it (Touch ID, a security key, a phone). */
import { Link, usePage } from '@inertiajs/vue3'
import { computed, ref } from 'vue'
import AuthLayout from '../../layouts/AuthLayout.vue'
import Button from '../../components/Button.vue'
import Icon from '../../components/Icon.vue'
import TextField from '../../components/TextField.vue'
import { register } from '../../lib/passkeys'

defineProps<{ email: string }>()

const name = ref('')
const busy = ref(false)
const error = ref('')
const serverError = computed(() => (usePage().props.errors as Record<string, string> | undefined)?.passkey ?? '')

async function add() {
  busy.value = true
  error.value = ''
  await register(name.value.trim() || 'Passkey', (m) => (error.value = m))
  busy.value = false
}
</script>

<template>
  <AuthLayout title="Add a passkey">
    <template #top><Link href="/account" class="back"><Icon name="arrowLeft" :size="14" />Back to your account</Link></template>

    <h2>Add a passkey</h2>
    <p class="sub">Sign in with Touch ID, Windows Hello, a phone or a security key instead of a password.</p>
    <form @submit.prevent="add">
      <TextField v-model="name" label="Name" placeholder="MacBook Touch ID" :error="error || serverError" />
      <Button type="submit" size="xl" block :loading="busy"><Icon name="passkey" />Create passkey</Button>
    </form>
  </AuthLayout>
</template>
