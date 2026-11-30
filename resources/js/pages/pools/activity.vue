<script setup lang="ts">
/**
 * Pool activity, newest first, grouped by day. "Load older" asks for the next page with
 * `before`; the server returns `events` as a merge prop so the list grows in place.
 */
import { Link, router } from '@inertiajs/vue3'
import { computed, ref } from 'vue'
import AppLayout from '../../layouts/AppLayout.vue'
import Button from '../../components/Button.vue'
import { describe } from '../../lib/activity'
import { now } from '../../lib/clock'
import { clockTime } from '../../lib/format'
import { useFeatures } from '../../lib/shared'
import type { PoolSummary } from '../../types/models'
import type { ActivityEvent, ActivityFilter } from '../../types/activity'

const props = defineProps<{
  pool: PoolSummary
  filter: ActivityFilter
  events: ActivityEvent[]
  has_older: boolean
}>()

const features = useFeatures()
const loading = ref(false)

const filters: Array<{ key: ActivityFilter; label: string }> = [
  { key: 'all', label: 'All' },
  { key: 'machines', label: 'Machines' },
  { key: 'mesh', label: 'Mesh' },
  { key: 'security', label: 'Security' },
]

function setFilter(key: ActivityFilter) {
  router.get(`/pools/${props.pool.uuid}/activity`, key === 'all' ? {} : { filter: key }, { preserveState: true })
}

function loadOlder() {
  const last = props.events.at(-1)
  if (!last) return
  loading.value = true
  router.reload({
    data: { before: last.uuid },
    only: ['events', 'has_older'],
    onFinish: () => (loading.value = false),
  })
}

const dayKey = (iso: string) => iso.slice(0, 10)

function dayLabel(key: string): string {
  const date = new Date(`${key}T12:00:00Z`)
  const short = date.toLocaleDateString('en-GB', { day: 'numeric', month: 'short', timeZone: 'UTC' })
  const today = dayKey(new Date(now()).toISOString())
  const yesterday = dayKey(new Date(now() - 86_400_000).toISOString())
  if (key === today) return `Today · ${short}`
  if (key === yesterday) return `Yesterday · ${short}`
  return `${date.toLocaleDateString('en-GB', { weekday: 'short', timeZone: 'UTC' })} · ${short}`
}

const days = computed(() => {
  const groups: Array<{ key: string; label: string; items: Array<{ event: ActivityEvent; line: ReturnType<typeof describe> }> }> = []
  for (const event of props.events) {
    const key = dayKey(event.at)
    if (groups.at(-1)?.key !== key) groups.push({ key, label: dayLabel(key), items: [] })
    groups.at(-1)!.items.push({ event, line: describe(event, `/pools/${props.pool.uuid}`, features.value.alerts) })
  }
  return groups
})
</script>

<template>
  <AppLayout :title="`Activity · ${pool.name}`" :pool="pool.uuid" tab="activity">
    <section class="card">
      <div class="head">
        <div>
          <h1>Activity</h1>
          <p class="muted">Everything that happened in {{ pool.name }}, newest first.</p>
        </div>
        <div role="tablist" aria-label="Filter" class="segments">
          <button
            v-for="f in filters"
            :key="f.key"
            role="tab"
            type="button"
            :aria-selected="f.key === filter"
            :class="{ current: f.key === filter }"
            @click="setFilter(f.key)"
          >
            {{ f.label }}
          </button>
        </div>
      </div>

      <p v-if="!events.length" class="empty muted">Nothing here yet. Joins, outages and sign-ins show up as they happen.</p>

      <template v-for="(day, d) in days" :key="day.key">
        <div class="lbl day">{{ day.label }}</div>
        <ol>
          <li
            v-for="({ event, line }, i) in day.items"
            :key="event.uuid"
            :class="{ last: d === days.length - 1 && i === day.items.length - 1 }"
          >
            <time class="mono time" :datetime="event.at">{{ clockTime(event.at).slice(0, 5) }}</time>
            <span class="dot" :class="line.dot" aria-hidden="true" />
            <div class="text">
              <div>
                {{ line.before }}<Link v-if="line.link" :href="line.link.href" class="strong">{{ line.link.text }}</Link>{{ line.after }}
              </div>
              <div class="muted small">
                <template v-for="(part, p) in line.detail" :key="p">
                  <span v-if="typeof part === 'object'" class="mono addr">{{ part.mono }}</span>
                  <template v-else>{{ part }}</template>
                </template>
              </div>
            </div>
          </li>
        </ol>
      </template>

      <div v-if="has_older" class="more">
        <Button variant="secondary" size="md" :loading="loading" @click="loadOlder">Load older</Button>
      </div>
    </section>
  </AppLayout>
</template>

<style scoped>
.card {
  background: var(--white);
  border: 1px solid var(--line);
  border-radius: var(--radius-lg);
  overflow: hidden;
}

.head {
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
  font-size: 20px;
  font-weight: 500;
  letter-spacing: -0.02em;
}

.head p {
  margin: 2px 0 0;
}

.segments {
  display: flex;
  padding: 3px;
  background: #f3f3f1;
  border-radius: var(--radius);
  gap: 2px;
  font-size: 13px;
}

.segments button {
  height: 30px;
  padding: 0 12px;
  border: 1px solid transparent;
  background: transparent;
  border-radius: var(--radius-sm);
  color: var(--muted);
}

.segments button:hover {
  color: var(--ink);
}

.segments button.current {
  border-color: var(--line);
  background: var(--white);
  color: var(--ink);
  font-weight: 500;
}

.day {
  padding: 16px 24px 8px;
  background: var(--tint);
  border-bottom: 1px solid var(--line);
}

ol {
  list-style: none;
  margin: 0;
  padding: 0;
}

li {
  display: flex;
  gap: 14px;
  padding: 14px 24px;
  border-bottom: 1px solid var(--line);
  align-items: flex-start;
  flex-wrap: wrap;
}

li.last {
  border-bottom: 0;
}

.time {
  width: 44px;
  font-size: 12px;
  color: var(--muted);
  padding-top: 2px;
}

.dot {
  flex: none;
  width: 8px;
  height: 8px;
  margin-top: 6px;
  border-radius: 50%;
}

.dot.ok {
  background: var(--accent);
}

.dot.warn {
  background: var(--warn);
}

.dot.ink {
  background: var(--ink);
}

.dot.idle {
  background: var(--line-strong);
  box-shadow: inset 0 0 0 1px var(--faint);
}

.text {
  flex: 1 1 300px;
  min-width: 0;
}

.strong {
  font-weight: 500;
}

.small {
  font-size: 13px;
}

.addr {
  font-size: 12px;
}

.empty {
  padding: 24px;
  margin: 0;
}

.more {
  padding: 16px 24px;
  border-top: 1px solid var(--line);
  display: flex;
  justify-content: center;
}
</style>
