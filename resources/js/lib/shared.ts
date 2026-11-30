/** Typed access to the props every page gets from the server. */
import { usePage } from '@inertiajs/vue3'
import { computed } from 'vue'
import type { SharedProps } from '../types/shared'

export function useShared() {
  return computed(() => usePage<SharedProps>().props)
}

/** Which post-phase-1 features are switched on. */
export function useFeatures() {
  return computed(() => usePage<SharedProps>().props.features)
}
