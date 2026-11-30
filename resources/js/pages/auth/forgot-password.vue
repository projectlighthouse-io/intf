<script setup lang="ts">
/** Ask for a password reset link. The reply never says whether the account exists. */
import { Link, useForm } from '@inertiajs/vue3'
import AuthLayout from '../../layouts/AuthLayout.vue'
import Button from '../../components/Button.vue'
import Icon from '../../components/Icon.vue'
import Notice from '../../components/Notice.vue'
import TextField from '../../components/TextField.vue'

const props = defineProps<{ email?: string; sent_to?: string | null; link_minutes: number }>()

const form = useForm({ email: props.email ?? '' })
</script>

<template>
  <AuthLayout title="Reset your password">
    <template #top><Link href="/login" class="back"><Icon name="arrowLeft" :size="14" />Back to log in</Link></template>

    <h2>Reset your password</h2>
    <p class="sub">We’ll email you a link. It works for {{ link_minutes }} minutes.</p>
    <form @submit.prevent="form.post('/forgot-password')">
      <TextField v-model="form.email" label="Email" type="email" autocomplete="email" :error="form.errors.email" />
      <Button type="submit" size="xl" block :loading="form.processing">Send reset link</Button>
    </form>
    <Notice v-if="sent_to" :title="`Check ${sent_to}`" class="sent">
      If an account exists, the link is on its way. No email? Check the panel’s <a href="/settings/mail">mail settings</a>.
    </Notice>
  </AuthLayout>
</template>

<style scoped>
.sent {
  margin-top: 20px;
}
</style>
