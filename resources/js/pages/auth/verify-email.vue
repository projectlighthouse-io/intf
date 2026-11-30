<script setup lang="ts">
/** Waiting for the user to click the verification link. Polls so the page moves on by itself. */
import { Link, router, usePoll } from '@inertiajs/vue3'
import { onMounted, onUnmounted, ref } from 'vue'
import AuthLayout from '../../layouts/AuthLayout.vue'
import Button from '../../components/Button.vue'
import IconTile from '../../components/IconTile.vue'
import StatusDot from '../../components/StatusDot.vue'

const props = defineProps<{ email: string; resend_in_seconds: number; poll_seconds: number }>()

usePoll(props.poll_seconds * 1000)

const wait = ref(props.resend_in_seconds)
let timer: ReturnType<typeof setInterval> | undefined
onMounted(() => (timer = setInterval(() => (wait.value = Math.max(0, wait.value - 1)), 1000)))
onUnmounted(() => clearInterval(timer))

function countdown(s: number): string {
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`
}

function resend() {
  router.post('/email/verification-notification', {}, { onSuccess: () => (wait.value = props.resend_in_seconds) })
}
</script>

<template>
  <AuthLayout title="Check your inbox">
    <template #top>Wrong email? <Link href="/register">Change it</Link></template>

    <IconTile icon="mail" :size="44" class="mail" />
    <h2>Check your inbox</h2>
    <p class="sub">We sent a link to <span class="email">{{ email }}</span>. Open it on any device to finish.</p>
    <div class="waiting">
      <div class="waiting-row">
        <StatusDot live />
        <span class="waiting-text">Waiting for you to click the link…</span>
        <span class="mono muted small">checks every {{ poll_seconds }}s</span>
      </div>
    </div>
    <div class="resend">
      <Button variant="secondary" size="xl" block :disabled="wait > 0" @click="resend">Resend email</Button>
      <p class="muted hint">
        <template v-if="wait > 0">You can resend in <span class="mono">{{ countdown(wait) }}</span>. </template>Self-hosting? The email comes from the panel’s SMTP settings.
      </p>
    </div>
    <Link href="/setup" class="skip">Skip for now — verify later in account settings</Link>
  </AuthLayout>
</template>

<style scoped>
.mail {
  margin-bottom: 20px;
}

.email {
  color: var(--ink);
}

.waiting {
  margin-top: 28px;
  border: 1px solid var(--line);
  border-radius: var(--radius-lg);
  padding: 6px;
  background: var(--tint);
}

.waiting-row {
  background: var(--white);
  border: 1px solid var(--line);
  border-radius: var(--radius);
  padding: 12px 14px;
  display: flex;
  align-items: center;
  gap: 10px;
}

.waiting-text {
  flex: 1;
  font-size: 13px;
}

.small {
  font-size: 12px;
}

.resend {
  margin-top: 20px;
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.hint {
  margin-top: 4px;
  font-size: 13px;
}

.skip {
  margin-top: 20px;
  font-size: 13px;
  color: var(--muted);
}
</style>
