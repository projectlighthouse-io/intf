<script setup lang="ts">
/**
 * Your account: profile, sign-in security, sessions and API tokens. Shown under the
 * settings tab of the pool you came from, so `pool` is the last pool visited.
 */
import { router, useForm } from '@inertiajs/vue3'
import { computed } from 'vue'
import SettingsLayout from '../../layouts/SettingsLayout.vue'
import Button from '../../components/Button.vue'
import CopyField from '../../components/CopyField.vue'
import Notice from '../../components/Notice.vue'
import StatusDot from '../../components/StatusDot.vue'
import { monthYear, wordsAgo } from '../../lib/format'
import type { AccountSession, ApiToken, Passkey, TwoFactorState } from '../../types/account'

const props = defineProps<{
  /** Null while the team has no pool yet. */
  pool: { uuid: string; name: string } | null
  profile: { name: string; email: string }
  password_changed_at: string | null
  two_factor: TwoFactorState
  passkeys: Passkey[]
  sessions: AccountSession[]
  api_tokens: ApiToken[]
  /** The API token just made, with its secret: this page load only. */
  created_token: { name: string; secret: string } | null
  /** A one-off message from the last action. */
  status: string | null
}>()

const form = useForm({ name: props.profile.name, email: props.profile.email })
const opts = { preserveScroll: true }
const emailChanged = computed(() => form.email.trim() !== props.profile.email)

function save() {
  form.patch('/account', {
    ...opts,
    // A new email waits for its link, so the server still sends the old one: start over from it.
    onSuccess: () => {
      form.defaults({ name: props.profile.name, email: props.profile.email })
      form.reset()
    },
  })
}

function active(s: AccountSession): string {
  return s.current ? 'active now' : wordsAgo(s.last_active_at)
}
</script>

<template>
  <SettingsLayout title="Your account" :pool="pool?.uuid" page="account">
    <Notice v-if="status" :title="status" />
    <Notice v-if="created_token" :title="`Token ${created_token.name}`" tone="warn">
      Copy it now: it won’t be shown again.
      <CopyField :text="created_token.secret" framed />
    </Notice>
    <section class="card">
      <div class="card-head"><h1>Your account</h1></div>
      <form class="profile" @submit.prevent="save">
        <div class="grid">
          <div>
            <label for="acc-name">Name</label>
            <input id="acc-name" v-model="form.name" autocomplete="name" />
            <p v-if="form.errors.name" class="error">{{ form.errors.name }}</p>
          </div>
          <div>
            <label for="acc-email">Email</label>
            <input id="acc-email" v-model="form.email" type="email" autocomplete="email" />
            <p v-if="form.errors.email" class="error">{{ form.errors.email }}</p>
          </div>
        </div>
        <!-- Always there, so nothing moves when a field changes. -->
        <div class="save">
          <span v-if="emailChanged" class="muted small">Changing your email sends a link to the new address first.</span>
          <Button type="submit" size="md" :disabled="!form.isDirty" :loading="form.processing">Save</Button>
        </div>
      </form>
    </section>

    <section class="card">
      <div class="card-head"><h2>Security</h2></div>
      <div class="rows">
        <div class="line">
          <div class="grow">
            <div class="strong">Password</div>
            <div class="muted small">{{ password_changed_at ? `Changed ${wordsAgo(password_changed_at)}` : 'Not set, you sign in with a passkey or GitHub/Google' }}</div>
          </div>
          <Button variant="secondary" size="sm" @click="router.visit('/account/password')">{{ password_changed_at ? 'Change' : 'Set' }}</Button>
        </div>
        <div class="line">
          <div class="grow">
            <div class="strong with-state">
              Two-factor
              <span class="state"><StatusDot :tone="two_factor.enabled ? 'ok' : 'idle'" />{{ two_factor.enabled ? 'On' : 'Off' }}</span>
            </div>
            <div class="muted small">
              {{ two_factor.enabled ? `Authenticator app · ${two_factor.backup_codes_left} backup codes left` : 'Add a code from an authenticator app at sign-in' }}
            </div>
          </div>
          <Button variant="secondary" size="sm" @click="router.visit('/account/two-factor')">{{ two_factor.enabled ? 'Manage' : 'Turn on' }}</Button>
        </div>
        <div class="line">
          <div class="grow">
            <div class="strong">Passkeys</div>
            <div class="muted small">{{ passkeys.length ? passkeys.map((p) => p.name).join(' · ') : 'None yet' }}</div>
          </div>
          <Button variant="secondary" size="sm" @click="router.visit('/account/passkeys/create')">Add passkey</Button>
        </div>
      </div>
    </section>

    <section class="card">
      <div class="card-head split">
        <h2>Sessions</h2>
        <button v-if="sessions.length > 1" type="button" class="quiet" @click="router.delete('/account/sessions', opts)">Sign out everywhere else</button>
      </div>
      <div class="list">
        <div v-for="s in sessions" :key="s.uuid" class="item">
          <div class="grow">
            <div class="strong with-state">{{ s.device }} <span v-if="s.current" class="mono tag">this device</span></div>
            <div class="muted small">{{ s.place }} · {{ active(s) }}</div>
          </div>
          <Button v-if="!s.current" variant="secondary" size="sm" @click="router.delete(`/account/sessions/${s.uuid}`, opts)">Sign out</Button>
        </div>
      </div>
    </section>

    <section class="card">
      <div class="card-head split center">
        <div>
          <h2>API tokens</h2>
          <p class="muted small">For the <span class="mono addr">intf</span> CLI and scripts.</p>
        </div>
        <Button variant="secondary" size="md" @click="router.visit('/account/tokens/create')">Create token</Button>
      </div>
      <div class="list">
        <p v-if="!api_tokens.length" class="muted small empty">No tokens.</p>
        <div v-for="t in api_tokens" :key="t.uuid" class="item">
          <div class="grow">
            <div class="strong">{{ t.name }}</div>
            <div class="muted small">
              <span class="mono addr">{{ t.scopes.join(' ') }}</span> · {{ t.last_used_at ? `used ${wordsAgo(t.last_used_at)}` : 'never used' }}
            </div>
          </div>
          <span class="muted small">{{ t.expires_at ? `expires ${monthYear(t.expires_at)}` : 'never expires' }}</span>
          <Button variant="secondary" size="sm" @click="router.delete(`/account/tokens/${t.uuid}`, opts)">Revoke</Button>
        </div>
      </div>
    </section>
  </SettingsLayout>
</template>

<style scoped>
.card {
  background: var(--white);
  border: 1px solid var(--line);
  border-radius: var(--radius-lg);
  overflow: hidden;
}

.card-head {
  padding: 20px 24px;
  border-bottom: 1px solid var(--line);
}

.card-head.split {
  display: flex;
  justify-content: space-between;
  align-items: baseline;
  gap: 12px;
  flex-wrap: wrap;
}

.card-head.center {
  align-items: center;
}

.card-head p {
  margin: 2px 0 0;
}

h1,
h2 {
  margin: 0;
  font-size: 18px;
  font-weight: 500;
  letter-spacing: -0.02em;
}

.profile {
  padding: 24px;
}

.grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(220px, 1fr));
  gap: 16px;
}

label {
  display: block;
  font-weight: 500;
}

input {
  box-sizing: border-box;
  margin-top: 8px;
  width: 100%;
  height: 40px;
  padding: 0 12px;
  border: 1px solid var(--line-strong);
  border-radius: var(--radius-sm);
  font: inherit;
  color: var(--ink);
  background: var(--white);
}

input:focus {
  border-color: var(--accent);
  box-shadow: 0 0 0 4px var(--accent-soft);
  outline: none;
}

.error {
  margin: 6px 0 0;
  font-size: 12px;
  color: var(--danger-text);
}

.save {
  margin-top: 16px;
  display: flex;
  align-items: center;
  justify-content: flex-end;
  gap: 12px;
}

.small {
  font-size: 13px;
}

.strong {
  font-weight: 500;
}

.addr {
  font-size: 12px;
}

.rows {
  padding: 8px 24px;
}

.line {
  display: flex;
  align-items: center;
  gap: 16px;
  padding: 14px 0;
  border-bottom: 1px solid var(--line);
  flex-wrap: wrap;
}

.line:last-child {
  border-bottom: 0;
}

.grow {
  flex: 1 1 240px;
}

.with-state {
  display: flex;
  align-items: center;
  gap: 8px;
}

.state {
  display: flex;
  align-items: center;
  gap: 5px;
  font-weight: 400;
  font-size: 13px;
}

.quiet {
  border: 0;
  background: transparent;
  color: var(--muted);
  font-size: 13px;
}

.quiet:hover {
  color: var(--ink);
}

.list {
  padding: 16px 24px;
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.item {
  display: flex;
  align-items: center;
  gap: 14px;
  padding: 12px 14px;
  border: 1px solid var(--line);
  border-radius: var(--radius);
  flex-wrap: wrap;
}

.item .grow {
  flex: 1 1 220px;
}

.tag {
  font-size: 11px;
  padding: 1px 6px;
  border-radius: 999px;
  border: 1px solid var(--accent-line);
  color: var(--accent-text);
  font-weight: 400;
}

.empty {
  margin: 0;
}
</style>
