<script setup lang="ts">
/**
 * Join tokens for a pool. After create, the server redirects back with `created` holding
 * the secret once; it is never sent again.
 */
import { Link, router } from '@inertiajs/vue3'
import { computed, ref } from 'vue'
import SettingsLayout from '../../layouts/SettingsLayout.vue'
import Button from '../../components/Button.vue'
import CreateTokenDialog from '../../components/CreateTokenDialog.vue'
import Icon from '../../components/Icon.vue'
import StatusDot from '../../components/StatusDot.vue'
import { copyText } from '../../lib/clipboard'
import { now } from '../../lib/clock'
import { clockTime } from '../../lib/format'
import type { PoolSummary } from '../../types/models'
import type { CreatedToken, JoinTokenRow, TokenState } from '../../types/tokens'

const props = defineProps<{ pool: PoolSummary; tokens: JoinTokenRow[]; created: CreatedToken | null }>()

const base = computed(() => `/pools/${props.pool.uuid}`)
const creating = ref(false)
const copied = ref(false)

async function copy() {
  if (!props.created) return
  copied.value = await copyText(props.created.secret, document.getElementById('new-token'))
}

function revoke(token: JoinTokenRow) {
  router.delete(`${base.value}/tokens/${token.uuid}`, { preserveScroll: true })
}

const DAY = 86_400_000

function createdWhen(iso: string): string {
  const ms = now() - Date.parse(iso)
  if (ms < 60_000) return 'just now'
  if (ms < DAY) return `${Math.round(ms / 3_600_000) || 1} h ago`
  return `${Math.round(ms / DAY)} days ago`
}

function shortDate(iso: string): string {
  return new Date(iso).toLocaleDateString('en-GB', { month: 'short', day: 'numeric', timeZone: 'UTC' }).replace(/(\d+) (\w+)/, '$2 $1')
}

function expiry(t: JoinTokenRow): string {
  if (t.state === 'expired') return `expired ${shortDate(t.expires_at)}`
  if (t.state !== 'active') return '—'
  const ms = Date.parse(t.expires_at) - now()
  if (ms < 3_600_000) return `expires in ${Math.max(1, Math.round(ms / 60_000))} min`
  if (ms < DAY) return `expires in ${Math.round(ms / 3_600_000)} h`
  return `expires in ${Math.round(ms / DAY)} days`
}

const stateLabel: Record<TokenState, string> = { active: 'Active', used: 'Used', expired: 'Expired', revoked: 'Revoked' }
</script>

<template>
  <SettingsLayout :title="`Join tokens · ${pool.name}`" :pool="pool.uuid" page="tokens">
    <section class="card">
      <div class="card-head">
        <div>
          <h1>Join tokens</h1>
          <p class="muted small">A token lets a machine join {{ pool.name }}. Single-use by default.</p>
        </div>
        <Button @click="creating = true"><Icon name="plus" :size="14" />Create token</Button>
      </div>

      <div v-if="created" role="status" class="created">
        <div class="created-title"><Icon name="check" :size="16" class="ok" />Token “{{ created.name }}” created</div>
        <p class="muted small">Copy it now. It won’t be shown again.</p>
        <div class="secret">
          <code id="new-token" class="mono">{{ created.secret }}</code>
          <button type="button" class="hover-tint" @click="copy">
            <Icon :name="copied ? 'checkSmall' : 'copy'" :size="14" :class="{ ok: copied }" />{{ copied ? 'Copied' : 'Copy' }}
          </button>
        </div>
      </div>

      <p v-if="!tokens.length" class="empty muted">No tokens yet. Create one, then run the install command on the machine.</p>
      <div v-else class="list">
        <div v-for="t in tokens" :key="t.uuid" class="row" :class="{ spent: t.state === 'expired' || t.state === 'revoked' }">
          <div class="who">
            <div class="name">
              <span class="strong">{{ t.name }}</span>
              <span v-if="t.max_uses > 1" class="mono tag">reusable</span>
            </div>
            <div class="meta">
              <span class="mono addr">{{ t.prefix }}…</span>
              <template v-if="t.used_by">
                · used by <Link :href="`${base}/machines/${t.used_by.uuid}`" class="ink">{{ t.used_by.name }}</Link> at
                <span class="mono addr">{{ clockTime(t.used_by.at).slice(0, 5) }}</span>
              </template>
              <template v-else-if="t.state === 'active'">
                <template v-if="t.labels.length">
                  · labels <span class="mono addr">{{ t.labels.join(', ') }}</span>
                </template>
                · created {{ createdWhen(t.created_at) }}
              </template>
              <template v-else-if="!t.uses"> · never used</template>
            </div>
          </div>
          <div class="uses">{{ t.uses }} of {{ t.max_uses }} used</div>
          <div class="expires">{{ expiry(t) }}</div>
          <div class="state" :class="t.state">
            <StatusDot :tone="t.state === 'active' ? 'ok' : 'idle'" />{{ stateLabel[t.state] }}
          </div>
          <Button v-if="t.state === 'active'" variant="secondary" size="sm" @click="revoke(t)">Revoke</Button>
          <span v-else class="no-action" />
        </div>
      </div>
    </section>

    <template #overlay>
      <CreateTokenDialog v-if="creating" :action="`${base}/tokens`" @close="creating = false" />
    </template>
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
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 16px;
  flex-wrap: wrap;
}

h1 {
  margin: 0;
  font-size: 18px;
  font-weight: 500;
  letter-spacing: -0.02em;
}

.card-head p {
  margin: 2px 0 0;
}

.small {
  font-size: 13px;
}

.strong {
  font-weight: 500;
}

.ok {
  color: var(--accent-text);
}

.created {
  margin: 20px 24px 0;
  border: 1px solid var(--accent-line);
  background: rgba(77, 182, 160, 0.06);
  border-radius: var(--radius);
  padding: 16px;
}

.created-title {
  display: flex;
  align-items: center;
  gap: 8px;
  font-weight: 500;
}

.created p {
  margin: 4px 0 10px;
}

.secret {
  display: flex;
  border: 1px solid var(--line);
  border-radius: var(--radius-sm);
  overflow: hidden;
  background: var(--white);
}

.secret code {
  flex: 1;
  min-width: 0;
  padding: 10px 12px;
  font-size: 13px;
  overflow-x: auto;
  white-space: nowrap;
}

.secret button {
  flex: none;
  border: 0;
  border-left: 1px solid var(--line);
  background: var(--white);
  padding: 0 14px;
  font-size: 13px;
  font-weight: 500;
  display: flex;
  align-items: center;
  gap: 6px;
}

.empty {
  padding: 24px;
  margin: 0;
}

.list {
  padding: 20px 24px 24px;
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.row {
  display: flex;
  align-items: center;
  gap: 16px;
  flex-wrap: wrap;
  padding: 12px 14px;
  border: 1px solid var(--line);
  border-radius: var(--radius);
}

.row.spent {
  color: var(--muted);
}

.who {
  flex: 1 1 240px;
  min-width: 0;
}

.name {
  display: flex;
  gap: 8px;
  align-items: center;
  flex-wrap: wrap;
}

.tag {
  font-size: 11px;
  padding: 1px 6px;
  border-radius: 999px;
  border: 1px solid var(--line);
  color: var(--muted);
}

.meta {
  color: var(--muted);
  font-size: 13px;
  margin-top: 2px;
}

.addr {
  font-size: 12px;
}

.ink {
  color: var(--ink);
}

.uses {
  width: 110px;
  font-size: 13px;
}

.expires {
  width: 120px;
  font-size: 13px;
  color: var(--muted);
}

.state {
  width: 90px;
  display: flex;
  align-items: center;
  gap: 6px;
  font-size: 13px;
}

.state.used,
.state.revoked {
  color: var(--muted);
}

.state.used :deep(.dot) {
  background: var(--faint);
}

.no-action {
  width: 72px;
}
</style>
