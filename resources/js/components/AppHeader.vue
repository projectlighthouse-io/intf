<script setup lang="ts">
/** Top bar on every signed-in page: logo, team switcher, search, docs/help, notifications, account. */
import { Link } from '@inertiajs/vue3'
import { onUnmounted, ref } from 'vue'
import Icon from './Icon.vue'
import Logo from './Logo.vue'
import NotificationsPanel from './NotificationsPanel.vue'
import type { SharedTeam, SharedUser } from '../types/shared'

defineProps<{
  team: SharedTeam | null
  user: SharedUser | null
  unread: number
  /** Current pool, for the bell's "Alert settings". */
  pool?: string
}>()

const emit = defineEmits<{ search: []; switchPool: [] }>()

const menuOpen = ref(false)
const menu = ref<HTMLElement>()

function onDocClick(e: MouseEvent) {
  if (!menu.value?.contains(e.target as Node)) closeMenu()
}
function onKey(e: KeyboardEvent) {
  if (e.key === 'Escape') closeMenu()
}
function openMenu() {
  menuOpen.value = true
  setTimeout(() => {
    document.addEventListener('click', onDocClick)
    document.addEventListener('keydown', onKey)
  })
}
function closeMenu() {
  menuOpen.value = false
  document.removeEventListener('click', onDocClick)
  document.removeEventListener('keydown', onKey)
}
onUnmounted(closeMenu)

const bellOpen = ref(false)
const bell = ref<HTMLElement>()

function onBellDocClick(e: MouseEvent) {
  if (!bell.value?.contains(e.target as Node)) closeBell()
}
function onBellKey(e: KeyboardEvent) {
  if (e.key === 'Escape') closeBell()
}
function openBell() {
  bellOpen.value = true
  setTimeout(() => {
    document.addEventListener('click', onBellDocClick)
    document.addEventListener('keydown', onBellKey)
  })
}
function closeBell() {
  bellOpen.value = false
  document.removeEventListener('click', onBellDocClick)
  document.removeEventListener('keydown', onBellKey)
}
onUnmounted(closeBell)
</script>

<template>
  <header class="bar">
    <div class="inner">
      <div class="start">
        <Link href="/" aria-label="intf home" class="home"><Logo :px="3" /></Link>
        <template v-if="team">
          <span class="sep" />
          <button type="button" class="switcher hover-tint" aria-label="Switch pool" @click="emit('switchPool')">
            <span class="badge">{{ team.name.charAt(0).toUpperCase() }}</span>
            <span class="team">{{ team.name }}</span>
            <Icon name="updown" :size="12" class="muted-icon" />
          </button>
        </template>
      </div>

      <div v-if="user" class="end">
        <button type="button" class="search hover-tint" aria-label="Search (⌘K)" @click="emit('search')">
          <Icon name="search" :size="14" class="muted-icon" />
          <span class="hide-sm search-text">Search</span>
          <span class="hide-sm kbd">⌘K</span>
        </button>
        <a class="link hover-tint hide-sm" href="/docs">Docs</a>
        <a class="link hover-tint hide-sm" href="/help">Help</a>
        <div ref="bell" class="bell-wrap">
          <a
            href="/notifications"
            class="bell hover-tint"
            :aria-label="unread ? `Notifications, ${unread} unread` : 'Notifications'"
            :aria-expanded="bellOpen"
            @click.prevent="bellOpen ? closeBell() : openBell()"
          >
            <Icon name="bell" :size="16" />
            <span v-if="unread" class="dot" />
          </a>
          <NotificationsPanel v-if="bellOpen" :pool="pool" @close="closeBell" />
        </div>
        <div ref="menu" class="account">
          <button
            type="button"
            class="avatar"
            aria-label="Account menu"
            aria-haspopup="menu"
            :aria-expanded="menuOpen"
            @click="menuOpen ? closeMenu() : openMenu()"
          >
            {{ user.initials }}
          </button>
          <div v-if="menuOpen" role="menu" class="menu">
            <div class="who">
              <div class="strong">{{ user.name }}</div>
              <div class="email">{{ user.email }}</div>
            </div>
            <Link href="/account" role="menuitem" class="item" @click="closeMenu">Your account</Link>
            <Link href="/logout" method="post" as="button" role="menuitem" class="item" @click="closeMenu">Sign out</Link>
          </div>
        </div>
      </div>
    </div>
  </header>
</template>

<style scoped>
.bar {
  background: var(--white);
  border-bottom: 1px solid var(--line);
}

.inner {
  max-width: var(--content);
  margin: 0 auto;
  padding: 0 24px;
  min-height: 56px;
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
}

.start {
  display: flex;
  align-items: center;
  gap: 14px;
}

.home {
  display: flex;
  align-items: center;
}

.sep {
  width: 1px;
  height: 20px;
  background: var(--line);
}

.switcher {
  display: flex;
  align-items: center;
  gap: 8px;
  height: 32px;
  padding: 0 8px;
  border: 0;
  border-radius: var(--radius-sm);
  background: transparent;
}

.badge {
  width: 22px;
  height: 22px;
  border-radius: var(--radius-sm);
  background: rgba(77, 182, 160, 0.14);
  color: var(--accent-text);
  display: flex;
  align-items: center;
  justify-content: center;
  font-size: 12px;
  font-weight: 500;
}

.team {
  font-weight: 500;
}

.muted-icon {
  color: var(--muted);
}

.end {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
}

.search {
  display: flex;
  align-items: center;
  gap: 8px;
  height: 32px;
  min-width: 32px;
  padding: 0 6px 0 10px;
  border: 1px solid var(--line);
  background: var(--white);
  border-radius: var(--radius-sm);
  color: var(--muted);
}

.search-text {
  flex: 1;
  text-align: left;
  min-width: 120px;
}

.kbd {
  font-family: var(--mono);
  font-size: 11px;
  border: 1px solid var(--line);
  border-radius: 4px;
  padding: 1px 5px;
  color: var(--muted);
}

.link {
  height: 32px;
  padding: 0 10px;
  display: flex;
  align-items: center;
  border-radius: var(--radius-sm);
  color: var(--muted);
}

.bell {
  position: relative;
  width: 32px;
  height: 32px;
  border-radius: var(--radius-sm);
  display: flex;
  align-items: center;
  justify-content: center;
}

.dot {
  position: absolute;
  top: 7px;
  right: 8px;
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: var(--accent);
}

.avatar {
  width: 28px;
  height: 28px;
  border-radius: 50%;
  border: 1px solid var(--line);
  background: var(--tint);
  font-size: 11px;
  font-weight: 500;
}

.account,
.bell-wrap {
  position: relative;
}

.menu {
  position: absolute;
  right: 0;
  top: calc(100% + 8px);
  z-index: 20;
  width: 220px;
  padding: 6px;
  background: var(--white);
  border: 1px solid var(--line-strong);
  border-radius: var(--radius);
  box-shadow: 0 16px 32px -12px rgba(21, 23, 21, 0.22);
}

.who {
  padding: 8px 10px 10px;
  margin-bottom: 4px;
  border-bottom: 1px solid var(--line);
}

.strong {
  font-weight: 500;
}

.email {
  font-size: 12px;
  color: var(--muted);
  overflow: hidden;
  text-overflow: ellipsis;
}

.item {
  display: block;
  width: 100%;
  text-align: left;
  padding: 8px 10px;
  border: 0;
  border-radius: var(--radius-sm);
  background: transparent;
  font: inherit;
  color: var(--ink);
  cursor: pointer;
}

.item:hover,
.item:focus-visible {
  background: var(--tint);
  outline: none;
}
</style>
