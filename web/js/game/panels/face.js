// Procedural avatar portrait. T22 imports renderFace(seed, mood) for map pins.
// Same seed and mood always return the same SVG. No uploads, fixed palettes.

const SKIN = ["#f6d3b4", "#f1c7a3", "#e0a878", "#c68642", "#8d5524", "#6b3b22"];
const HAIR = ["#2b2118", "#5c3317", "#c4a574", "#1c1c1c", "#8e2f2f", "#d9d4cc", "#3d2a22"];
const CLOTHES = ["#3a8dde", "#3bb273", "#e5534b", "#f6b93b", "#7a5bd0", "#2a6fb5", "#e07a3d"];
const HAIR_STYLES = ["short", "bob", "curly", "bun", "spiky", "fringe"];
const MOODS = new Set(["happy", "content", "hungry", "tired", "bored", "grumpy"]);

function hash32(input) {
  const s = String(input);
  let h = 2166136261;
  for (let i = 0; i < s.length; i++) {
    h ^= s.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  return h >>> 0;
}

function pick(list, seed, salt) {
  return list[hash32(`${seed}:${salt}`) % list.length];
}

/** Back sits behind the skull; front stops above the eyes so the mood stays readable. */
function hair(style) {
  const back = {
    bob: `<path d="M30 96c2-48 22-66 50-66s48 18 50 66c-4 22-16 36-50 36s-46-14-50-36z"/>`,
    curly: `<g>
      <circle cx="46" cy="70" r="16"/><circle cx="114" cy="70" r="16"/>
      <circle cx="40" cy="96" r="14"/><circle cx="120" cy="96" r="14"/>
      <ellipse cx="80" cy="78" rx="52" ry="40"/>
    </g>`,
    bun: `<g><circle cx="80" cy="30" r="15"/><ellipse cx="80" cy="78" rx="50" ry="42"/></g>`,
    spiky: `<path d="M34 100 46 36 62 72 74 24 86 70 100 30 114 68 126 40 130 100c-10-6-20-4-26 2-8-8-18-8-24 0-8-6-16-8-22-2z"/>`,
    fringe: `<ellipse cx="80" cy="80" rx="50" ry="44"/>`,
    short: `<ellipse cx="80" cy="78" rx="48" ry="40"/>`,
  }[style] || `<ellipse cx="80" cy="78" rx="48" ry="40"/>`;
  const front = {
    bob: `<path d="M34 78c6-36 20-50 46-50s40 14 46 50c-8-18-18-24-28-20-6 10-12 14-18 14s-12-4-18-14c-10-4-20 2-28 20z"/>`,
    curly: `<g>
      <circle cx="52" cy="48" r="13"/><circle cx="74" cy="38" r="14"/><circle cx="98" cy="38" r="14"/><circle cx="118" cy="50" r="12"/>
    </g>`,
    bun: `<path d="M36 74c8-32 20-46 44-46s36 14 44 46c-10-16-22-20-30-16-4 8-10 12-14 12s-10-4-14-12c-8-4-20 0-30 16z"/>`,
    spiky: `<path d="M40 72 52 34 66 64 78 26 92 62 106 32 118 66 124 46 124 72c-8-10-16-8-22 0-6-10-14-10-20 0-6-8-14-8-20 0z"/>`,
    fringe: `<path d="M32 70c6-34 22-46 48-46s42 12 48 46c-6-8-16 2-24 6-6-12-14-16-24-16s-18 4-24 16c-8-4-18-14-24-6z"/>`,
    short: `<path d="M36 72c6-30 20-44 44-44s38 14 44 44c-8-14-20-18-30-14-4-8-12-12-14-12s-10 4-14 12c-10-4-22 0-30 14z"/>`,
  }[style] || `<path d="M36 72c6-30 20-44 44-44s38 14 44 44c-8-14-20-18-30-14-4-8-12-12-14-12s-10 4-14 12c-10-4-22 0-30 14z"/>`;
  return {
    back: `<g fill="HAIR">${back}</g>`,
    front: `<g fill="HAIR">${front}</g>`,
  };
}

function eyes(mood) {
  const look = mood === "bored" ? 5 : 0;
  const down = mood === "hungry" || mood === "tired" ? 3 : 0;
  const ry = mood === "tired" ? 6 : mood === "grumpy" ? 10 : 13;
  const eye = (cx) => {
    const px = cx + look;
    const py = 80 + down;
    const lid = mood === "tired"
      ? `<path d="M${cx - 14} 76 Q ${cx} 70 ${cx + 14} 78 V86 Q ${cx} 74 ${cx - 14} 76z" fill="SKIN"/>`
      : "";
    return `<ellipse cx="${cx}" cy="80" rx="14" ry="${ry}" fill="#fff"/>
      <circle cx="${px}" cy="${py}" r="5.5" fill="#2a2118"/>
      <circle cx="${px - 2}" cy="${py - 2}" r="1.8" fill="#fff"/>${lid}`;
  };
  return eye(62) + eye(98);
}

function brows(mood) {
  if (mood === "grumpy") {
    return `<path d="M48 62 74 70" stroke="#3a2a22" stroke-width="3.5" stroke-linecap="round" fill="none"/>
      <path d="M112 62 86 70" stroke="#3a2a22" stroke-width="3.5" stroke-linecap="round" fill="none"/>`;
  }
  if (mood === "happy") {
    return `<path d="M48 66 Q60 58 74 64" stroke="#3a2a22" stroke-width="3.2" stroke-linecap="round" fill="none"/>
      <path d="M86 64 Q100 58 112 66" stroke="#3a2a22" stroke-width="3.2" stroke-linecap="round" fill="none"/>`;
  }
  if (mood === "hungry") {
    return `<path d="M48 64 Q60 70 74 62" stroke="#3a2a22" stroke-width="3.2" stroke-linecap="round" fill="none"/>
      <path d="M86 62 Q100 70 112 64" stroke="#3a2a22" stroke-width="3.2" stroke-linecap="round" fill="none"/>`;
  }
  if (mood === "tired") {
    return `<path d="M48 68 H74" stroke="#3a2a22" stroke-width="3" stroke-linecap="round"/>
      <path d="M86 68 H112" stroke="#3a2a22" stroke-width="3" stroke-linecap="round"/>`;
  }
  return `<path d="M48 64 H74" stroke="#3a2a22" stroke-width="3" stroke-linecap="round"/>
    <path d="M86 64 H112" stroke="#3a2a22" stroke-width="3" stroke-linecap="round"/>`;
}

function mouth(mood) {
  if (mood === "happy") {
    return `<path data-mouth="smile" d="M58 112 Q80 136 102 112" stroke="#8d3b4a" stroke-width="4" fill="#e07a8a" stroke-linecap="round"/>`;
  }
  if (mood === "content") {
    return `<path data-mouth="soft" d="M64 114 Q80 126 96 114" stroke="#8d3b4a" stroke-width="3.5" fill="none" stroke-linecap="round"/>`;
  }
  if (mood === "hungry") {
    return `<ellipse data-mouth="open" cx="80" cy="118" rx="10" ry="8" fill="#6b2a36"/>`;
  }
  if (mood === "tired") {
    return `<path data-mouth="flat" d="M66 118 H94" stroke="#8d3b4a" stroke-width="3.5" stroke-linecap="round"/>`;
  }
  if (mood === "bored") {
    return `<path data-mouth="line" d="M64 116 H96" stroke="#8d3b4a" stroke-width="3.5" stroke-linecap="round"/>`;
  }
  return `<path data-mouth="frown" d="M62 124 Q80 108 98 124" stroke="#8d3b4a" stroke-width="4" fill="none" stroke-linecap="round"/>`;
}

/**
 * @param {string|number} seed Stable seed, typically the account id.
 * @param {string} [mood] happy | content | hungry | tired | bored | grumpy
 * @returns {string} SVG markup.
 */
export function renderFace(seed, mood = "content") {
  const s = String(seed ?? "0");
  const m = MOODS.has(mood) ? mood : "content";
  const skin = pick(SKIN, s, "skin");
  const hairColor = pick(HAIR, s, "hair");
  const clothes = pick(CLOTHES, s, "clothes");
  const style = pick(HAIR_STYLES, s, "style");
  const locks = hair(style);
  const glasses = hash32(`${s}:glasses`) % 5 === 0;
  const freckles = hash32(`${s}:freckles`) % 4 === 0;
  const blush = m === "happy" || m === "content"
    ? `<ellipse cx="50" cy="104" rx="8" ry="5" fill="#e8897a" opacity=".45"/>
       <ellipse cx="110" cy="104" rx="8" ry="5" fill="#e8897a" opacity=".45"/>`
    : "";
  const spots = freckles
    ? `<g fill="#b56a45" opacity=".7">
        <circle cx="68" cy="100" r="1.3"/><circle cx="74" cy="104" r="1.2"/><circle cx="86" cy="104" r="1.2"/><circle cx="92" cy="100" r="1.3"/>
      </g>`
    : "";
  const specs = glasses
    ? `<g fill="none" stroke="#2c3844" stroke-width="2.4">
        <circle cx="62" cy="80" r="16"/><circle cx="98" cy="80" r="16"/><path d="M78 80 H82" stroke-linecap="round"/>
      </g>`
    : "";
  const body = `
    <rect width="160" height="176" rx="32" fill="#e7f3fb"/>
    <path d="M18 150 Q80 112 142 150 V176 H18 Z" fill="${clothes}"/>
    <path d="M18 150 Q80 128 142 150" fill="none" stroke="#fff" stroke-width="3" opacity=".35"/>
    <rect x="68" y="118" width="24" height="28" rx="10" fill="${skin}"/>
    <ellipse cx="36" cy="92" rx="10" ry="14" fill="${skin}"/>
    <ellipse cx="124" cy="92" rx="10" ry="14" fill="${skin}"/>
    ${locks.back.replaceAll("HAIR", hairColor)}
    <ellipse cx="80" cy="90" rx="46" ry="50" fill="${skin}"/>
    ${locks.front.replaceAll("HAIR", hairColor)}
    ${blush}
    ${eyes(m).replaceAll("SKIN", skin)}
    ${brows(m)}
    ${mouth(m)}
    ${spots}
    ${specs}
  `;
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 160 176" width="160" height="176" data-mood="${m}" data-hair="${style}" role="img" aria-hidden="true">${body}</svg>`;
}
