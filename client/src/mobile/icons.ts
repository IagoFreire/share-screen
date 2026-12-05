/** Hardcoded icons for the phone app (never user data, so safe as innerHTML via dom.ts icon()). */

const svg = (body: string) =>
  `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">${body}</svg>`;

export const ICON_LIVES = svg('<rect x="2" y="4" width="20" height="13" rx="2"/><path d="M8 21h8M12 17v4"/><circle cx="12" cy="10.5" r="2" fill="currentColor"/>');
export const ICON_MATCH = svg('<path d="M14.5 17.5 3 6V3h3l11.5 11.5"/><path d="m13 19 6-6M16 16l4 4M19 21l2-2"/><path d="M9.5 6.5 14 2h3v3l-4.5 4.5"/><path d="m5 14 4 4M7 17l-3 3M3 19l2 2"/>');
export const ICON_RUNES = svg('<path d="M12 2 4 6.5v11L12 22l8-4.5v-11z"/><path d="M12 7v10M8.5 9.5 12 12l3.5-2.5"/>');
export const ICON_PROFILE = svg('<path d="M4 20V10M10 20V4M16 20v-7M22 20H2"/>');
export const ICON_SEARCHING = svg('<circle cx="11" cy="11" r="7"/><path d="m20 20-3.5-3.5"/>');
export const ICON_CHECK = svg('<path d="M20 6 9 17l-5-5"/>');
export const ICON_PC = svg('<rect x="3" y="4" width="18" height="12" rx="2"/><path d="M8 20h8M12 16v4"/>');
export const ICON_PLUS = svg('<path d="M12 5v14M5 12h14"/>');
export const ICON_BACK = svg('<path d="m15 18-6-6 6-6"/>');
export const ICON_EYE = svg('<path d="M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7S2 12 2 12z"/><circle cx="12" cy="12" r="3"/>');
