// Toolbar glyphs. Same chunky 24×24 language as web/js/game/icons.js.

function svg(body) {
  return `<svg class="ico" viewBox="0 0 24 24" width="34" height="34" aria-hidden="true" focusable="false">${body}</svg>`;
}

const I = {
  avatar: svg(`<circle cx="12" cy="9" r="4.2" fill="#f6d3b4"/><path d="M5 20c.6-3.6 3.2-5.5 7-5.5s6.4 1.9 7 5.5" fill="#3a8dde"/><path d="M8.2 9.2c.2-1.6 1.6-2.6 3.8-2.6 1.4 0 2.6.4 3.4 1.2" fill="none" stroke="#5c3317" stroke-width="1.6" stroke-linecap="round"/>`),
  today: svg(`<circle cx="8" cy="9" r="3.2" fill="#fdc83a"/><path d="M7 16.5h11a3.2 3.2 0 0 0 .3-6.4 4.6 4.6 0 0 0-8.8 1.2A2.6 2.6 0 0 0 7 16.5z" fill="#fff" stroke="#9fb4c8" stroke-width="1.4"/>`),
  diary: svg(`<rect x="4" y="3.5" width="16" height="17" rx="2.5" fill="#fff7e8" stroke="#e0c58a" stroke-width="1.6"/><path d="M8 8h8M8 12h8M8 16h5" stroke="#c4a574" stroke-width="1.6" stroke-linecap="round"/>`),
  places: svg(`<path d="M12 21s6-5.2 6-10a6 6 0 1 0-12 0c0 4.8 6 10 6 10z" fill="#e5534b"/><circle cx="12" cy="11" r="2.2" fill="#fff"/>`),
  business: svg(`<path d="M4 10.5 12 4l8 6.5" fill="#e5534b"/><rect x="5" y="10" width="14" height="9.5" rx="1.4" fill="#fff3d6" stroke="#e0c58a" stroke-width="1.2"/><rect x="10" y="13.5" width="4" height="6" fill="#8a5a2b"/>`),
  rentals: svg(`<path d="M4 11 12 4.5 20 11" fill="#3bb273"/><rect x="6" y="11" width="12" height="8.5" rx="1.2" fill="#e9f8ef" stroke="#2f9a63" stroke-width="1.3"/><circle cx="12" cy="15" r="1.4" fill="#f6b93b"/>`),
  wallet: svg(`<rect x="3" y="6" width="18" height="13" rx="2.4" fill="#f6b93b" stroke="#d98e0b" stroke-width="1.4"/><circle cx="16" cy="12.5" r="1.6" fill="#fff3d0"/><path d="M3 9.5h18" stroke="#d98e0b" stroke-width="1.4"/>`),
  civic: svg(`<path d="M4 18.5h16" stroke="#8a97a3" stroke-width="1.8" stroke-linecap="round"/><path d="M6 18V9M10 18V9M14 18V9M18 18V9" stroke="#3a8dde" stroke-width="2" stroke-linecap="round"/><path d="M4 9h16L12 4z" fill="#3a8dde"/>`),
  inbox: svg(`<path d="M5 16.5V10a7 7 0 0 1 14 0v6.5" fill="#e9f3ff" stroke="#3a8dde" stroke-width="1.7" stroke-linejoin="round"/><path d="M4 16.5h16v2.2a1.6 1.6 0 0 1-1.6 1.6H5.6A1.6 1.6 0 0 1 4 18.7z" fill="#3a8dde"/><circle cx="12" cy="6.2" r="1.1" fill="#e5534b"/>`),
};

export function panelIcon(id) {
  return I[id] || I.avatar;
}

const CAT_COLOR = {
  groceries: "#3bb273", cafe: "#c68642", restaurant: "#e07a3d", bar: "#7a5bd0",
  clothing: "#e5534b", home: "#8a5a2b", pharmacy: "#3a8dde", vehicles: "#4a5a69",
  electronics: "#2a6fb5", leisure: "#d98e0b", hobby: "#2f9a63", personal_care: "#d96c9a",
  hotel: "#6aa8ee", park: "#3bb273", museum: "#7a5bd0", library: "#3a8dde",
  place_of_worship: "#8a5a2b", viewpoint: "#3a8dde",
};

export function catMark(cat) {
  const fill = CAT_COLOR[cat] || "#8a97a3";
  return `<svg class="p-cat" viewBox="0 0 32 32" width="28" height="28" aria-hidden="true"><rect x="2" y="2" width="28" height="28" rx="9" fill="${fill}"/><circle cx="16" cy="16" r="5" fill="#fff" opacity=".9"/></svg>`;
}
