/**
 * The browser half of each passkey ceremony: fetch options from the server, ask the browser
 * (`navigator.credentials`), post the answer back through Inertia so redirects and errors
 * work like any form. Adapted from the toolkit's `passkeys` stub, with intf's routes.
 */
import { router } from '@inertiajs/vue3'

/** POST with the CSRF header the server checks (from the XSRF-TOKEN cookie). */
async function options(url: string): Promise<{ publicKey: any }> {
  const xsrf = document.cookie.match(/(?:^|; )XSRF-TOKEN=([^;]*)/)?.[1] ?? ''
  const res = await fetch(url, {
    method: 'POST',
    headers: { Accept: 'application/json', 'X-XSRF-TOKEN': decodeURIComponent(xsrf) },
    credentials: 'same-origin',
  })
  if (!res.ok) throw new Error(`passkey options: ${res.status}`)
  return res.json()
}

async function get(url: string): Promise<Credential | null> {
  const { publicKey } = await options(url)
  return navigator.credentials.get({ publicKey: PublicKeyCredential.parseRequestOptionsFromJSON(publicKey) })
}

/** The credential as plain JSON (its `toJSON()`), the shape the server reads. */
const json = (credential: Credential) => JSON.parse(JSON.stringify(credential))

/** The person closed the browser's prompt: not an error worth showing. */
const cancelled = (e: unknown) => e instanceof DOMException && e.name === 'NotAllowedError'

/** Run a ceremony; report a real failure, ignore a cancelled prompt. */
async function attempt(run: () => Promise<void>, onError?: (message: string) => void) {
  try {
    await run()
  } catch (e) {
    if (!cancelled(e)) onError?.('This browser couldn’t use a passkey here.')
  }
}

/** Add a passkey to the signed-in account. */
export function register(name: string, onError?: (message: string) => void) {
  return attempt(async () => {
    const { publicKey } = await options('/account/passkeys/options')
    const credential = await navigator.credentials.create({ publicKey: PublicKeyCredential.parseCreationOptionsFromJSON(publicKey) })
    if (credential) router.post('/account/passkeys', { name, credential: json(credential) })
  }, onError)
}

/** Passwordless sign-in, from the login page. */
export function signIn(onError?: (message: string) => void) {
  return attempt(async () => {
    const credential = await get('/login/passkey/options')
    if (credential) router.post('/login/passkey', { credential: json(credential) })
  }, onError)
}

/** The second factor, on the two-factor page. `trust`: skip the check in this browser for a while. */
export function secondFactor(trust: boolean, onError?: (message: string) => void) {
  return attempt(async () => {
    const credential = await get('/two-factor/passkey/options')
    if (credential) router.post('/two-factor/passkey', { credential: json(credential), trust })
  }, onError)
}

/** Sudo mode with a passkey instead of the password. */
export function confirm(onError?: (message: string) => void) {
  return attempt(async () => {
    const credential = await get('/account/confirm-password/passkey/options')
    if (credential) router.post('/account/confirm-password/passkey', { credential: json(credential) })
  }, onError)
}
