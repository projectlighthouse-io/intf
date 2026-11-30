<script setup lang="ts">
/** Square tile holding an icon, used for machines, pools and empty states. */
import Icon from './Icon.vue'
import type { IconName } from './icons'

withDefaults(defineProps<{ icon: IconName; size?: 32 | 40 | 44 }>(), { size: 40 })
</script>

<template>
  <span class="icon-tile" :class="`s${size}`">
    <Icon :name="icon" :size="size === 32 ? 16 : 20" />
  </span>
</template>

<style scoped>
.icon-tile {
  flex: none;
  border: 1px solid var(--line);
  background: var(--tint);
  display: flex;
  align-items: center;
  justify-content: center;
}

.s32 {
  width: 32px;
  height: 32px;
  border-radius: 7px;
}

.s40 {
  width: 40px;
  height: 40px;
  border-radius: 8px;
}

.s44 {
  width: 44px;
  height: 44px;
  border-radius: 10px;
}
</style>
