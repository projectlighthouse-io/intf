<script setup lang="ts">
/** Two-factor settings: turn on (scan, confirm, save backup codes), new codes, turn off, trusted browsers. */
import { Link, router, useForm } from '@inertiajs/vue3'
import { ref } from 'vue'
import AuthLayout from '../../layouts/AuthLayout.vue'
import Button from '../../components/Button.vue'
import CodeInput from '../../components/CodeInput.vue'
import CopyField from '../../components/CopyField.vue'
import Icon from '../../components/Icon.vue'
import Notice from '../../components/Notice.vue'
import { copyText } from '../../lib/clipboard'
import { wordsAgo } from '../../lib/format'

interface TrustedDevice {
  uuid: string
  user_agent: string | null
  ip: string | null
  expires_at: number
  last_used_at: number | null
}

defineProps<{
  status: { enabled: boolean; confirming: boolean; backup_codes_left: number }
  setup: { secret: string; uri: string; qr_svg: string } | null
  backup_codes: string[] | null
  devices: TrustedDevice[]
}>()

const form = useForm({ code: '' })
const opts = { preserveScroll: true }
const iso = (unix: number) => new Date(unix * 1000).toISOString()

const codesBox = ref<HTMLElement>()
const copied = ref(false)
async function copyCodes(codes: string[]) {
  if (!(await copyText(codes.join('\n'), codesBox.value))) return
  copied.value = true
  setTimeout(() => (copied.value = false), 1200)
}
</script>

<template>
  <AuthLayout title="Two-factor">
    <template #top><Link href="/account" class="back"><Icon name="arrowLeft" :size="14" />Back to your account</Link></template>

    <h2>Two-factor</h2>

    <Notice v-if="backup_codes" title="Save your backup codes" tone="warn" class="block">
      Each works once if you lose your phone. This is the only time they’re shown.
      <ol ref="codesBox" class="codes mono">
        <li v-for="c in backup_codes" :key="c">{{ c }}</li>
      </ol>
      <Button variant="secondary" size="md" class="copy-codes" @click="copyCodes(backup_codes)">
        <Icon :name="copied ? 'checkSmall' : 'copy'" :size="14" />{{ copied ? 'Copied' : 'Copy all' }}
      </Button>
    </Notice>

    <template v-if="status.enabled">
      <p class="sub">On. Sign-in asks for a code from your authenticator app. {{ status.backup_codes_left }} backup codes left.</p>
      <div class="actions">
        <Button variant="secondary" @click="router.post('/account/two-factor/backup-codes', {}, opts)">New backup codes</Button>
        <Button variant="secondary" @click="router.delete('/account/two-factor', opts)">Turn off</Button>
      </div>
      <h3 v-if="devices.length">Trusted browsers</h3>
      <ul class="devices">
        <li v-for="d in devices" :key="d.uuid">
          <div>
            <div>{{ d.user_agent ?? 'Unknown browser' }}</div>
            <div class="muted small">{{ d.ip }} · {{ d.last_used_at ? `used ${wordsAgo(iso(d.last_used_at))}` : 'not used yet' }}</div>
          </div>
          <Button variant="secondary" size="sm" @click="router.delete(`/account/two-factor/devices/${d.uuid}`, opts)">Forget</Button>
        </li>
      </ul>
    </template>

    <template v-else-if="status.confirming && setup">
      <p class="sub">Scan this with your authenticator app, then type the code it shows.</p>
      <div class="qr" v-html="setup.qr_svg" />
      <CopyField :text="setup.secret" />
      <form @submit.prevent="form.post('/account/two-factor/confirm', { ...opts, onFinish: () => form.reset() })">
        <CodeInput v-model="form.code" autofocus />
        <p v-if="form.errors.code" class="error">{{ form.errors.code }}</p>
        <Button type="submit" size="xl" block :loading="form.processing">Turn on</Button>
      </form>
    </template>

    <template v-else>
      <p class="sub">Off. Add a code from an authenticator app to every sign-in.</p>
      <Button size="xl" block @click="router.post('/account/two-factor', {}, opts)">Set up two-factor</Button>
    </template>
  </AuthLayout>
</template>

<style scoped>
.block {
  margin-bottom: 20px;
}

.actions {
  display: flex;
  gap: 8px;
}

h3 {
  margin: 24px 0 8px;
  font-size: 14px;
  font-weight: 500;
}

.devices {
  list-style: none;
  margin: 0;
  padding: 0;
  display: grid;
  gap: 8px;
}

.devices li {
  display: flex;
  justify-content: space-between;
  align-items: center;
  gap: 12px;
}

.qr {
  width: 192px;
  margin: 12px auto;
}

.qr :deep(svg) {
  width: 100%;
  height: auto;
}

.small {
  font-size: 12px;
}

.error {
  margin: 8px 0 0;
  font-size: 12px;
  color: var(--danger-text);
}
/* Ten codes as a list that wraps into columns; a code never breaks across lines. */
.codes {
  margin: 10px 0 0;
  padding: 12px 14px;
  list-style: none;
  border: 1px solid var(--line);
  border-radius: var(--radius);
  background: var(--white);
  color: var(--ink);
  font-size: 13px;
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(190px, 1fr));
  gap: 6px 24px;
}

.codes li {
  white-space: nowrap;
}

.copy-codes {
  margin-top: 10px;
}
</style>
