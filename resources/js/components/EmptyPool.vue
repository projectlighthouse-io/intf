<script setup lang="ts">
/** Day-zero state of a pool: what to do first, and a sketch of where machines will land. */
import Button from './Button.vue'
import Icon from './Icon.vue'

defineProps<{ addHref: string; firstIp: string; nextIps: [string, string] }>()
</script>

<template>
  <div class="empty">
    <div class="text">
      <div class="lbl accent">Day zero</div>
      <h2>Add the first machine to your pool.</h2>
      <p class="lede">
        Run one command on any Linux server, Mac or Raspberry Pi. It joins a private WireGuard network. No ports to
        open.
      </p>
      <div class="actions">
        <Button :href="addHref"><Icon name="plus" :size="14" />Add machine</Button>
        <Button variant="secondary" href="/docs/mesh">How the mesh works</Button>
      </div>
      <div class="tip">
        <Icon name="info" :size="16" class="tip-icon" />
        <p>
          Start with a machine that has a public IP, such as a cloud server. It becomes the
          <span class="ink">hub</span>, so home machines behind a router can reach it.
        </p>
      </div>
    </div>

    <div class="sketch" aria-hidden="true">
      <svg class="lines" viewBox="0 0 100 100" preserveAspectRatio="none" width="100%" height="100%">
        <line x1="50" y1="28" x2="26" y2="72" />
        <line x1="50" y1="28" x2="74" y2="72" />
      </svg>
      <div class="node first live">
        <div class="node-title"><Icon name="plus" :size="14" class="accent" />Your first machine</div>
        <div class="mono node-ip">gets {{ firstIp }}</div>
      </div>
      <div class="node ghost" style="left: 26%">
        <div>home machine</div>
        <div class="mono node-ip">{{ nextIps[0] }}</div>
      </div>
      <div class="node ghost" style="left: 74%">
        <div>another one</div>
        <div class="mono node-ip">{{ nextIps[1] }}</div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.empty {
  display: flex;
  flex-wrap: wrap;
}

.text {
  flex: 1 1 420px;
  padding: 64px 48px;
  box-shadow: 1px 0 0 var(--line);
}

.accent {
  color: var(--accent-text);
}

h2 {
  margin-top: 10px;
  font-size: 28px;
  font-weight: 500;
  letter-spacing: -0.02em;
  line-height: 1.2;
  max-width: 18ch;
}

.lede {
  margin-top: 12px;
  color: var(--muted);
  font-size: 16px;
  max-width: 44ch;
}

.actions {
  margin-top: 24px;
  display: flex;
  gap: 8px;
  flex-wrap: wrap;
}

.tip {
  margin-top: 32px;
  padding-top: 20px;
  border-top: 1px solid var(--line);
  display: flex;
  gap: 12px;
  max-width: 46ch;
}

.tip-icon {
  flex: none;
  margin-top: 2px;
  color: var(--accent-text);
}

.tip p {
  color: var(--muted);
  font-size: 13px;
}

.ink {
  color: var(--ink);
}

.sketch {
  flex: 1 1 420px;
  position: relative;
  min-height: 380px;
  background-color: var(--tint);
  background-image: radial-gradient(#e2e3e0 1px, transparent 1px);
  background-size: 16px 16px;
  overflow: hidden;
}

.lines {
  position: absolute;
  inset: 0;
}

line {
  stroke: var(--line-strong);
  stroke-width: 1.2;
  stroke-dasharray: 4 4;
  vector-effect: non-scaling-stroke;
}

.node {
  position: absolute;
  top: 72%;
  transform: translate(-50%, -50%);
  background: var(--white);
  border-radius: var(--radius-lg);
  padding: 12px 16px;
}

.node.first {
  left: 50%;
  top: 28%;
  border: 1.5px solid var(--accent);
  min-width: 150px;
}

.node.ghost {
  border: 1px dashed var(--line-strong);
  color: var(--faint);
}

.node-title {
  display: flex;
  align-items: center;
  gap: 8px;
  font-weight: 500;
}

.node-ip {
  font-size: 12px;
}

.first .node-ip {
  color: var(--muted);
  margin-top: 2px;
}
</style>
