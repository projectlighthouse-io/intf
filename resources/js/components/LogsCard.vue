<script setup lang="ts">
/**
 * A machine's logs: its sources, and their lines filtered by words, level, time and
 * source. "Live" asks the server for `logs` again every 3 seconds with the same filters.
 */
import { router } from '@inertiajs/vue3'
import { computed, onUnmounted, ref, watch } from 'vue'
import AddLogSourceDialog from './AddLogSourceDialog.vue'
import Button from './Button.vue'
import Icon from './Icon.vue'
import Toggle from './Toggle.vue'
import { clockTime } from '../lib/format'
import type { LogLevel, LogSince, LogsView, LogSourceKind } from '../types/logs'

const props = defineProps<{
  logs: LogsView
  /** This machine's page, where sources are added. */
  url: string
  canManage: boolean
  /** The kind a new source starts as. */
  defaultKind: LogSourceKind
}>()

const q = ref(props.logs.filters.log_q ?? '')
const level = ref<LogLevel | ''>(props.logs.filters.log_level ?? '')
const since = ref<LogSince>(props.logs.filters.log_since)
const source = ref(props.logs.filters.log_source ?? '')
const live = ref(false)
const adding = ref(false)
const loading = ref(false)

const ranges: LogSince[] = ['15m', '1h', '24h', '7d']

function data() {
  const d: Record<string, string> = { log_since: since.value }
  if (q.value.trim()) d.log_q = q.value.trim()
  if (level.value) d.log_level = level.value
  if (source.value) d.log_source = source.value
  return d
}

function load() {
  loading.value = true
  router.reload({ data: data(), only: ['logs'], onFinish: () => (loading.value = false) })
}

watch([level, since, source], load)

let timer: ReturnType<typeof setInterval> | undefined
watch(live, (on) => {
  clearInterval(timer)
  if (on) timer = setInterval(() => router.reload({ data: data(), only: ['logs'] }), 3000)
})
onUnmounted(() => clearInterval(timer))

function remove(uuid: string) {
  router.delete(`${props.url}/log-sources/${uuid}`, { preserveScroll: true })
}

const trouble = computed(() => props.logs.sources.filter((s) => s.error || s.dropped))
</script>

<template>
  <section class="card">
    <div class="section-head">
      <h2>Logs</h2>
      <div class="head-actions">
        <label class="tail-toggle small muted"><Toggle v-model="live" label="Live tail" /> Live</label>
        <Button v-if="canManage" variant="secondary" size="sm" @click="adding = true"><Icon name="plus" :size="12" />Add log</Button>
      </div>
    </div>

    <p v-if="!logs.sources.length" class="empty muted">
      Nothing shipped yet. Add a systemd unit (nginx.service) or a log file, and new lines show up here, searchable for
      {{ logs.retention_days }} days.
    </p>
    <template v-else>
      <div class="sources">
        <span v-for="s in logs.sources" :key="s.uuid" class="chip mono">
          {{ s.target }}
          <button v-if="canManage" type="button" class="x" :aria-label="`Stop shipping ${s.target}`" @click="remove(s.uuid)">×</button>
        </span>
      </div>
      <div v-if="trouble.length" class="trouble small">
        <div v-for="s in trouble" :key="s.uuid">
          <span class="mono">{{ s.target }}</span>:
          <span v-if="s.error" class="err">{{ s.error }}</span>
          <span v-if="s.error && s.dropped"> · </span>
          <span v-if="s.dropped" class="muted">{{ s.dropped.toLocaleString('en') }} lines dropped</span>
        </div>
      </div>
      <form class="filters" @submit.prevent="load">
        <input v-model="q" class="search" type="search" placeholder="Search lines" aria-label="Search lines" />
        <select v-model="source" aria-label="Source">
          <option value="">All logs</option>
          <option v-for="s in logs.sources" :key="s.uuid" :value="s.uuid">{{ s.target }}</option>
        </select>
        <select v-model="level" aria-label="Level">
          <option value="">Any level</option>
          <option value="warning">Warnings and worse</option>
          <option value="error">Errors and worse</option>
        </select>
        <div role="tablist" aria-label="Time range" class="segments">
          <button
            v-for="r in ranges"
            :key="r"
            type="button"
            role="tab"
            :aria-selected="since === r"
            :class="{ current: since === r }"
            @click="since = r"
          >
            {{ r }}
          </button>
        </div>
      </form>
      <p v-if="!logs.lines.length" class="empty muted">No lines match.</p>
      <ol v-else class="lines mono" :class="{ loading }">
        <li v-for="l in logs.lines" :key="l.id" :class="l.level">
          <time :datetime="l.at">{{ clockTime(l.at) }}</time>
          <span class="level">{{ l.level }}</span>
          <span v-if="!source && logs.sources.length > 1" class="src">{{ l.source }}</span>
          <span class="msg">{{ l.message }}</span>
        </li>
      </ol>
    </template>

    <AddLogSourceDialog v-if="adding" :action="`${url}/log-sources`" :kind="defaultKind" @close="adding = false" />
  </section>
</template>

<style scoped>
.section-head {
  padding: 16px 24px;
  border-bottom: 1px solid var(--line);
  display: flex;
  justify-content: space-between;
  align-items: baseline;
  gap: 12px;
  flex-wrap: wrap;
}

h2 {
  font-size: 15px;
  font-weight: 500;
}

.head-actions {
  display: flex;
  align-items: center;
  gap: 12px;
}

.tail-toggle {
  display: flex;
  align-items: center;
  gap: 6px;
}

.small {
  font-size: 13px;
}

.empty {
  margin: 0;
  padding: 20px 24px;
  font-size: 13px;
}

.sources {
  padding: 16px 24px 0;
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.chip {
  font-size: 11px;
  padding: 2px 4px 2px 8px;
  border: 1px solid var(--line);
  border-radius: 999px;
  display: inline-flex;
  align-items: center;
  gap: 4px;
}

.x {
  border: 0;
  background: none;
  color: var(--muted);
  font-size: 13px;
  line-height: 1;
  padding: 0 4px;
}

.trouble {
  padding: 10px 24px 0;
}

.err {
  color: var(--danger-text);
}

.filters {
  padding: 12px 24px;
  display: flex;
  gap: 8px;
  flex-wrap: wrap;
  align-items: center;
}

.search {
  flex: 1 1 200px;
}

input,
select {
  box-sizing: border-box;
  height: 32px;
  padding: 0 10px;
  border: 1px solid var(--line-strong);
  border-radius: var(--radius-sm);
  background: var(--white);
  font: inherit;
  font-size: 13px;
  color: var(--ink);
}

.segments {
  display: flex;
  border: 1px solid var(--line);
  border-radius: var(--radius-sm);
  overflow: hidden;
}

.segments button {
  border: 0;
  background: var(--white);
  padding: 4px 10px;
  font: inherit;
  font-size: 12px;
  color: var(--muted);
}

.segments button + button {
  border-left: 1px solid var(--line);
}

.segments button.current {
  background: var(--tint);
  color: var(--ink);
  font-weight: 500;
}

.lines {
  list-style: none;
  margin: 0;
  padding: 0 0 12px;
  max-height: 420px;
  overflow-y: auto;
  font-size: 12px;
  border-top: 1px solid var(--line);
}

.lines.loading {
  opacity: 0.6;
}

.lines li {
  display: flex;
  gap: 10px;
  padding: 4px 24px;
  align-items: baseline;
}

.lines li:nth-child(even) {
  background: var(--page);
}

time {
  flex: none;
  color: var(--muted);
}

.level {
  flex: none;
  width: 56px;
  color: var(--muted);
}

.warning .level {
  color: var(--warn-text);
}

.error .level,
.critical .level {
  color: var(--danger-text);
}

.src {
  flex: none;
  color: var(--muted);
  max-width: 140px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.msg {
  flex: 1;
  min-width: 0;
  white-space: pre-wrap;
  word-break: break-word;
}

@media (max-width: 600px) {
  .lines li {
    flex-wrap: wrap;
    gap: 2px 10px;
    padding: 6px 16px;
  }

  .msg {
    flex-basis: 100%;
  }
}
</style>
