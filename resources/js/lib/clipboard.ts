/**
 * Copies text. When the browser refuses (no permission, sandboxed frame), selects `fallback`
 * instead so Cmd/Ctrl+C works, and returns false so the UI doesn't claim it copied.
 */
export async function copyText(text: string, fallback?: Element | null): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text)
    return true
  } catch {
    if (fallback) window.getSelection()?.selectAllChildren(fallback)
    return false
  }
}
