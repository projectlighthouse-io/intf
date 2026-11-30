<script setup lang="ts">
import { computed } from 'vue'
import { icons, type IconName, type IconShape } from './icons'

const props = withDefaults(
  defineProps<{
    name: IconName
    size?: number
    /** Override the icon's default stroke width. */
    stroke?: number
  }>(),
  { size: 16, stroke: undefined },
)

const shape = computed<IconShape>(() => icons[props.name])
</script>

<template>
  <svg
    :width="size"
    :height="size"
    :viewBox="shape.viewBox"
    :fill="shape.fill ? 'currentColor' : 'none'"
    :stroke="shape.fill ? undefined : 'currentColor'"
    :stroke-width="shape.fill ? undefined : (stroke ?? shape.stroke)"
    stroke-linecap="round"
    stroke-linejoin="round"
    aria-hidden="true"
    v-html="shape.body"
  />
</template>
