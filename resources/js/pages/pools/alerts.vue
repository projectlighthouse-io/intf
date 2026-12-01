<script setup lang="ts">
/**
 * A pool's alerts: what you hear about (one row per kind: on/off, its channels, its
 * threshold or duration) and where (channels, with "Send test"). The bell always gets
 * alerts that are on; channels are on top of that.
 */
import { router } from '@inertiajs/vue3'
import { computed, ref } from 'vue'
import SettingsLayout from '../../layouts/SettingsLayout.vue'
import AddChannelDialog from '../../components/AddChannelDialog.vue'
import AlertRuleDialog from '../../components/AlertRuleDialog.vue'
import Button from '../../components/Button.vue'
import Icon from '../../components/Icon.vue'
import Notice from '../../components/Notice.vue'
import Toggle from '../../components/Toggle.vue'
import type { IconName } from '../../components/icons'
import { copyText } from '../../lib/clipboard'
import { clockTime } from '../../lib/format'
import type { AlertsPage, ChannelKind, ChannelRow, RuleRow } from '../../types/alerts'

const props = defineProps<AlertsPage>()

const base = computed(() => `/pools/${props.pool.uuid}`)
const editing = ref<RuleRow | null>(null)
const adding = ref(false)
const copied = ref(false)

const byUuid = computed(() => new Map(props.channels.map((c) => [c.uuid, c])))

function minutes(secs: number): string {
  return secs < 60 ? `${secs} s` : `${Math.round(secs / 60)} min`
}

function setEnabled(r: RuleRow, enabled: boolean) {
  router.patch(
    `${base.value}/alert-rules/${r.kind}`,
    { enabled, threshold_pct: r.threshold_pct, for_secs: r.for_secs, channels: r.channels },
    { preserveScroll: true },
  )
}

function test(c: ChannelRow) {
  router.post(`${base.value}/alert-channels/${c.uuid}/test`, {}, { preserveScroll: true })
}

function remove(c: ChannelRow) {
  router.delete(`${base.value}/alert-channels/${c.uuid}`, { preserveScroll: true })
}

async function copy() {
  if (props.created) copied.value = await copyText(props.created.secret, document.getElementById('new-secret'))
}

const icon: Record<ChannelKind, IconName> = { email: 'mail', discord: 'message', slack: 'message', ntfy: 'bell', webhook: 'info' }
const kindLabel: Record<ChannelKind, string> = { email: 'Email', discord: 'Discord', slack: 'Slack', ntfy: 'ntfy', webhook: 'Webhook' }

function lastSeen(c: ChannelRow): string {
  const sent = c.last_sent_at ? Date.parse(c.last_sent_at) : 0
  const failed = c.last_failed_at ? Date.parse(c.last_failed_at) : 0
  if (failed > sent && c.last_failed_at) return `last failed ${clockTime(c.last_failed_at).slice(0, 5)}`
  if (c.last_sent_at) return `last sent ${clockTime(c.last_sent_at).slice(0, 5)}`
  return 'nothing sent yet'
}

function failedLast(c: ChannelRow): boolean {
  return !!c.last_failed_at && (!c.last_sent_at || Date.parse(c.last_failed_at) > Date.parse(c.last_sent_at))
}
</script>

<template>
  <SettingsLayout :title="`Alerts · ${pool.name}`" :pool="pool.uuid" page="alerts">
    <div class="stack">
      <Notice v-if="status" :tone="status.includes('failed') ? 'danger' : 'ok'" :title="status" />

      <section class="card">
        <div class="card-head">
          <h1>Alerts</h1>
          <p class="muted small">What you hear about, and where. Applies to every machine in {{ pool.name }}.</p>
        </div>
        <div class="rules">
          <div v-for="r in rules" :key="r.kind" class="rule">
            <div class="what">
              <div class="strong">{{ r.title }}</div>
              <div class="muted small help">
                {{ r.help }}
                <template v-if="r.threshold_pct !== null"> <span class="chip mono">{{ r.threshold_pct }}%</span> for</template>
                <span v-if="r.for_secs !== null" class="chip mono">{{ minutes(r.for_secs) }}</span>
              </div>
            </div>
            <div class="where">
              <template v-if="r.channels.length">
                <span v-for="c in r.channels" :key="c" class="chip mono">{{ byUuid.get(c)?.kind }}</span>
              </template>
              <span v-else class="muted small">{{ r.enabled ? 'bell only' : 'no channels' }}</span>
              <Button v-if="can_manage" variant="ghost" size="sm" @click="editing = r">Edit</Button>
            </div>
            <Toggle
              :model-value="r.enabled"
              :label="`${r.title} on`"
              :disabled="!can_manage"
              @update:model-value="(on: boolean) => setEnabled(r, on)"
            />
          </div>
        </div>
      </section>

      <section class="card">
        <div class="card-head">
          <h2>Channels</h2>
        </div>
        <div v-if="created" role="status" class="created">
          <div class="strong"><Icon name="check" :size="16" class="ok" /> Webhook “{{ created.name }}” added</div>
          <p class="muted small">
            Its signing secret: check <span class="mono">X-Intf-Signature</span> (HMAC-SHA256 of
            <span class="mono">timestamp.body</span>). Copy it now; it won’t be shown again.
          </p>
          <div class="secret">
            <code id="new-secret" class="mono">{{ created.secret }}</code>
            <button type="button" class="hover-tint" @click="copy">
              <Icon :name="copied ? 'checkSmall' : 'copy'" :size="14" />{{ copied ? 'Copied' : 'Copy' }}
            </button>
          </div>
        </div>
        <div class="list">
          <div v-for="c in channels" :key="c.uuid" class="row">
            <span class="tile"><Icon :name="icon[c.kind]" :size="16" /></span>
            <div class="who">
              <div class="strong">{{ kindLabel[c.kind] }}</div>
              <div class="muted small">
                {{ c.name }} · <span :class="{ err: failedLast(c) }">{{ lastSeen(c) }}</span>
              </div>
              <div v-if="failedLast(c) && c.last_error" class="err small">{{ c.last_error }}</div>
            </div>
            <div v-if="can_manage" class="actions">
              <Button variant="secondary" size="sm" @click="test(c)">Send test</Button>
              <Button variant="ghost" size="sm" danger @click="remove(c)">Remove</Button>
            </div>
          </div>
          <div v-if="can_manage" class="row add">
            <span class="tile"><Icon name="plus" :size="16" /></span>
            <div class="who">
              <div class="strong">Add a channel</div>
              <div class="muted small">Email, Discord, Slack, ntfy or any webhook</div>
            </div>
            <Button variant="secondary" size="sm" @click="adding = true">Add</Button>
          </div>
        </div>
      </section>

      <section v-if="failures.length" class="card">
        <div class="card-head">
          <h2>Couldn’t deliver</h2>
          <p class="muted small">Messages that failed every retry.</p>
        </div>
        <div class="list">
          <div v-for="(f, i) in failures" :key="i" class="row">
            <div class="who">
              <div class="strong">{{ f.title }}</div>
              <div class="muted small">{{ f.channel }} · {{ f.attempts }} tries · <span class="err">{{ f.error }}</span></div>
            </div>
            <span class="mono muted small">{{ clockTime(f.at).slice(0, 5) }}</span>
          </div>
        </div>
      </section>
    </div>

    <template #overlay>
      <AlertRuleDialog
        v-if="editing"
        :action="`${base}/alert-rules/${editing.kind}`"
        :rule="editing"
        :channels="channels"
        @close="editing = null"
      />
      <AddChannelDialog v-if="adding" :action="`${base}/alert-channels`" @close="adding = false" />
    </template>
  </SettingsLayout>
</template>

<style scoped>
.stack {
  display: flex;
  flex-direction: column;
  gap: 16px;
}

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

h1,
h2 {
  margin: 0;
  font-size: 18px;
  font-weight: 500;
  letter-spacing: -0.02em;
}

.card-head p {
  margin: 4px 0 0;
}

.small {
  font-size: 13px;
}

.strong {
  font-weight: 500;
}

.ok {
  color: var(--accent-text);
  vertical-align: -3px;
}

.rules {
  padding: 4px 24px;
}

.rule {
  display: flex;
  align-items: center;
  gap: 16px;
  padding: 16px 0;
  flex-wrap: wrap;
}

.rule + .rule {
  border-top: 1px solid var(--line);
}

.what {
  flex: 1 1 260px;
  min-width: 0;
}

.help {
  margin-top: 2px;
}

.where {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
}

.chip {
  font-size: 11px;
  padding: 2px 7px;
  border: 1px solid var(--line);
  border-radius: 999px;
  color: var(--ink);
  background: var(--white);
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
  gap: 14px;
  padding: 12px 14px;
  border: 1px solid var(--line);
  border-radius: var(--radius);
  flex-wrap: wrap;
}

.row.add {
  border-style: dashed;
}

.tile {
  flex: none;
  width: 36px;
  height: 36px;
  border: 1px solid var(--line);
  border-radius: var(--radius-sm);
  display: flex;
  align-items: center;
  justify-content: center;
  background: var(--page);
}

.who {
  flex: 1 1 200px;
  min-width: 0;
}

.actions {
  display: flex;
  gap: 6px;
}

.err {
  color: var(--danger-text);
}

.created {
  margin: 20px 24px 0;
  border: 1px solid var(--accent-line);
  background: rgba(77, 182, 160, 0.06);
  border-radius: var(--radius);
  padding: 16px;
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
</style>
