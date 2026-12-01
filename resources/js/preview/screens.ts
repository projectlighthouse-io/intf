/**
 * Every screen the preview can show: the Inertia component, its props and the URL the real app
 * would serve it at. Keys match the design canvas boards so screens can be compared one to one.
 */
import { account, activity, alerts, alertsTrouble, at, guest, notifications, joinTokens, network, networkDenied, rules, rulesEmpty, poolSettings, joined, joinFailed, joining, macMini, piDetail, pool, poolOverview, poolWithPiOffline, secondsAgo, shared, terminalScrollback } from './fixtures'
import type { SharedProps } from '../types/shared'

export interface Screen {
  /** Design canvas board name. */
  key: string
  /** Heading it sits under in the preview list. */
  group?: string
  component: string
  url: string
  props: Record<string, unknown>
  shared?: SharedProps
  /** Preview only: type into fields after mount, as the design shows them filled in. */
  fill?: Array<[selector: string, value: string]>
  /** Preview only: the field the design shows focused. */
  focus?: string
}

const poolUrl = `/pools/${pool.uuid}`

export const screens: Screen[] = [
  { key: 'Main', group: 'Pool', component: 'pools/show', url: poolUrl, props: poolOverview },
  { key: 'Network', group: 'Pool', component: 'pools/network', url: `${poolUrl}/network`, props: network },
  { key: 'NetworkDenied', group: 'Pool', component: 'pools/network', url: `${poolUrl}/network`, props: networkDenied },
  { key: 'Rules', group: 'Pool', component: 'pools/rules', url: `${poolUrl}/rules`, props: rules },
  { key: 'RulesEmpty', group: 'Pool', component: 'pools/rules', url: `${poolUrl}/rules`, props: rulesEmpty },
  { key: 'Activity', group: 'Pool', component: 'pools/activity', url: `${poolUrl}/activity`, props: activity },
  { key: 'PoolSettings', group: 'Settings', component: 'pools/settings', url: `${poolUrl}/settings`, props: poolSettings },
  { key: 'RotateKeys', group: 'Settings', component: 'pools/settings', url: `${poolUrl}/settings/rotate-keys`, props: { ...poolSettings, open: 'rotate' } },
  { key: 'JoinTokens', group: 'Settings', component: 'pools/tokens', url: `${poolUrl}/settings/tokens`, props: joinTokens, fill: [['.secret button', '@click']] },
  { key: 'Alerts', group: 'Settings', component: 'pools/alerts', url: `${poolUrl}/settings/alerts`, props: alerts },
  { key: 'AlertsTrouble', group: 'Settings', component: 'pools/alerts', url: `${poolUrl}/settings/alerts`, props: alertsTrouble },
  { key: 'Notifications', group: 'Pool', component: 'pools/show', url: poolUrl, props: poolOverview, shared: { ...shared, unread_notifications: 2, notifications }, fill: [['.bell', '@click']] },
  { key: 'NotificationsPage', group: 'Account', component: 'notifications/index', url: '/notifications', props: { items: notifications, has_older: true } },
  { key: 'Account', group: 'Settings', component: 'account/show', url: '/account', props: account },
  // Pages built after the canvas, in the same style (no design board to compare against).
  { key: 'ChangePassword', group: 'Account', component: 'account/password', url: '/account/password', props: { has_password: true, min_password_length: 12 } },
  {
    key: 'TwoFactorSetup', group: 'Account', component: 'account/two-factor', url: '/account/two-factor',
    props: {
      status: { enabled: false, confirming: true, backup_codes_left: 0 },
      setup: { secret: 'JBSWY3DPEHPK3PXP', uri: 'otpauth://totp/intf:sam@example.com?secret=JBSWY3DPEHPK3PXP', qr_svg: '<svg viewBox="0 0 10 10"><rect width="10" height="10" fill="#151715"/></svg>' },
      backup_codes: null,
      devices: [],
    },
  },
  {
    key: 'TwoFactorOn', group: 'Account', component: 'account/two-factor', url: '/account/two-factor',
    props: {
      status: { enabled: true, confirming: false, backup_codes_left: 8 },
      setup: null,
      backup_codes: ['ipn9su59ik-6x3bz2k5ec', 'c5r5nrxmsb-gkrbdnh39b', 'nfeaikky9y-p4w8n1v6zt', 'b7c2e9r4ty-h5u1i8o3pl', 'k3j9x2m7qa-a8d2m4q7wz', 'q2w8e4r6ty-u1i3o5p7as', 'z9x7c5v3bn-m1k3j5h7gf', 'd4s6a8f2gh-j3k5l7p9oi', 'e5r7t9y1ui-o2p4a6s8df', 'g7h9j1k3lz-x5c7v9b1nm'],
      devices: [{ uuid: '0193a6f0-0000-7000-8000-000000000131', user_agent: 'Firefox on macOS', ip: '81.2.69.160', expires_at: 1_800_000_000, last_used_at: 1_796_000_000 }],
    },
  },
  { key: 'ConfirmPassword', group: 'Account', component: 'auth/confirm-password', url: '/account/confirm-password', props: { email: 'sam@example.com', has_password: true }, shared: guest },
  { key: 'AddPasskey', group: 'Account', component: 'account/passkeys-create', url: '/account/passkeys/create', props: { email: 'sam@example.com' } },
  { key: 'CreateApiToken', group: 'Account', component: 'account/tokens-create', url: '/account/tokens/create', props: { scopes: ['pools:read', 'pools:write', 'machines:read', 'machines:write', 'terminal'] } },
  { key: 'CreateTeam', group: 'Account', component: 'teams/create', url: '/teams/create', props: {}, shared: guest },
  {
    key: 'SelectTeam', group: 'Account', component: 'teams/select', url: '/teams/select', shared: guest,
    props: { teams: [{ uuid: '0193a6f0-0000-7000-8000-000000000141', name: 'Sam’s lab', role: 'owner', current: true }, { uuid: '0193a6f0-0000-7000-8000-000000000142', name: 'Work', role: 'member', current: false }] },
  },
  { key: 'CreatePool', group: 'Pool', component: 'pools/create', url: '/pools/create', props: { default_cidr: '10.80.2.0/24' } },
  { key: 'PoolSwitcher', group: 'Pool', component: 'pools/show', url: poolUrl, props: poolOverview, fill: [['header .switcher', '@click']] },
  {
    key: 'CommandPalette', group: 'Pool',
    component: 'pools/show',
    url: poolUrl,
    props: poolOverview,
    fill: [['header .search', '@click'], ['input[aria-label="Search machines and actions"]', 'pi']],
  },
  { key: 'MachineOffline', group: 'Pool', component: 'pools/show', url: poolUrl, props: poolWithPiOffline },
  {
    key: 'EmptyPool', group: 'Pool',
    component: 'pools/show',
    url: poolUrl,
    props: {
      pool: { ...pool, hub_name: null, machine_count: 0 },
      cpu: { cores: 0, in_use: 0 },
      memory: { used: 0, total: 0 },
      disk: { used: 0, total: 0 },
      mesh: { up: 0, total: 0, last_handshake_at: null },
      machines: [],
      links: [],
      offline: [],
      next_ips: ['10.80.0.1', '10.80.0.2', '10.80.0.3'],
    },
  },
  {
    key: 'Setup', group: 'Sign in',
    component: 'setup/show',
    url: '/setup/panel',
    shared: guest,
    props: {
      step: 'panel',
      version: '0.4.1',
      domain: 'panel.sam.dev',
      wg_port: 51820,
      default_cidr: '10.80.0.0/24',
      checks: [
        { label: 'DNS record found', state: 'ok', detail: 'A → 203.0.113.24' },
        { label: 'Points at this server', state: 'ok', detail: 'match' },
        { label: 'TLS certificate', state: 'pending', detail: 'issuing via Let’s Encrypt…' },
      ],
    },
    focus: '#domain',
  },
  {
    key: 'NotFound', group: 'Errors',
    component: 'errors/show',
    url: `${poolUrl}/machines/pi-3`,
    props: {
      status: 404,
      request: 'GET /pools/sam-home/machines/pi-3',
      back: { label: 'Back to sam-home', href: poolUrl },
      request_id: null,
      version: '0.4.1',
      at: '16:58:21',
    },
  },
  {
    key: 'ServerError', group: 'Errors',
    component: 'errors/show',
    url: '/error',
    props: {
      status: 500,
      request: 'GET /pools/sam-home',
      back: null,
      request_id: 'req_01JD8X…K2',
      version: '0.4.1',
      at: '16:58:21',
    },
  },
  {
    key: 'AddMachine', group: 'Machines',
    component: 'machines/create',
    url: `${poolUrl}/machines/create`,
    props: {
      pool,
      token: { value: 'join_7Kq2mX9vB4tY8pLs3nW6', preview: 'join_7Kq2mX9vB4…', expires_at: secondsAgo(-892), single_use: true },
      install_url: 'https://get.intf.dev',
      name: 'pi-4',
      kind: 'raspberry_pi',
      labels: ['home', 'light'],
      attempt: joining,
    },
  },
  {
    key: 'AddMachineDone', group: 'Machines',
    component: 'machines/joined',
    url: `${poolUrl}/join-attempts/${joined.uuid}`,
    props: { pool, attempt: joined },
  },
  {
    key: 'AddMachineFailed', group: 'Machines',
    component: 'machines/join-failed',
    url: `${poolUrl}/join-attempts/${joinFailed.uuid}`,
    props: { pool, attempt: joinFailed, wg_port: 51820 },
  },
  { key: 'MachineDetail', group: 'Machines', component: 'machines/show', url: `${poolUrl}/machines/${piDetail.machine.uuid}`, props: piDetail },
  {
    key: 'MachineMaintenance', group: 'Machines', component: 'machines/show', url: `${poolUrl}/machines/${piDetail.machine.uuid}`,
    props: { ...piDetail, machine: { ...piDetail.machine, maintenance: { until: at('18:00:00'), note: 'swapping the SD card', isolated: true } } },
    fill: [['[aria-label="More machine actions"]', '@click']],
  },
  {
    // An idle 1-core droplet, as real ones report: CPU well under 1%, steady memory, no sensors.
    key: 'MachineIdle', group: 'Machines', component: 'machines/show', url: `${poolUrl}/machines/${piDetail.machine.uuid}`,
    props: {
      ...piDetail,
      resources: {
        cpu: { pct: 0.07, cores: 1, load_1m: 0, series: Array.from({ length: 240 }, (_, i) => 0.07 + 0.05 * Math.sin(i / 9) + (i % 17 === 0 ? 0.3 : 0)) },
        memory: { used_bytes: 0.16e9, total_bytes: 0.48e9, swap_used_bytes: 0, series: Array.from({ length: 240 }, (_, i) => 33 + Math.sin(i / 20)) },
        disk: { used_bytes: 2.2e9, total_bytes: 9.3e9, smart_ok: null },
        temperature: null,
      },
    },
  },
  {
    // A machine that hasn't reported load yet: every number is "—", never 0.
    key: 'MachineNoMetrics', group: 'Machines', component: 'machines/show', url: `${poolUrl}/machines/${piDetail.machine.uuid}`,
    props: {
      ...piDetail,
      machine: { ...piDetail.machine, memory_total_bytes: null, hostname: 'local-macm1-orb.test.intf', os: 'Debian GNU/Linux 12 (bookworm)', kernel: '6.1.0-28-cloud-arm64' },
      resources: {
        cpu: { pct: null, cores: 4, load_1m: null, series: [] },
        memory: { used_bytes: null, total_bytes: null, swap_used_bytes: null, series: [] },
        disk: { used_bytes: null, total_bytes: null, smart_ok: null },
        temperature: null,
      },
    },
  },
  {
    key: 'PingMachine', group: 'Machines',
    component: 'machines/show',
    url: `${poolUrl}/machines/${piDetail.machine.uuid}/ping`,
    props: {
      ...piDetail,
      open: 'ping',
      ping: {
        from: 'do-lon1-01',
        count: 4,
        running: true,
        replies: [
          { seq: 1, ms: 14.2 },
          { seq: 2, ms: 13.8 },
          { seq: 3, ms: 15.1 },
          { seq: 4, ms: 13.9 },
        ],
      },
    },
  },
  {
    key: 'EditMachine', group: 'Machines',
    component: 'machines/show',
    url: `${poolUrl}/machines/${piDetail.machine.uuid}/edit`,
    props: { ...piDetail, open: 'edit' },
    fill: [
      ['#mn', 'pi-cameras'],
      ['button[aria-label="Remove label light"]', '@click'],
      ['#ml', 'cameras\n'],
    ],
    focus: '#mn',
  },
  {
    key: 'RemoveMachine', group: 'Machines',
    component: 'machines/show',
    url: `${poolUrl}/machines/${piDetail.machine.uuid}/remove`,
    props: { ...piDetail, open: 'remove' },
    fill: [['#rm-confirm', 'pi-4']],
  },
  {
    key: 'Terminal', group: 'Machines',
    component: 'machines/terminal',
    url: `${poolUrl}/machines/${piDetail.machine.uuid}/terminal`,
    props: {
      pool,
      machine: { uuid: piDetail.machine.uuid, name: 'pi-4', mesh_ip: '10.80.0.3' },
      sessions: [
        { uuid: 's1', machine_uuid: piDetail.machine.uuid, machine_name: 'pi-4', unix_user: 'sam' },
        { uuid: 's2', machine_uuid: macMini.uuid, machine_name: 'mac-mini', unix_user: 'sam' },
      ],
      current: {
        uuid: 's1',
        machine_uuid: piDetail.machine.uuid,
        machine_name: 'pi-4',
        unix_user: 'sam',
        ws_url: null,
        started_at: at('16:58:00'),
        scrollback: terminalScrollback,
      },
      idle_minutes: 15,
    },
  },
  {
    key: 'Login', group: 'Sign in',
    component: 'auth/login',
    url: '/login',
    shared: guest,
    props: { email: 'sam@example.com', can_register: true },
    fill: [['input[type=password]', 'correcthorse']],
    focus: 'input[type=password]',
  },
  {
    key: 'Register', group: 'Sign in',
    component: 'auth/register',
    url: '/register',
    shared: guest,
    props: { name: 'Sam', email: 'sam@example.com', min_password_length: 12 },
    fill: [
      ['input[type=password]', 'correct-horse-battery'],
      ['input[type=checkbox]', 'on'],
    ],
    focus: 'input[type=password]',
  },
  {
    key: 'ForgotPassword', group: 'Sign in',
    component: 'auth/forgot-password',
    url: '/forgot-password',
    shared: guest,
    props: { email: 'sam@example.com', sent_to: 'sam@example.com', link_minutes: 30 },
    focus: 'input[type=email]',
  },
  {
    key: 'ResetPassword', group: 'Sign in',
    component: 'auth/reset-password',
    url: '/reset-password',
    shared: guest,
    props: { email: 'sam@example.com', token: 'sample', min_password_length: 12 },
    fill: [
      ['input[type=password]', 'new-correct-horse'],
      ['input[type=password] >> nth=1', 'new-correct-horse'],
    ],
    focus: 'input[type=password]',
  },
  {
    key: 'VerifyEmail', group: 'Sign in',
    component: 'auth/verify-email',
    url: '/email/verify',
    shared: guest,
    props: { email: 'sam@example.com', resend_in_seconds: 42, poll_seconds: 5 },
  },
  {
    key: 'TwoFactor', group: 'Sign in',
    component: 'auth/two-factor',
    url: '/two-factor/challenge',
    shared: guest,
    props: { trust_days: 30 },
    fill: [
      ['input[aria-label="Digit 1"]', '4'],
      ['input[aria-label="Digit 2"]', '8'],
      ['input[aria-label="Digit 3"]', '1'],
      ['input[aria-label="Digit 4"]', '9'],
    ],
    focus: 'input[aria-label="Digit 5"]',
  },
]

export { guest, shared }
