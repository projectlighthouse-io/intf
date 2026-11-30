/** Open state of the command palette, shared by the header, ⌘K and any "Search" button. */
import { ref } from 'vue'

export const paletteOpen = ref(false)

export function openPalette(): void {
  paletteOpen.value = true
}

export function closePalette(): void {
  paletteOpen.value = false
}
