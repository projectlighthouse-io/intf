<script setup lang="ts">
/**
 * Split layout for signed-out pages: a dotted panel on the left that says what intf is,
 * the form on the right. `side="steps"` shows the three getting-started steps (sign-up).
 * The machine list on the left is illustration only (aria-hidden), not live data.
 */
import { Head, Link, usePage } from '@inertiajs/vue3'
import { computed } from 'vue'
import CommitFooter from '../components/CommitFooter.vue'
import IconTile from '../components/IconTile.vue'
import Logo from '../components/Logo.vue'
import StatusDot from '../components/StatusDot.vue'
import type { IconName } from '../components/icons'
import type { SharedProps } from '../types/shared'

withDefaults(defineProps<{ title: string; side?: 'machines' | 'steps'; note?: string }>(), {
  side: 'machines',
  note: 'Self-hosted. Your login never leaves this server.',
})

const commit = computed(() => usePage<SharedProps>().props.commit)

const sample: Array<{ icon: IconName; name: string; where: string; ip: string; opacity: number; live: boolean }> = [
  { icon: 'droplet', name: 'do-lon1-01', where: 'hub · London', ip: '10.80.0.1', opacity: 1, live: true },
  { icon: 'mac', name: 'mac-mini', where: 'home · behind NAT', ip: '10.80.0.2', opacity: 0.8, live: false },
  { icon: 'pi', name: 'pi-4', where: 'home · behind NAT', ip: '10.80.0.3', opacity: 0.55, live: false },
]
</script>

<template>
  <Head :title="title" />
  <div class="split">
    <div class="panel">
      <Link href="/" aria-label="intf home" class="home"><Logo :px="5" /></Link>

      <div v-if="side === 'machines'">
        <h1>All your machines, one cloud.</h1>
        <p class="pitch">Cloud servers and the computers at home, on one private network you run yourself.</p>
        <div class="sample hide-sm" aria-hidden="true">
          <div class="sample-list">
            <div class="sample-head">
              <span class="lbl">sam-home</span><span class="mono count">3 / 3 up</span>
            </div>
            <div v-for="m in sample" :key="m.name" class="sample-row" :style="{ opacity: m.opacity }">
              <IconTile :icon="m.icon" :size="32" />
              <span class="sample-text">
                <span class="sample-name">{{ m.name }}</span>
                <span class="sample-where">{{ m.where }}</span>
              </span>
              <span class="mono sample-ip">{{ m.ip }}</span>
              <StatusDot :live="m.live" />
            </div>
          </div>
        </div>
      </div>

      <div v-else>
        <h1 class="steps-title">Your own cloud, in three steps.</h1>
        <p class="pitch">No ports to open, no YAML. It takes about two minutes.</p>
        <ol class="steps hide-sm">
          <li class="step current">
            <span class="mono num live">1</span>
            <span><span class="step-title">Create your account</span><span class="step-detail">You’re here.</span></span>
          </li>
          <li class="step" style="opacity: 0.85">
            <span class="mono num">2</span>
            <span class="step-body">
              <span class="step-title">Run one command on a machine</span>
              <code class="mono step-code">curl -fsSL https://get.intf.dev | sudo sh</code>
            </span>
          </li>
          <li class="step" style="opacity: 0.6">
            <span class="mono num">3</span>
            <span>
              <span class="step-title">It joins your private mesh</span>
              <span class="mono step-mesh">your-machine → 10.80.0.1</span>
            </span>
          </li>
        </ol>
      </div>

      <div class="hide-sm mono status-line">
        <StatusDot live />3 machines · 3 links up · WireGuard
      </div>
    </div>

    <div class="form-side">
      <div class="top"><slot name="top" /></div>
      <main class="vt-page">
        <slot />
      </main>
      <p class="note">{{ note }}</p>
      <CommitFooter :commit="commit" compact />
    </div>
  </div>
</template>

<style scoped>
.split {
  min-height: 100vh;
  display: flex;
  flex-wrap: wrap;
}

.panel {
  flex: 1 1 520px;
  min-width: 0;
  background-color: var(--tint);
  background-image: radial-gradient(#e2e3e0 1px, transparent 1px);
  background-size: 16px 16px;
  border-right: 1px solid var(--line);
  display: flex;
  flex-direction: column;
  justify-content: space-between;
  gap: 40px;
  padding: 40px 48px;
  box-sizing: border-box;
  overflow: hidden;
}

.home {
  align-self: flex-start;
}

h1 {
  font-size: 40px;
  font-weight: 600;
  letter-spacing: -0.03em;
  line-height: 1.1;
  max-width: 14ch;
}

h1.steps-title {
  max-width: 15ch;
}

.pitch {
  margin-top: 14px;
  color: var(--muted);
  font-size: 16px;
  max-width: 42ch;
}

.sample {
  margin-top: 32px;
  max-width: 440px;
  border: 1px solid var(--line);
  border-radius: 12px;
  padding: 8px;
  background: rgba(255, 255, 255, 0.6);
  mask-image: linear-gradient(180deg, #000 60%, transparent);
}

.sample-list {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.sample-head {
  display: flex;
  justify-content: space-between;
  padding: 4px 6px 6px;
}

.count {
  font-size: 11px;
  color: var(--muted);
}

.sample-row {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 10px 12px;
  border: 1px solid var(--line);
  border-radius: var(--radius);
  background: var(--white);
}

.sample-text {
  flex: 1;
  min-width: 0;
}

.sample-name {
  display: block;
  font-weight: 500;
}

.sample-where {
  display: block;
  color: var(--muted);
  font-size: 12px;
}

.sample-ip {
  font-size: 12px;
  color: var(--muted);
}

.steps {
  list-style: none;
  margin: 32px 0 0;
  padding: 0;
  max-width: 440px;
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.step {
  display: flex;
  gap: 14px;
  align-items: flex-start;
  padding: 14px;
  background: var(--white);
  border: 1px solid var(--line);
  border-radius: var(--radius-lg);
}

.step.current {
  border: 1.5px solid var(--accent);
  box-shadow: 0 0 0 4px var(--accent-soft);
}

.num {
  flex: none;
  width: 24px;
  height: 24px;
  border-radius: 50%;
  border: 1.5px solid var(--line-strong);
  box-sizing: border-box;
  display: flex;
  align-items: center;
  justify-content: center;
  font-size: 11px;
  color: var(--muted);
}

.current .num {
  border-color: var(--accent);
  color: var(--accent-text);
}

.step-body {
  min-width: 0;
}

.step-title {
  display: block;
  font-weight: 500;
}

.step-detail {
  display: block;
  color: var(--muted);
  font-size: 13px;
}

.step-code {
  display: block;
  margin-top: 6px;
  font-size: 12px;
  color: var(--muted);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.step-mesh {
  display: block;
  margin-top: 2px;
  font-size: 12px;
  color: var(--muted);
}

.status-line {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 12px;
  color: var(--muted);
}

.form-side {
  flex: 1 1 460px;
  min-width: 0;
  background: var(--white);
  display: flex;
  flex-direction: column;
  padding: 32px 40px 64px;
  box-sizing: border-box;
}

.top {
  display: flex;
  justify-content: flex-end;
  gap: 8px;
  align-items: center;
  font-size: 13px;
  color: var(--muted);
}

.top :deep(a) {
  font-weight: 500;
  color: var(--ink);
}

.top :deep(a.back) {
  display: flex;
  align-items: center;
  gap: 6px;
  font-weight: 400;
  color: var(--muted);
}

main {
  flex: 1;
  display: flex;
  flex-direction: column;
  justify-content: center;
  width: 100%;
  max-width: 380px;
  margin: 0 auto;
  padding: 40px 0;
}

main :deep(h2) {
  font-size: 28px;
  font-weight: 500;
  letter-spacing: -0.02em;
}

main :deep(.sub) {
  margin-top: 6px;
  color: var(--muted);
}

main :deep(.host) {
  font-size: 13px;
  color: var(--ink);
}

main :deep(form) {
  margin-top: 28px;
  display: flex;
  flex-direction: column;
  gap: 16px;
}

.note {
  text-align: center;
  color: var(--muted);
  font-size: 12px;
}

@media (max-width: 640px) {
  .panel {
    padding: 24px;
    gap: 24px;
  }
}
</style>
