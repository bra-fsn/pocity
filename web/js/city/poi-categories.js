// POI -> game category mapping, shared by the mesh worker, the HUD and (later)
// the server. Dependency free. Input is the OpenMapTiles `poi` layer
// (class, subclass). Business categories follow docs/explanation/game-design.md
// ("Businesses at launch"); civic kinds are public buildings / employers.

// Business categories: colour (sRGB hex, bright toy palette), price multiplier
// for the minimum bid (commerce costs more than housing), label for the UI.
export const CATEGORIES = {
  groceries: { colour: 0x6cc24a, mult: 1.6, label: "Groceries" },
  cafe: { colour: 0xb97a4b, mult: 1.8, label: "Café" },
  restaurant: { colour: 0xe8503a, mult: 2.0, label: "Restaurant" },
  bar: { colour: 0x8e5bd6, mult: 1.8, label: "Bar" },
  clothing: { colour: 0xe85fa0, mult: 1.9, label: "Clothing" },
  home: { colour: 0xe39b2d, mult: 1.5, label: "Home & hardware" },
  pharmacy: { colour: 0x2fb5a3, mult: 2.0, label: "Pharmacy" },
  vehicles: { colour: 0x4a78d6, mult: 1.7, label: "Vehicles & fuel" },
  electronics: { colour: 0x2fa7e0, mult: 2.1, label: "Electronics" },
  leisure: { colour: 0xf2c11b, mult: 1.8, label: "Leisure & sport" },
  hobby: { colour: 0xe5732f, mult: 1.5, label: "Books & hobby" },
  personal_care: { colour: 0xf08fb0, mult: 1.4, label: "Personal care" },
  hotel: { colour: 0x2c5fb8, mult: 2.6, label: "Hotel" },
};

// Civic kinds: not for sale. `jobs` are the careers the building employs.
export const CIVIC = {
  school: { colour: 0x5a8f3d, label: "School", jobs: ["Teacher", "Janitor"] },
  university: { colour: 0x3f6fb0, label: "University", jobs: ["Lecturer", "Researcher"] },
  hospital: { colour: 0xd8443f, label: "Hospital", jobs: ["Nurse", "Doctor"] },
  clinic: { colour: 0xe0605a, label: "Clinic", jobs: ["Nurse", "Doctor"], weak: true },
  bank: { colour: 0x3e8e6e, label: "Bank", jobs: ["Banker", "Cashier"], weak: true },
  police: { colour: 0x34506e, label: "Police station", jobs: ["Police officer"] },
  fire_station: { colour: 0xe2492b, label: "Fire station", jobs: ["Firefighter"] },
  townhall: { colour: 0x7b6ac4, label: "Town hall", jobs: ["Clerk", "Official"] },
  place_of_worship: { colour: 0x9a8a6a, label: "Place of worship", jobs: ["Caretaker"] },
  library: { colour: 0x6a7fa8, label: "Library", jobs: ["Librarian"] },
  museum: { colour: 0xa8707a, label: "Museum", jobs: ["Curator", "Guide"] },
};

export const BUSINESS_CATS = Object.keys(CATEGORIES);
export const CIVIC_KINDS = Object.keys(CIVIC);
export const ALL_CATS = [...BUSINESS_CATS, ...CIVIC_KINDS];

export const colourOf = (cat) => (CATEGORIES[cat] || CIVIC[cat] || { colour: 0x999999 }).colour;
export const isCivicCat = (cat) => Object.prototype.hasOwnProperty.call(CIVIC, cat);

// Price multiplier for non-business plots by kind (housing = 1).
export const KIND_MULT = { residential: 1, mixed: 1.3, commercial: 1.5 };
export const MAX_BUSINESSES = 6;
export const MATCH_RADIUS_M = 8;

// "class|subclass" -> category, then "class|*" fallbacks. A null value ignores
// the point (street furniture, transport, public art ...).
const RULES = {
  // food and drink
  "restaurant|*": "restaurant", "fast_food|*": "restaurant", "food_court|*": "restaurant",
  "cafe|*": "cafe", "ice_cream|*": "cafe", "shop|coffee": "cafe", "shop|tea": "cafe", "shop|pastry": "cafe",
  "bar|*": "bar", "beer|*": "bar", "biergarten|*": "bar", "pub|*": "bar", "nightclub|*": "bar",
  "grocery|*": "groceries", "bakery|*": "groceries", "butcher|*": "groceries", "greengrocer|*": "groceries",
  "alcohol_shop|*": "groceries",
  "shop|convenience": "groceries", "shop|supermarket": "groceries", "shop|deli": "groceries",
  "shop|confectionery": "groceries", "shop|chocolate": "groceries", "shop|tobacco": "groceries",
  "shop|general": "groceries", "shop|seafood": "groceries", "shop|greengrocer": "groceries",
  // clothing
  "clothing_store|*": "clothing", "shop|clothes": "clothing", "shop|shoes": "clothing", "shop|bag": "clothing",
  "shop|jewelry": "clothing", "shop|watches": "clothing", "shop|fabric": "clothing", "shop|tailor": "clothing",
  // home
  "shop|furniture": "home", "shop|interior_decoration": "home", "shop|hardware": "home",
  "shop|doityourself": "home", "shop|florist": "home", "shop|garden_centre": "home", "shop|houseware": "home",
  "shop|kitchen": "home", "shop|lighting": "home", "shop|carpet": "home", "shop|antiques": "home",
  // health retail
  "pharmacy|*": "pharmacy", "shop|chemist": "pharmacy", "shop|optician": "pharmacy", "shop|hearing_aids": "pharmacy",
  "shop|medical_supply": "pharmacy",
  // vehicles
  "fuel|*": "vehicles", "car|*": "vehicles", "car_repair|*": "vehicles", "car_wash|*": "vehicles",
  "bicycle|*": "vehicles", "bicycle_rental|*": "vehicles", "motorcycle|*": "vehicles",
  "shop|car": "vehicles", "shop|car_repair": "vehicles", "shop|motorcycle": "vehicles", "shop|bicycle": "vehicles",
  "shop|tyres": "vehicles", "shop|car_parts": "vehicles",
  // electronics
  "shop|electronics": "electronics", "shop|mobile_phone": "electronics", "shop|computer": "electronics",
  "shop|video_games": "electronics", "shop|photo": "electronics", "shop|telecommunication": "electronics",
  // leisure and sport
  "sports_centre|*": "leisure", "fitness_centre|*": "leisure", "cinema|*": "leisure", "theatre|*": "leisure",
  "escape_game|*": "leisure", "swimming_pool|*": "leisure", "bowling_alley|*": "leisure", "casino|*": "leisure",
  "amusement|*": "leisure", "attraction|attraction": "leisure", "art_gallery|gallery": "leisure",
  "art_gallery|arts_centre": "leisure", "art_gallery|art": "leisure", "zoo|*": "leisure", "aquarium|*": "leisure",
  "shop|ticket": "leisure",
  // books, toys, hobby
  "library|books": "hobby", "shop|books": "hobby", "shop|toys": "hobby", "shop|sports": "hobby",
  "music|*": "hobby", "shop|music": "hobby", "shop|musical_instrument": "hobby", "shop|stationery": "hobby",
  "shop|gift": "hobby", "shop|pet": "hobby", "shop|copyshop": "hobby", "shop|art": "hobby", "shop|craft": "hobby",
  "chess|*": "hobby", "shop|games": "hobby", "shop|collector": "hobby", "shop|hobby": "hobby",
  // personal care
  "hairdresser|*": "personal_care", "shop|hairdresser": "personal_care", "shop|beauty": "personal_care",
  "shop|massage": "personal_care", "shop|cosmetics": "personal_care", "shop|perfumery": "personal_care",
  "shop|tattoo": "personal_care", "laundry|*": "personal_care", "shop|laundry": "personal_care",
  "shop|dry_cleaning": "personal_care", "shop|nail_salon": "personal_care", "spa|*": "personal_care",
  // lodging
  "lodging|dormitory": null, "lodging|*": "hotel",
  // civic and employers
  "school|*": "school", "kindergarten|*": "school", "office|educational_institution": "school",
  "college|*": "university", "university|*": "university",
  "hospital|clinic": "clinic", "hospital|*": "hospital", "doctors|*": "clinic", "dentist|*": "clinic",
  "clinic|*": "clinic", "veterinary|*": null,
  "bank|*": "bank",
  "police|*": "police", "fire_station|*": "fire_station",
  "town_hall|*": "townhall", "office|government": "townhall",
  "place_of_worship|*": "place_of_worship",
  "library|*": "library", "museum|*": "museum",
  // street furniture and the rest: ignored (explicit, so unknown shops can fall back)
  "waste_basket|*": null, "bench|*": null, "bicycle_parking|*": null, "gate|*": null, "lift_gate|*": null,
  "bus|*": null, "atm|*": null, "parking|*": null, "bollard|*": null, "entrance|*": null,
  "drinking_water|*": null, "telephone|*": null, "shelter|*": null, "toilets|*": null, "railway|*": null,
  "post|*": null, "information|*": null, "recycling|*": null, "playground|*": null, "park|*": null,
  "garden|*": null, "dog_park|*": null, "pitch|*": null, "art_gallery|artwork": null, "ferry_terminal|*": null,
  "castle|*": null, "office|*": null, "charging_station|*": null,
};

/** classifyPoi(class, subclass) -> category id (business or civic) or null. */
export function classifyPoi(cls, sub) {
  if (!cls) return null;
  let v = RULES[`${cls}|${sub}`];
  if (v === undefined) v = RULES[`${cls}|*`];
  if (v !== undefined) return v;
  if (cls === "shop") return "hobby"; // unknown retail: general shop
  return null;
}

// Plot kinds
export const PLOT_KINDS = ["residential", "commercial", "civic", "mixed"];

/**
 * Pick plot category/kind from a plot's businesses list.
 * @param businesses [{cat, rank}] (rank: lower = more important; optional)
 * @param ctx { landuse: 'residential'|'commercial'|'industrial'|'institution'|'', heightM, areaM2 }
 * @returns { category: string|'', kind }
 */
export function classifyPlot(businesses, ctx = {}) {
  const biz = businesses.filter((b) => !isCivicCat(b.cat));
  const civ = businesses.filter((b) => isCivicCat(b.cat));
  const strongCiv = civ.filter((b) => !CIVIC[b.cat].weak);
  const rank = (b) => (typeof b.rank === "number" ? b.rank : 99);
  const best = (a) => a.slice().sort((x, y) => rank(x) - rank(y))[0];
  const commercialZone = ctx.landuse === "commercial" || ctx.landuse === "retail";
  const tall = (ctx.heightM || 0) >= 15;
  const area = ctx.areaM2 || 0;

  if (strongCiv.length && !(biz.length >= 3 && commercialZone)) {
    return { category: best(strongCiv).cat, kind: "civic" };
  }
  if (biz.length) {
    const kind = tall && !commercialZone && biz.length <= 2 && ctx.landuse === "residential" ? "mixed" : "commercial";
    return { category: best(biz).cat, kind };
  }
  if (civ.length) {
    // clinic / bank only: civic when it is a real building, otherwise a ground-floor tenant
    if (area >= 400 || ctx.landuse !== "residential") return { category: best(civ).cat, kind: "civic" };
    return { category: "", kind: "mixed" };
  }
  const lu = ctx.landuse;
  if (lu === "institution") return { category: "", kind: "civic" };
  if (lu === "commercial" || lu === "retail" || lu === "industrial") return { category: "", kind: "commercial" };
  if (lu === "residential") return { category: "", kind: "residential" };
  if ((ctx.heightM || 0) >= 60) return { category: "", kind: "commercial" };
  if ((ctx.heightM || 0) >= 25) return { category: "", kind: "mixed" };
  return { category: "", kind: "residential" };
}

/** Minimum-bid multiplier for a plot (build.js plot object or HUD descriptor). */
export function priceMultiplier(plot) {
  if (plot && plot.category && CATEGORIES[plot.category] && plot.kind !== "residential") return CATEGORIES[plot.category].mult;
  return (plot && KIND_MULT[plot.kind]) || 1;
}

export const isBuyable = (plot) => !plot || plot.kind !== "civic";
export const jobsOf = (cat) => (CIVIC[cat] ? CIVIC[cat].jobs : []);
