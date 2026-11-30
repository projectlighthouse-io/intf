<script setup lang="ts">
/**
 * First-run setup after the owner account exists: panel address, then the first pool.
 * The server sends the DNS/TLS checks for the address step and re-checks while the page polls.
 */
import { Head, useForm, usePage, usePoll } from '@inertiajs/vue3'
import { computed } from 'vue'
import Button from '../../components/Button.vue'
import CommitFooter from '../../components/CommitFooter.vue'
import Icon from '../../components/Icon.vue'
import Logo from '../../components/Logo.vue'
import StatusDot from '../../components/StatusDot.vue'
import type { SharedProps } from '../../types/shared'

type Step = 'panel' | 'pool'

interface Check {
  label: string
  state: 'ok' | 'pending' | 'failed'
  detail: string
}

const props = defineProps<{
  step: Step
  version: string
  domain: string
  wg_port: number
  checks: Check[]
  default_cidr: string
}>()

const commit = computed(() => usePage<SharedProps>().props.commit)
const steps: Array<{ key: Step | 'account'; label: string }> = [
  { key: 'account', label: 'Owner account' },
  { key: 'panel', label: 'Panel address' },
  { key: 'pool', label: 'First pool' },
]
const current = computed(() => steps.findIndex((s) => s.key === props.step))

const panel = useForm({ domain: props.domain, wg_port: props.wg_port })
const pool = useForm({ name: '', mesh_cidr: props.default_cidr })

// Keep the DNS/TLS checks fresh while the user waits on the address step.
usePoll(5000, { only: ['checks'] }, { autoStart: props.step === 'panel' })
</script>

<template>
  <Head title="Set up intf" />
  <div class="page">
    <header>
      <div class="inner">
        <Logo :px="3" />
        <span class="mono version">setup · v{{ version }}</span>
      </div>
    </header>

    <main>
      <ol aria-label="Setup steps" class="steps">
        <template v-for="(s, i) in steps" :key="s.key">
          <li v-if="i > 0" aria-hidden="true" class="dash">—</li>
          <li :aria-current="i === current ? 'step' : undefined" :class="{ done: i < current, now: i === current, todo: i > current }">
            <span v-if="i < current" class="mark done-mark"><Icon name="checkTiny" :size="9" :stroke="1.8" /></span>
            <span v-else-if="i === current" class="mark now-mark live"><span /></span>
            <span v-else class="mark todo-mark" />
            {{ s.label }}
          </li>
        </template>
      </ol>

      <div class="lbl accent">Step {{ current + 1 }} of {{ steps.length }}</div>

      <form v-if="step === 'panel'" @submit.prevent="panel.post('/setup/panel')">
        <h1>Where will intf live?</h1>
        <p class="lede">Machines use this address to join. It needs a DNS record pointing at this server.</p>

        <div class="field">
          <label for="domain">Panel domain</label>
          <p class="help">A subdomain you own, such as panel.yourname.dev</p>
          <div class="prefixed">
            <span class="mono prefix">https://</span>
            <input id="domain" v-model="panel.domain" class="mono" autocomplete="off" />
          </div>
          <p v-if="panel.errors.domain" class="error">{{ panel.errors.domain }}</p>
        </div>

        <div class="checks">
          <ul>
            <li v-for="c in checks" :key="c.label">
              <StatusDot :tone="c.state === 'failed' ? 'danger' : 'ok'" :live="c.state === 'pending'" />
              <span class="check-label">{{ c.label }}</span>
              <span class="mono check-detail">{{ c.detail }}</span>
            </li>
          </ul>
        </div>

        <div class="field">
          <label for="port">WireGuard port</label>
          <p class="help">UDP. This server must accept it. Default is fine for most people.</p>
          <input id="port" v-model.number="panel.wg_port" class="mono port" inputmode="numeric" />
        </div>

        <div class="footer">
          <Button variant="ghost" href="/setup/account">Back</Button>
          <Button type="submit" :loading="panel.processing">Continue<Icon name="arrowRight" :size="14" :stroke="1.6" /></Button>
        </div>
      </form>

      <form v-else @submit.prevent="pool.post('/setup/pool')">
        <h1>Name your first pool.</h1>
        <p class="lede">A pool is one private network. Machines in it can reach each other.</p>

        <div class="field">
          <label for="pool-name">Pool name</label>
          <p class="help">Lowercase letters, digits and dashes, such as home or edge</p>
          <input id="pool-name" v-model="pool.name" class="mono wide" autocomplete="off" />
          <p v-if="pool.errors.name" class="error">{{ pool.errors.name }}</p>
        </div>

        <div class="field">
          <label for="cidr">Address range</label>
          <p class="help">Private range the pool’s machines get addresses from. The default fits 254 machines.</p>
          <input id="cidr" v-model="pool.mesh_cidr" class="mono port" autocomplete="off" />
        </div>

        <div class="footer">
          <Button variant="ghost" href="/setup/panel">Back</Button>
          <Button type="submit" :loading="pool.processing">Create pool<Icon name="arrowRight" :size="14" :stroke="1.6" /></Button>
        </div>
      </form>
    </main>

    <CommitFooter :commit="commit" />
  </div>
</template>

<style scoped>
.page {
  min-height: 100vh;
  display: flex;
  flex-direction: column;
}

header {
  border-bottom: 1px solid var(--line);
}

.inner {
  max-width: var(--content);
  margin: 0 auto;
  padding: 0 24px;
  height: 56px;
  display: flex;
  align-items: center;
  justify-content: space-between;
}

.version {
  font-size: 12px;
  color: var(--muted);
}

main {
  width: 100%;
  max-width: 560px;
  margin: 0 auto;
  padding: 56px 24px;
  box-sizing: border-box;
}

.steps {
  list-style: none;
  margin: 0 0 32px;
  padding: 0;
  display: flex;
  gap: 8px;
  flex-wrap: wrap;
  font-size: 13px;
}

.steps li {
  display: flex;
  align-items: center;
  gap: 8px;
}

.steps .dash {
  color: var(--line-strong);
}

.steps .now {
  font-weight: 500;
}

.steps .todo {
  color: var(--faint);
}

.mark {
  width: 18px;
  height: 18px;
  border-radius: 50%;
  box-sizing: border-box;
  display: flex;
  align-items: center;
  justify-content: center;
}

.done-mark {
  background: var(--ink);
  color: var(--white);
}

.now-mark {
  border: 1.5px solid var(--accent);
}

.now-mark span {
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: var(--accent);
}

.todo-mark {
  border: 1.5px solid var(--line-strong);
}

.accent {
  color: var(--accent-text);
}

h1 {
  margin-top: 8px;
  font-size: 28px;
  font-weight: 500;
  letter-spacing: -0.02em;
  line-height: 1.2;
}

.lede {
  margin-top: 8px;
  color: var(--muted);
  font-size: 16px;
}

.field {
  margin-top: 28px;
}

.checks + .field {
  margin-top: 20px;
}

label {
  display: block;
  font-weight: 500;
}

.help {
  margin: 2px 0 8px;
  color: var(--muted);
  font-size: 13px;
}

.error {
  margin-top: 6px;
  font-size: 12px;
  color: var(--danger-text);
}

.prefixed {
  display: flex;
  border: 1px solid var(--line-strong);
  border-radius: var(--radius-sm);
  overflow: hidden;
}

.prefixed:focus-within {
  border: 1.5px solid var(--accent);
  box-shadow: 0 0 0 4px var(--accent-soft);
}

.prefix {
  padding: 0 10px;
  display: flex;
  align-items: center;
  background: var(--tint);
  border-right: 1px solid var(--line);
  color: var(--muted);
  font-size: 13px;
}

.prefixed input {
  flex: 1;
  min-width: 0;
  height: 40px;
  padding: 0 12px;
  border: 0;
  outline: none;
  font-size: 14px;
  color: var(--ink);
}

.port,
.wide {
  box-sizing: border-box;
  height: 40px;
  padding: 0 12px;
  border: 1px solid var(--line-strong);
  border-radius: var(--radius-sm);
  font-size: 14px;
  color: var(--ink);
}

.port {
  width: 140px;
}

.wide {
  width: 100%;
}

.port:focus,
.wide:focus {
  border: 1.5px solid var(--accent);
  box-shadow: 0 0 0 4px var(--accent-soft);
  outline: none;
}

.checks {
  margin-top: 20px;
  border: 1px solid var(--line);
  border-radius: var(--radius-lg);
  padding: 6px;
  background: var(--tint);
}

.checks ul {
  list-style: none;
  margin: 0;
  padding: 6px 10px;
  background: var(--white);
  border: 1px solid var(--line);
  border-radius: var(--radius);
  display: flex;
  flex-direction: column;
}

.checks li {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 8px 0;
  border-bottom: 1px solid var(--line);
}

.checks li:last-child {
  border-bottom: 0;
}

.check-label {
  flex: 1;
}

.check-detail {
  font-size: 12px;
  color: var(--muted);
}

.footer {
  margin-top: 32px;
  padding-top: 20px;
  border-top: 1px solid var(--line);
  display: flex;
  justify-content: space-between;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}
</style>
