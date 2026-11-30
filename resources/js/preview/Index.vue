<script setup lang="ts">
/** List of every previewable screen. */
import Logo from '../components/Logo.vue'
import { computed } from 'vue'
import type { Screen } from './screens'

const props = defineProps<{ screens: Screen[] }>()
const order = ['Sign in', 'Pool', 'Machines', 'Settings', 'Errors']
const groups = computed(() =>
  order.map((name) => ({ name, screens: props.screens.filter((s) => (s.group ?? 'Errors') === name).sort((a, b) => Number(a.key === 'Setup') - Number(b.key === 'Setup')) })).filter((g) => g.screens.length),
)
</script>

<template>
  <main>
    <Logo :px="4" />
    <h1>Screens</h1>
    <p class="muted">Sample data, no backend. Each screen matches a board on the design canvas.</p>
    <section v-for="g in groups" :key="g.name">
      <h2 class="lbl">{{ g.name }}</h2>
      <ul>
        <li v-for="s in g.screens" :key="s.key">
          <a :href="`#${s.key}`">{{ s.key }}</a>
          <span class="mono muted">{{ s.component }}</span>
        </li>
      </ul>
    </section>
  </main>
</template>

<style scoped>
main {
  max-width: 640px;
  margin: 48px auto;
  padding: 0 24px;
}

h1 {
  margin-top: 24px;
  font-size: 24px;
  font-weight: 500;
}

h2 {
  margin: 28px 0 8px;
}

ul {
  list-style: none;
  padding: 0;
  margin: 0;
  border: 1px solid var(--line);
  border-radius: var(--radius-lg);
  background: var(--white);
}

li {
  display: flex;
  justify-content: space-between;
  padding: 10px 14px;
  border-bottom: 1px solid var(--line);
}

li:last-child {
  border-bottom: 0;
}

a {
  font-weight: 500;
}

.mono {
  font-size: 12px;
}
</style>
