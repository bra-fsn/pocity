// Inline SVG icons (24x24 viewBox, chunky, flat colours). No external fonts.

const P = {
  coin: `<circle cx="12" cy="12" r="10" fill="#f6b93b"/><circle cx="12" cy="12" r="10" fill="none" stroke="#d98e0b" stroke-width="2"/><circle cx="12" cy="12" r="6.2" fill="none" stroke="#d98e0b" stroke-width="1.6"/><path d="M12 8v8M9.8 10.2c.4-.9 1.2-1.3 2.2-1.3 1.3 0 2.2.6 2.2 1.5 0 2-4.4 1-4.4 3.1 0 .9.9 1.5 2.2 1.5 1 0 1.8-.4 2.2-1.3" fill="none" stroke="#b97508" stroke-width="1.4" stroke-linecap="round"/>`,
  plot: `<path d="M3 15.5 12 21l9-5.5v-3L12 18 3 12.5z" fill="#2f8f5a"/><path d="M12 3 3 8.5l9 5.5 9-5.5z" fill="#6fd39a"/><path d="M3 8.5v4L12 18v-4z" fill="#3bb273"/><path d="M21 8.5v4L12 18v-4z" fill="#2f9a63"/>`,
  city: `<rect x="3" y="10" width="7" height="11" rx="1.5" fill="#6aa8ee"/><rect x="11" y="3" width="10" height="18" rx="1.8" fill="#3a8dde"/><g fill="#fff" opacity=".9"><rect x="5" y="12.5" width="3" height="2.2" rx=".6"/><rect x="5" y="16.5" width="3" height="2.2" rx=".6"/><rect x="13.5" y="6" width="2.2" height="2.2" rx=".6"/><rect x="17" y="6" width="2.2" height="2.2" rx=".6"/><rect x="13.5" y="10.5" width="2.2" height="2.2" rx=".6"/><rect x="17" y="10.5" width="2.2" height="2.2" rx=".6"/><rect x="13.5" y="15" width="2.2" height="2.2" rx=".6"/><rect x="17" y="15" width="2.2" height="2.2" rx=".6"/></g>`,
  globe: `<circle cx="12" cy="12" r="9.5" fill="#3a8dde"/><path d="M6 8c2-2 4-1 5 1s-1 3 0 5-2 4-3 3-3-5-2-9zM14 5c2 0 5 1 5.5 4-1 1-3 1-4 0s-1-3-1.5-4zM15 15c2-1 4 0 4 1.5-1 2-3 3-4.5 3 0-1-.5-3.5.5-4.500z" fill="#6fd39a"/><circle cx="12" cy="12" r="9.5" fill="none" stroke="#2a6fb5" stroke-width="1.6"/>`,
  clock: `<circle cx="12" cy="12" r="10" fill="#fff" stroke="#8a97a3" stroke-width="2"/><path d="M12 6.5V12l3.8 2.2" fill="none" stroke="#3a4a58" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"/>`,
  map: `<path d="M3 6.5 9 4l6 2.500L21 4v13.500L15 20l-6-2.500L3 20z" fill="#e9f3ff" stroke="#3a8dde" stroke-width="1.8" stroke-linejoin="round"/><path d="M9 4v13.500M15 6.500V20" stroke="#3a8dde" stroke-width="1.6"/><circle cx="12" cy="11.5" r="2.2" fill="#e5534b"/>`,
  gear: `<path d="M12 2.500l1.7 2.4 2.9-.6.9 2.8 2.8.9-.6 2.900L21.5 12l-2.4 1.7.6 2.9-2.8.9-.9 2.8-2.9-.6L12 21.500l-1.7-2.4-2.9.6-.9-2.8-2.8-.9.6-2.900L2.5 12l2.4-1.7-.6-2.9 2.8-.9.9-2.8 2.9.6z" fill="#8a97a3" stroke="#6b7783" stroke-width="1.2" stroke-linejoin="round"/><circle cx="12" cy="12" r="3.4" fill="#fff"/>`,
  inspect: `<circle cx="10" cy="10" r="6.2" fill="#e9f3ff" stroke="#3a8dde" stroke-width="2.6"/><path d="M14.8 14.8 20.5 20.5" stroke="#3a8dde" stroke-width="3.6" stroke-linecap="round"/><path d="M7.5 8.500a3.2 3.2 0 0 1 2.5-1.7" stroke="#fff" stroke-width="1.6" stroke-linecap="round" fill="none"/>`,
  bid: `<rect x="3" y="18.5" width="12" height="3" rx="1.2" fill="#8a5a2b"/><rect x="2" y="7" width="12" height="5.5" rx="1.5" fill="#f6b93b" stroke="#d98e0b" stroke-width="1.4" transform="rotate(-35 8 9.7)"/><path d="m11.5 11.5 8.5 8.5" stroke="#8a5a2b" stroke-width="3.4" stroke-linecap="round"/>`,
  build: `<path d="M3 11.5 12 3.500l9 8z" fill="#e5534b"/><rect x="5.5" y="11" width="13" height="9.5" rx="1.2" fill="#fff3d6" stroke="#e0c58a" stroke-width="1.2"/><rect x="10" y="14" width="4" height="6.5" rx="1" fill="#8a5a2b"/><rect x="6.8" y="13" width="2.2" height="2.2" rx=".5" fill="#6aa8ee"/><rect x="15" y="13" width="2.2" height="2.2" rx=".5" fill="#6aa8ee"/>`,
  zones: `<rect x="3" y="3" width="8.5" height="8.5" rx="2" fill="#6fd39a"/><rect x="12.5" y="3" width="8.5" height="8.5" rx="2" fill="#f6b93b"/><rect x="3" y="12.5" width="8.5" height="8.5" rx="2" fill="#6aa8ee"/><rect x="12.5" y="12.5" width="8.5" height="8.5" rx="2" fill="#e58a8a"/>`,
  nature: `<rect x="10.5" y="15" width="3" height="6" rx="1" fill="#8a5a2b"/><circle cx="12" cy="9" r="6.5" fill="#3bb273"/><circle cx="8.5" cy="11" r="4" fill="#2f9a63"/><circle cx="15" cy="7.5" r="3.5" fill="#6fd39a"/>`,
  demolish: `<path d="M4 7h16l-1.4 13.200a1.6 1.6 0 0 1-1.6 1.300H7a1.6 1.6 0 0 1-1.6-1.300z" fill="#e5534b"/><rect x="3" y="4.5" width="18" height="3" rx="1.5" fill="#c7403a"/><rect x="9" y="2.5" width="6" height="3" rx="1.2" fill="#c7403a"/><path d="M9.5 10.500v7M14.5 10.500v7" stroke="#fff" stroke-width="1.8" stroke-linecap="round" opacity=".85"/>`,
  star: `<path d="m12 2.5 2.9 5.9 6.5.9-4.7 4.6 1.1 6.500L12 17.3 6.2 20.400l1.1-6.500L2.6 9.300l6.5-.9z" fill="#f6b93b" stroke="#d98e0b" stroke-width="1.4" stroke-linejoin="round"/>`,
  check: `<circle cx="12" cy="12" r="10" fill="#3bb273"/><path d="m7 12.5 3.5 3.500L17 9" fill="none" stroke="#fff" stroke-width="2.8" stroke-linecap="round" stroke-linejoin="round"/>`,
  warn: `<path d="M12 3 22 20.500H2z" fill="#f6b93b" stroke="#d98e0b" stroke-width="1.6" stroke-linejoin="round"/><path d="M12 9.500v5" stroke="#7a4d00" stroke-width="2.4" stroke-linecap="round"/><circle cx="12" cy="17.5" r="1.3" fill="#7a4d00"/>`,
  danger: `<circle cx="12" cy="12" r="10" fill="#e5534b"/><path d="m8 8 8 8M16 8l-8 8" stroke="#fff" stroke-width="2.8" stroke-linecap="round"/>`,
  info: `<circle cx="12" cy="12" r="10" fill="#3a8dde"/><circle cx="12" cy="7.5" r="1.5" fill="#fff"/><path d="M12 11v6" stroke="#fff" stroke-width="2.8" stroke-linecap="round"/>`,
  close: `<path d="m6 6 12 12M18 6 6 18" stroke="currentColor" stroke-width="3" stroke-linecap="round"/>`,
  flag: `<path d="M6 3v18" stroke="#8a5a2b" stroke-width="2.6" stroke-linecap="round"/><path d="M7 4h12l-3 4.5 3 4.500H7z" fill="#e5534b"/>`,
  slope: `<path d="M2 19 22 19 22 6z" fill="#b9c4cf"/><path d="M2 19 22 6" stroke="#6b7783" stroke-width="1.6"/>`,
  area: `<rect x="4" y="4" width="16" height="16" rx="2.5" fill="#e9f3ff" stroke="#3a8dde" stroke-width="2" stroke-dasharray="3.5 2.5"/>`,
  height: `<rect x="7" y="8" width="10" height="13" rx="1.5" fill="#b9c4cf"/><path d="M12 2.500v5M9.8 4.7 12 2.500l2.2 2.2" stroke="#3a8dde" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" fill="none"/>`,
  user: `<circle cx="12" cy="8" r="4.2" fill="#8a97a3"/><path d="M4 21c0-4.5 3.6-7 8-7s8 2.5 8 7z" fill="#8a97a3"/>`,
  "wx-sun": `<g stroke="#f6a623" stroke-width="2.2" stroke-linecap="round"><path d="M12 2.5v2.4M12 19.100v2.400M2.500 12h2.400M19.100 12h2.400M5.300 5.300 7 7M17 17l1.700 1.700M5.300 18.700 7 17M17 7l1.700-1.700"/></g><circle cx="12" cy="12" r="5" fill="#fdc83a" stroke="#f6a623" stroke-width="1.4"/>`,
  "wx-partly": `<g stroke="#f6a623" stroke-width="2" stroke-linecap="round"><path d="M8 2.500v2M2.500 8h2M3.900 3.900l1.400 1.400M12.100 3.900l-1.400 1.400"/></g><circle cx="8" cy="8" r="3.800" fill="#fdc83a" stroke="#f6a623" stroke-width="1.2"/><path d="M8 19h10.500a3.500 3.500 0 0 0 .4-7 5 5 0 0 0-9.600 1A3 3 0 0 0 8 19z" fill="#fff" stroke="#9fb4c8" stroke-width="1.6" stroke-linejoin="round"/>`,
  "wx-moon": `<path d="M19.500 14.500A8.500 8.500 0 0 1 9.500 4.500a8.500 8.500 0 1 0 10 10z" fill="#f3e9b8" stroke="#c9b866" stroke-width="1.4" stroke-linejoin="round"/><circle cx="18.500" cy="5" r="1" fill="#f3e9b8"/><circle cx="21" cy="9" r=".7" fill="#f3e9b8"/>`,
  "wx-moon-partly": `<path d="M13.500 8.500A5 5 0 0 1 7.500 2.500a5 5 0 1 0 6 6z" fill="#f3e9b8" stroke="#c9b866" stroke-width="1.2" stroke-linejoin="round"/><path d="M8 19h10.500a3.500 3.500 0 0 0 .4-7 5 5 0 0 0-9.600 1A3 3 0 0 0 8 19z" fill="#dfe7f1" stroke="#8fa5ba" stroke-width="1.6" stroke-linejoin="round"/>`,
  "wx-cloud": `<path d="M6.500 19h11a4 4 0 0 0 .5-7.970 6 6 0 0 0-11.500 1.400A3.300 3.300 0 0 0 6.500 19z" fill="#eef3f8" stroke="#8fa5ba" stroke-width="1.8" stroke-linejoin="round"/>`,
  "wx-rain": `<path d="M6.500 15h11a4 4 0 0 0 .5-7.970 6 6 0 0 0-11.500 1.400A3.300 3.300 0 0 0 6.500 15z" fill="#d5dfe9" stroke="#8fa5ba" stroke-width="1.8" stroke-linejoin="round"/><path d="M8 18l-1 3M12.500 18l-1 3M17 18l-1 3" stroke="#3a8dde" stroke-width="2.200" stroke-linecap="round"/>`,
  "wx-snow": `<path d="M6.500 14h11a4 4 0 0 0 .5-7.970 6 6 0 0 0-11.500 1.400A3.300 3.300 0 0 0 6.500 14z" fill="#e6edf4" stroke="#8fa5ba" stroke-width="1.8" stroke-linejoin="round"/><g fill="#6aa8ee"><circle cx="8" cy="18" r="1.500"/><circle cx="12.500" cy="20.500" r="1.500"/><circle cx="17" cy="18" r="1.500"/></g>`,
  "wx-storm": `<path d="M6.500 14h11a4 4 0 0 0 .5-7.970 6 6 0 0 0-11.500 1.400A3.300 3.300 0 0 0 6.500 14z" fill="#aab8c6" stroke="#6f8196" stroke-width="1.800" stroke-linejoin="round"/><path d="m12.800 12-3 5h2.800l-1.400 5 4.600-6.500h-2.800l1.400-3.500z" fill="#fdc83a" stroke="#d98e0b" stroke-width="1.100" stroke-linejoin="round"/>`,
  "wx-fog": `<path d="M6.500 12h11a4 4 0 0 0 .5-7.970 6 6 0 0 0-11.500 1.400A3.300 3.300 0 0 0 6.500 12z" fill="#e6edf4" stroke="#8fa5ba" stroke-width="1.800" stroke-linejoin="round"/><path d="M4 15.500h16M6 19h12M4 22.500h13" stroke="#9fb4c8" stroke-width="2" stroke-linecap="round" transform="translate(0 -1.500)"/>`,
  hammer: `<rect x="3" y="4" width="11" height="5.5" rx="1.6" fill="#8a97a3" transform="rotate(35 8.5 6.7)"/><path d="m11 10 9 9" stroke="#8a5a2b" stroke-width="3.4" stroke-linecap="round"/>`,
};

export const iconNames = Object.keys(P);

/** Returns an inline SVG string. `size` in px (default 24). */
export function icon(name, size = 24) {
  const body = P[name];
  if (!body) return "";
  return `<svg class="ico ico-${name}" viewBox="0 0 24 24" width="${size}" height="${size}" aria-hidden="true" focusable="false">${body}</svg>`;
}
