// Tiny i18n helper: t(key, params). Dictionaries are plain objects; a missing
// key falls back to English, then to the key itself. {name} placeholders.

const en = {
  "plot.buyBusiness": "Buy business",
  "plot.placeBid": "Place bid",
  "plot.npcRun": "NPC-run",
  "plot.business": "Business",
  "plot.publicBuilding": "Public building",
  "plot.publicNote": "Public building: not for sale.",
  "plot.workplaceFor": "Workplace for: {jobs}",
  "plot.alsoHere": "Also in this building",
  "plot.apartment": "Apartment building",
  "plot.house": "House",
  "plot.tower": "Tower block",
  "plot.shopsBelow": "Shops and flats",
  "plot.commercial": "Commercial building",
  "plot.office": "Office building",
  "plot.civic": "Public building",
  "plot.minBid": "Min bid",
  "plot.noBuyCivic": "Public buildings cannot be bought.",
  "status.public": "Public",
  "cat.groceries": "Groceries",
  "cat.cafe": "Café",
  "cat.restaurant": "Restaurant",
  "cat.bar": "Bar",
  "cat.clothing": "Clothing",
  "cat.home": "Home & hardware",
  "cat.pharmacy": "Pharmacy",
  "cat.vehicles": "Vehicles & fuel",
  "cat.electronics": "Electronics",
  "cat.leisure": "Leisure & sport",
  "cat.hobby": "Books & hobby",
  "cat.personal_care": "Personal care",
  "cat.hotel": "Hotel",
  "cat.school": "School",
  "cat.university": "University",
  "cat.hospital": "Hospital",
  "cat.clinic": "Clinic",
  "cat.bank": "Bank",
  "cat.police": "Police station",
  "cat.fire_station": "Fire station",
  "cat.townhall": "Town hall",
  "cat.place_of_worship": "Place of worship",
  "cat.library": "Library",
  "cat.museum": "Museum",
  "job.Teacher": "Teacher", "job.Janitor": "Janitor", "job.Lecturer": "Lecturer", "job.Researcher": "Researcher",
  "job.Nurse": "Nurse", "job.Doctor": "Doctor", "job.Banker": "Banker", "job.Cashier": "Cashier",
  "job.Police officer": "Police officer", "job.Firefighter": "Firefighter", "job.Clerk": "Clerk",
  "job.Official": "Official", "job.Caretaker": "Caretaker", "job.Librarian": "Librarian",
  "job.Curator": "Curator", "job.Guide": "Guide",
  "wx.clear": "Clear", "wx.partly": "Partly cloudy", "wx.cloudy": "Cloudy", "wx.drizzle": "Drizzle",
  "wx.rain": "Rain", "wx.snow": "Snow", "wx.sleet": "Freezing rain", "wx.storm": "Thunderstorm",
  "wx.fog": "Fog", "wx.unknown": "Weather loading",
  "wx.forecast": "Forecast, NOAA GFS", "settings.lowFx": "Low effects (no rain or snow particles)",
};

const hu = {
  "plot.buyBusiness": "Üzlet vásárlása",
  "plot.placeBid": "Ajánlat tétele",
  "plot.npcRun": "NPC üzemelteti",
  "plot.business": "Üzlet",
  "plot.publicBuilding": "Középület",
  "plot.publicNote": "Középület: nem eladó.",
  "plot.workplaceFor": "Munkahely: {jobs}",
  "plot.alsoHere": "Ugyanebben az épületben",
  "plot.apartment": "Társasház",
  "plot.house": "Családi ház",
  "plot.tower": "Toronyház",
  "plot.shopsBelow": "Üzletek és lakások",
  "plot.commercial": "Kereskedelmi épület",
  "plot.office": "Irodaház",
  "plot.civic": "Középület",
  "plot.minBid": "Minimális ajánlat",
  "plot.noBuyCivic": "Középület nem vásárolható meg.",
  "status.public": "Köz",
  "cat.groceries": "Élelmiszer",
  "cat.cafe": "Kávézó",
  "cat.restaurant": "Étterem",
  "cat.bar": "Bár",
  "cat.clothing": "Ruházat",
  "cat.home": "Otthon és barkács",
  "cat.pharmacy": "Gyógyszertár",
  "cat.vehicles": "Járművek és üzemanyag",
  "cat.electronics": "Elektronika",
  "cat.leisure": "Szabadidő és sport",
  "cat.hobby": "Könyv és hobbi",
  "cat.personal_care": "Szépségápolás",
  "cat.hotel": "Szálloda",
  "cat.school": "Iskola",
  "cat.university": "Egyetem",
  "cat.hospital": "Kórház",
  "cat.clinic": "Rendelő",
  "cat.bank": "Bank",
  "cat.police": "Rendőrség",
  "cat.fire_station": "Tűzoltóság",
  "cat.townhall": "Városháza",
  "cat.place_of_worship": "Templom",
  "cat.library": "Könyvtár",
  "cat.museum": "Múzeum",
  "job.Teacher": "Tanár", "job.Janitor": "Gondnok", "job.Lecturer": "Oktató", "job.Researcher": "Kutató",
  "job.Nurse": "Ápoló", "job.Doctor": "Orvos", "job.Banker": "Bankár", "job.Cashier": "Pénztáros",
  "job.Police officer": "Rendőr", "job.Firefighter": "Tűzoltó", "job.Clerk": "Ügyintéző",
  "job.Official": "Tisztviselő", "job.Caretaker": "Gondnok", "job.Librarian": "Könyvtáros",
  "job.Curator": "Kurátor", "job.Guide": "Idegenvezető",
  "wx.clear": "Derült", "wx.partly": "Részben felhős", "wx.cloudy": "Borult", "wx.drizzle": "Szitálás",
  "wx.rain": "Eső", "wx.snow": "Havazás", "wx.sleet": "Ónos eső", "wx.storm": "Zivatar",
  "wx.fog": "Köd", "wx.unknown": "Időjárás betöltése",
  "wx.forecast": "Előrejelzés, NOAA GFS", "settings.lowFx": "Kevesebb effekt (nincs eső- és hórészecske)",
};

const DICTS = { en, hu };
let lang = "en";
try {
  const saved = typeof localStorage !== "undefined" ? localStorage.getItem("pocity.lang") : null;
  const nav = typeof navigator !== "undefined" ? (navigator.language || "") : "";
  lang = DICTS[saved] ? saved : DICTS[nav.slice(0, 2)] ? nav.slice(0, 2) : "en";
} catch { /* storage unavailable */ }

export const setLang = (l) => { if (DICTS[l]) lang = l; };
export const getLang = () => lang;

/**
 * Merge a module's own messages into the dictionaries, so each feature
 * module can own its strings without editing this file:
 *   registerMessages({ en: { "rent.title": "Rentals" }, hu: { … } });
 * Locales not seen before are created; earlier keys are never overwritten.
 */
export function registerMessages(byLocale) {
  for (const [loc, msgs] of Object.entries(byLocale || {})) {
    const dict = (DICTS[loc] ??= {});
    for (const [k, v] of Object.entries(msgs)) if (!(k in dict)) dict[k] = v;
  }
}

/** t("plot.workplaceFor", { jobs: "Nurse" }) */
export function t(key, params) {
  let s = DICTS[lang][key] ?? en[key] ?? key;
  if (params) s = s.replace(/\{(\w+)\}/g, (m, k) => (params[k] !== undefined ? String(params[k]) : m));
  return s;
}
