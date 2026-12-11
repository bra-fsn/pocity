// Diary lines are templates, not free text. The variant is a hash of
// (day, seq), so the postcard stays the same when the panel reloads.

import { formatCoins, hash32 } from "./util.js";

const FAM = ["new", "known", "regular", "favourite"];

const VARIANTS = {
  "visit.favourite": ["diary.visit.favourite", "diary.visit.favourite.2", "diary.visit.favourite.3"],
  "visit.regular": ["diary.visit.regular.1", "diary.visit.regular.2", "diary.visit.regular.3"],
  "visit.known": ["diary.visit.known.1", "diary.visit.known.2", "diary.visit.known.3"],
  "visit.new": ["diary.visit.new.1", "diary.visit.new.2", "diary.visit.new.3"],
  visit: ["diary.visit.1", "diary.visit.2", "diary.visit.3"],
  "choice.morning": ["diary.choice.morning.1", "diary.choice.morning.2", "diary.choice.morning.3"],
  "choice.evening": ["diary.choice.evening.1", "diary.choice.evening.2", "diary.choice.evening.3"],
  met: ["diary.met.1", "diary.met.2", "diary.met.3"],
  "mood.happy": ["diary.mood.happy.1", "diary.mood.happy.2"],
  "mood.content": ["diary.mood.content.1", "diary.mood.content.2"],
  "mood.hungry": ["diary.mood.hungry.1", "diary.mood.hungry.2"],
  "mood.tired": ["diary.mood.tired.1", "diary.mood.tired.2"],
  "mood.bored": ["diary.mood.bored.1", "diary.mood.bored.2"],
  "mood.grumpy": ["diary.mood.grumpy.1", "diary.mood.grumpy.2"],
  "weather.clear": ["diary.weather.clear.1", "diary.weather.clear.2"],
  "weather.partly": ["diary.weather.partly.1", "diary.weather.partly.2"],
  "weather.cloudy": ["diary.weather.cloudy.1", "diary.weather.cloudy.2"],
  "weather.rain": ["diary.weather.rain.1", "diary.weather.rain.2"],
  "weather.drizzle": ["diary.weather.drizzle.1", "diary.weather.drizzle.2"],
  "weather.snow": ["diary.weather.snow.1", "diary.weather.snow.2"],
  "weather.sleet": ["diary.weather.sleet.1", "diary.weather.sleet.2"],
  "weather.storm": ["diary.weather.storm.1", "diary.weather.storm.2"],
  "weather.fog": ["diary.weather.fog.1", "diary.weather.fog.2"],
  "weather.unknown": ["diary.weather.unknown.1"],
  purchase: ["diary.purchase.1", "diary.purchase.2"],
  hazard: ["diary.hazard.1", "diary.hazard.2"],
  travel: ["diary.travel.1", "diary.travel.2"],
  evict: ["diary.evict.1", "diary.evict.2"],
  work: ["diary.work.1", "diary.work.2"],
  sleep: ["diary.sleep.1", "diary.sleep.2"],
  fallback: ["diary.fallback"],
};

const WX_ALIAS = {
  clear: "clear", sun: "clear", sunny: "clear", none: "clear",
  partly: "partly", partly_cloudy: "partly",
  cloudy: "cloudy", cloud: "cloudy", overcast: "cloudy",
  rain: "rain", rainy: "rain",
  drizzle: "drizzle",
  snow: "snow", snowy: "snow",
  sleet: "sleet", freezing: "sleet", ice: "sleet",
  storm: "storm", thunder: "storm", thunderstorm: "storm",
  fog: "fog", foggy: "fog", mist: "fog",
};

export function normalizeWeather(value) {
  const s = String(value ?? "").trim().toLowerCase().replace(/\s+/g, "_");
  return WX_ALIAS[s] || "unknown";
}

/** Weather code for a fact, using the bake's precip types when there's no label. */
export function weatherCode(fact) {
  if (!fact || typeof fact !== "object") return "unknown";
  const raw = typeof fact.weather === "string" ? fact.weather : (fact.code || fact.summary);
  if (typeof raw === "string" && raw) return normalizeWeather(raw);
  const src = typeof fact.weather === "object" && fact.weather ? fact.weather : fact;
  const type = src.type ?? src.precip_type;
  const thunder = Number(src.thunder ?? 0);
  const cloud = Number(src.cloud ?? src.cloud_cover ?? 0);
  const precip = Number(src.precip_mm_h ?? src.precip ?? 0);
  if (thunder > 0.5) return "storm";
  if (type === 3 || type === "sleet") return "sleet";
  if (type === 2 || type === "snow") return precip > 0.2 || type === 2 ? "snow" : "cloudy";
  if ((type === 1 || type === "rain") && precip > 0.5) return "rain";
  if (type === 1 || precip > 0.1) return "drizzle";
  if (cloud > 0.75) return "cloudy";
  if (cloud > 0.3) return "partly";
  if (src.temp_c != null || cloud === 0 || type === 0) return "clear";
  return "unknown";
}

export function dayWeatherCode(facts) {
  const list = Array.isArray(facts) ? facts : [];
  const dedicated = list.find((f) => (f.k || f.kind) === "weather");
  if (dedicated) return weatherCode(dedicated);
  const tagged = list.find((f) => f.weather != null);
  if (!tagged) return "unknown";
  return weatherCode(typeof tagged.weather === "object" ? tagged.weather : { weather: tagged.weather });
}

function kindOf(fact) {
  const k = fact?.k || fact?.kind || "";
  if (k === "choice" || (k === "visit" && (fact.slot === "morning" || fact.slot === "evening") && fact.choice)) {
    return fact.slot === "evening" ? "choice.evening" : "choice.morning";
  }
  if (k === "choice") return fact.slot === "evening" ? "choice.evening" : "choice.morning";
  if (k === "visit") {
    const named = FAM.includes(fact.familiarity) ? fact.familiarity : FAM[fact.level];
    return named ? `visit.${named}` : "visit";
  }
  if (k === "weather") return `weather.${weatherCode(fact)}`;
  if (k === "mood") {
    const m = fact.mood || fact.value;
    return ["happy", "content", "hungry", "tired", "bored", "grumpy"].includes(m) ? `mood.${m}` : "mood.content";
  }
  if (k === "met" || k === "friend") return "met";
  if (k === "purchase") return "purchase";
  if (k === "hazard") return "hazard";
  if (k === "travel" || k === "arrived") return "travel";
  if (k === "evict" || k === "evicted" || k === "homeless") return "evict";
  if (k === "work") return "work";
  if (k === "sleep" || k === "rest") return "sleep";
  return "fallback";
}

function placeLabel(fact, t) {
  const named = fact.name || fact.place_name || (fact.place && typeof fact.place === "object" ? fact.place.name : null);
  if (named) return String(named);
  const cat = fact.cat || fact.category;
  // A snake_case id such as "soup_kitchen" is not display text.
  if (typeof fact.place === "string" && !/^[nwr]\d+$/i.test(fact.place) && !(cat && /^[a-z]+(_[a-z]+)+$/.test(fact.place))) return fact.place;
  if (cat) return t("cat." + cat);
  return t("diary.somewhere");
}

function lineParams(fact, t) {
  const amount = fact.price ?? fact.amount;
  return {
    place: placeLabel(fact, t),
    friend: String(fact.friend || fact.display_name || fact.friend_name || fact.name || t("diary.someone")),
    city: String(fact.city_name || fact.city || fact.to_name || t("diary.somewhere")),
    mode: t("panel.mode." + (fact.mode || "walk")),
    amount: amount != null ? formatCoins(amount) : "",
    hazard: t("panel.hazard." + (fact.hazard || fact.hazard_kind || "storm")),
    cat: t("cat." + (fact.cat || fact.category || "cafe")),
  };
}

/** Stable template key for (fact, day, seq). */
export function variantKey(fact, day, seq) {
  const kind = kindOf(fact || {});
  const keys = VARIANTS[kind] || VARIANTS.fallback;
  const idx = hash32(`${day}|${seq}`) % keys.length;
  return keys[idx];
}

export function diaryLine(fact, day, seq, t) {
  const kind = kindOf(fact || {});
  const keys = VARIANTS[kind] || VARIANTS.fallback;
  const idx = hash32(`${day}|${seq}`) % keys.length;
  const params = lineParams(fact || {}, t);
  for (let n = 0; n < keys.length; n++) {
    const key = keys[(idx + n) % keys.length];
    const s = t(key, params);
    if (s !== key) return s;
  }
  return t("diary.fallback", params);
}

export function diaryLines(dayEntry, t) {
  const day = dayEntry?.day || "";
  const facts = Array.isArray(dayEntry?.facts) ? dayEntry.facts : [];
  return facts.map((fact, i) => diaryLine(fact, day, fact.seq ?? i, t));
}

export function diaryPlain(dayEntry, t) {
  return diaryLines(dayEntry, t).join(" ");
}
