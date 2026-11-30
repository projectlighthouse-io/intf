/**
 * Icon shapes, drawn as SVG markup inside a viewBox. Static strings only: never put user data here.
 * Stroke icons inherit `currentColor`; `fill` icons are filled with it instead.
 */
export interface IconShape {
  viewBox: string
  body: string
  /** Default stroke width; ignored for filled icons. */
  stroke?: number
  fill?: boolean
}

export const icons = {
  // Machine kinds and pools
  droplet: { viewBox: '0 0 20 20', stroke: 1.4, body: '<path d="M5.5 15h9a3.5 3.5 0 0 0 .4-7A5 5 0 0 0 5.3 9 3 3 0 0 0 5.5 15Z"/>' },
  mac: { viewBox: '0 0 20 20', stroke: 1.4, body: '<rect x="3" y="7" width="14" height="7" rx="2"/><path d="M6 16.5h8"/>' },
  pi: {
    viewBox: '0 0 20 20',
    stroke: 1.4,
    body: '<rect x="5" y="5" width="10" height="10" rx="1.5"/><path d="M8 2.5v2.5M12 2.5v2.5M8 15v2.5M12 15v2.5M2.5 8h2.5M2.5 12h2.5M15 8h2.5M15 12h2.5"/>',
  },
  pool: {
    viewBox: '0 0 20 20',
    stroke: 1.4,
    body: '<circle cx="10" cy="4" r="2"/><circle cx="4" cy="15" r="2"/><circle cx="16" cy="15" r="2"/><path d="M9 5.8 5 13.2M11 5.8l4 7.4M6 15h8"/>',
  },

  // Actions
  plus: { viewBox: '0 0 14 14', stroke: 1.6, body: '<path d="M7 2v10M2 7h10"/>' },
  plusLarge: { viewBox: '0 0 16 16', stroke: 1.5, body: '<path d="M8 3v10M3 8h10"/>' },
  more: {
    viewBox: '0 0 16 16',
    fill: true,
    body: '<circle cx="3.5" cy="8" r="1.3"/><circle cx="8" cy="8" r="1.3"/><circle cx="12.5" cy="8" r="1.3"/>',
  },
  search: { viewBox: '0 0 16 16', stroke: 1.5, body: '<circle cx="7" cy="7" r="4.5"/><path d="m10.5 10.5 3 3"/>' },
  bell: { viewBox: '0 0 16 16', stroke: 1.4, body: '<path d="M4 11V7a4 4 0 0 1 8 0v4l1 1.5H3L4 11ZM6.5 14h3"/>' },
  updown: { viewBox: '0 0 12 12', stroke: 1.4, body: '<path d="M3.5 4.5 6 2l2.5 2.5M3.5 7.5 6 10l2.5-2.5"/>' },
  arrowLeft: { viewBox: '0 0 14 14', stroke: 1.5, body: '<path d="M11 7H3M6 4 3 7l3 3"/>' },
  arrowRight: { viewBox: '0 0 14 14', stroke: 1.5, body: '<path d="M3 7h8M8 4l3 3-3 3"/>' },
  ping: { viewBox: '0 0 14 14', stroke: 1.5, body: '<path d="M1.5 7h3l1.5-3 2 6 1.5-3h3"/>' },
  terminal: {
    viewBox: '0 0 14 14',
    stroke: 1.4,
    body: '<rect x="1.5" y="2.5" width="11" height="9" rx="1.5"/><path d="m4 6 1.8 1.5L4 9M7.5 9H10"/>',
  },
  terminalPrompt: {
    viewBox: '0 0 14 14',
    stroke: 1.4,
    body: '<rect x="1.5" y="2.5" width="11" height="9" rx="1.5"/><path d="m4 6 1.8 1.5L4 9"/>',
  },
  edit: { viewBox: '0 0 14 14', stroke: 1.4, body: '<path d="M9.5 2.5 11.5 4.5 5 11H3V9z"/>' },
  rotate: {
    viewBox: '0 0 14 14',
    stroke: 1.4,
    body: '<path d="M2 7a5 5 0 0 1 8.5-3.5L12 5M12 2v3H9M12 7a5 5 0 0 1-8.5 3.5L2 9M2 12V9h3"/>',
  },
  trash: { viewBox: '0 0 14 14', stroke: 1.4, body: '<path d="M2.5 4h9M5.5 4V2.5h3V4M4 4l.5 7.5h5L10 4"/>' },
  copy: {
    viewBox: '0 0 14 14',
    stroke: 1.4,
    body: '<rect x="4.5" y="4.5" width="7" height="7" rx="1.5"/><path d="M9.5 4.5V3a1 1 0 0 0-1-1H3a1 1 0 0 0-1 1v5.5a1 1 0 0 0 1 1h1.5"/>',
  },
  passkey: {
    viewBox: '0 0 16 16',
    stroke: 1.4,
    body: '<rect x="3.5" y="7" width="9" height="6.5" rx="1.5"/><path d="M5.5 7V5a2.5 2.5 0 0 1 5 0v2"/>',
  },
  mail: { viewBox: '0 0 16 16', stroke: 1.3, body: '<rect x="2" y="3.5" width="12" height="9" rx="1.5"/><path d="m2.5 4.5 5.5 4 5.5-4"/>' },
  message: { viewBox: '0 0 16 16', stroke: 1.4, body: '<path d="M3 4.5h10v6H8l-3 2.5v-2.5H3z"/>' },

  // Status marks
  check: { viewBox: '0 0 16 16', stroke: 1.6, body: '<path d="m3.5 8.5 3 3 6-7"/>' },
  checkSmall: { viewBox: '0 0 14 14', stroke: 1.6, body: '<path d="m3 7.5 2.5 2.5L11 4"/>' },
  checkTiny: { viewBox: '0 0 10 10', stroke: 1.6, body: '<path d="m2 5.2 2 2L8 3"/>' },
  checkLarge: { viewBox: '0 0 18 18', stroke: 1.8, body: '<path d="m4 9.5 3.2 3.2L14 5.5"/>' },
  crossTiny: { viewBox: '0 0 10 10', stroke: 1.6, body: '<path d="M3 3l4 4M7 3 3 7"/>' },
  alert: { viewBox: '0 0 16 16', stroke: 1.8, body: '<path d="M8 4v5M8 12h.01"/>' },
  info: { viewBox: '0 0 16 16', stroke: 1.4, body: '<circle cx="8" cy="8" r="6"/><path d="M8 7v4M8 5h.01"/>' },
} satisfies Record<string, IconShape>

export type IconName = keyof typeof icons
