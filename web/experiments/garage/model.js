// Garage experiment: vehicles, fuel and petrol stations as pure functions.
// No DOM, no network, no imports: runs in the browser and under `node --test`.
//
// Money. 1 coin = 1 international (PPP) dollar. A real price in US dollars
// becomes coins by dividing by the country's price level ratio
// (PPP / market exchange rate, config.md "reality snapshot": Hungary 0.53),
// then multiplying by city.price_index, which starts at 1. That is the same
// rule the plot, rent and wage formulas use (config/economy.yaml, BALANCE.md).
// Every figure below is a rounded real-world average; see README.md.

// ---------------------------------------------------------------- countries

// plr = price level ratio. Pump and tariff prices are US dollars per litre or
// kWh; transit is US dollars. Approximate 2025 values, to be replaced by the
// reality snapshot (see README "Integration").
export const COUNTRIES = {
  HU: { name: "Hungary", plr: 0.53, petrol: 1.55, diesel: 1.6, homeKwh: 0.1, publicKwh: 0.42, transitPass: 26, transitFare: 1.25 },
  PL: { name: "Poland", plr: 0.52, petrol: 1.5, diesel: 1.55, homeKwh: 0.2, publicKwh: 0.5, transitPass: 25, transitFare: 1.0 },
  DE: { name: "Germany", plr: 0.78, petrol: 1.95, diesel: 1.85, homeKwh: 0.38, publicKwh: 0.58, transitPass: 63, transitFare: 3.4 },
  FR: { name: "France", plr: 0.78, petrol: 1.95, diesel: 1.85, homeKwh: 0.24, publicKwh: 0.45, transitPass: 90, transitFare: 2.5 },
  GB: { name: "United Kingdom", plr: 0.8, petrol: 1.85, diesel: 1.95, homeKwh: 0.35, publicKwh: 0.62, transitPass: 90, transitFare: 3.4 },
  US: { name: "United States", plr: 1.0, petrol: 0.82, diesel: 0.98, homeKwh: 0.17, publicKwh: 0.45, transitPass: 85, transitFare: 2.75 },
  MC: { name: "Monaco", plr: 0.85, petrol: 2.1, diesel: 2.0, homeKwh: 0.24, publicKwh: 0.5, transitPass: 36, transitFare: 2.0 },
  IN: { name: "India", plr: 0.25, petrol: 1.2, diesel: 1.1, homeKwh: 0.08, publicKwh: 0.25, transitPass: 8, transitFare: 0.2 },
};

export const KWH_PER_UNIT = { petrol: 8.9, diesel: 9.9, electric: 1 }; // fuel energy per litre, per kWh

// ------------------------------------------------------------------ catalogue

// energy: null = muscle, "petrol", "diesel", "electric".
// cityPer100 / hwyPer100: real-world litres or kWh per 100 km (not the WLTP
//   label). hwyKmh: typical speed on the arterial/ring-road part, with traffic.
// eff: tank (or battery) to wheel efficiency used for the climbing term;
// regen: share of the climb energy returned on the way down.
// hillSlow: speed lost per 1 % average uphill gradient (muscle bikes suffer).
// overheadMin: parking, locking, charging cable, per leg.
// fixedUsdYear: insurance, road tax, inspection, scheduled service.
// wearUsdKm: tyres, brakes, repairs per km.
// depreciation: share of value lost per year (declining balance).
export const VEHICLES = [
  { id: "bike", name: "Bike", energy: null, priceUsd: 450, cityPer100: 0, hwyPer100: 0, tank: 0, cityKmh: 15, hwyKmh: 15, noHighway: true, circuity: 1.25, overheadMin: 2, hillSlow: 0.07, wet: true, massKg: 90, eff: 1, regen: 0, fixedUsdYear: 40, wearUsdKm: 0.01, depreciation: 0.12, pitch: "Cheap and free to run; hills and rain hurt." },
  { id: "ebike", name: "E-bike", energy: "electric", homeOnly: true, priceUsd: 1900, cityPer100: 0.8, hwyPer100: 0.9, tank: 0.5, cityKmh: 21, hwyKmh: 21, noHighway: true, circuity: 1.25, overheadMin: 2, hillSlow: 0.02, wet: true, massKg: 110, eff: 0.35, regen: 0, fixedUsdYear: 80, wearUsdKm: 0.02, depreciation: 0.15, pitch: "Flattens hills; the battery lasts a few days." },
  { id: "scooter", name: "Scooter 125", energy: "petrol", priceUsd: 2800, cityPer100: 2.3, hwyPer100: 3.0, tank: 6, cityKmh: 28, hwyKmh: 55, circuity: 1.3, overheadMin: 2, hillSlow: 0.01, wet: true, massKg: 130, eff: 0.16, regen: 0, fixedUsdYear: 270, wearUsdKm: 0.03, depreciation: 0.13, pitch: "Cheapest motor, slips through traffic." },
  { id: "motorbike", name: "Motorbike 650", energy: "petrol", priceUsd: 8000, cityPer100: 5.0, hwyPer100: 4.6, tank: 15, cityKmh: 30, hwyKmh: 85, circuity: 1.3, overheadMin: 2, hillSlow: 0, wet: true, massKg: 280, eff: 0.18, regen: 0, fixedUsdYear: 630, wearUsdKm: 0.05, depreciation: 0.1, pitch: "Fast on every road, exposed to weather." },
  { id: "petrol", name: "Small petrol car", energy: "petrol", priceUsd: 17500, cityPer100: 7.0, hwyPer100: 5.4, tank: 40, cityKmh: 25, hwyKmh: 70, circuity: 1.35, overheadMin: 4, hillSlow: 0, massKg: 1250, eff: 0.22, regen: 0, fixedUsdYear: 760, wearUsdKm: 0.06, depreciation: 0.12, pitch: "The default car: cheap to buy, thirsty in town." },
  { id: "diesel", name: "Compact diesel", energy: "diesel", priceUsd: 24000, cityPer100: 6.2, hwyPer100: 4.9, tank: 50, cityKmh: 25, hwyKmh: 70, circuity: 1.35, overheadMin: 4, hillSlow: 0, massKg: 1450, eff: 0.26, regen: 0, fixedUsdYear: 900, wearUsdKm: 0.07, depreciation: 0.13, pitch: "Pays off only on long, fast commutes." },
  { id: "hybrid", name: "Hybrid", energy: "petrol", priceUsd: 27000, cityPer100: 4.2, hwyPer100: 5.2, tank: 40, cityKmh: 25, hwyKmh: 70, circuity: 1.35, overheadMin: 4, hillSlow: 0, massKg: 1400, eff: 0.28, regen: 0.45, fixedUsdYear: 850, wearUsdKm: 0.06, depreciation: 0.11, pitch: "Best fuel economy in town, no plug." },
  { id: "ev", name: "Electric car", energy: "electric", priceUsd: 36000, cityPer100: 14.5, hwyPer100: 19.5, tank: 55, cityKmh: 25, hwyKmh: 70, circuity: 1.35, overheadMin: 4, hillSlow: 0, massKg: 1650, eff: 0.85, regen: 0.7, fixedUsdYear: 650, wearUsdKm: 0.05, depreciation: 0.15, pitch: "Cheapest per km when you can charge at home." },
];

// Walking and transit are the baselines. Transit speed is door to door through
// the stops, plus access and waiting in overheadMin.
export const WALK = { id: "walk", name: "Walk", walk: true, cityKmh: 4.8, hwyKmh: 4.8, noHighway: true, circuity: 1.2, overheadMin: 0, hillSlow: 0.05, energy: null };
export const TRANSIT = { id: "transit", name: "Transit", transit: true, cityKmh: 19, hwyKmh: 19, noHighway: true, circuity: 1.25, overheadMin: 10, hillSlow: 0, energy: null };

export const MODEL = {
  priceIndex: 1,
  refuelBelow: 0.25, // refuel when the tank is under this share ...
  reserveShare: 1.2, // ... or holds less than this multiple of the next leg
  minFillUnits: { petrol: 5, diesel: 5, electric: 8 }, // smallest purchase worth the stop
  fuelStopMin: { petrol: 6, diesel: 6, electric: 25 },
  maxDetourKm: 6,
  detourWeightMin: 0.1, // coins per minute of detour when choosing a station (price dominates)
  valueOfTime: 0.5, // share of the hourly wage, DfT / EU handbook convention for commuting
  rainShare: 0.18, // share of days a muscle bike or motorbike stays at home
  wholesaleMult: 0.93, // station cost as a share of the reference pump price (duties and VAT included)
  priceBand: [0.93, 1.15], // player price limits as a multiple of the reference price
  pStop: 0.0125, // share of passing vehicles that fill up at a station on that trip
  fillUnits: 34, // litres per fill
  evShare: 0.04, // vehicles no longer buying liquid fuel
  elasticityBeta: 14, // station choice: weight = exp(-beta * (price/ref - 1)); 1 % dearer than a rival 100 m away loses about 13 % of the pair's customers
  distPenaltyPer100m: 0.12, // extra logit penalty per 100 m of walk or drive to a competitor
  outsideRel: 0, // drivers who fill up elsewhere on their way: a street-price station ...
  outsideKm: 1.2, // ... this far off
  reachM: 700,
};

// ------------------------------------------------------------------- helpers

export function mulberry32(seed) {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

export function hashStr(s) {
  let h = 2166136261;
  for (let i = 0; i < s.length; i++) h = Math.imul(h ^ s.charCodeAt(i), 16777619);
  return (h >>> 0) / 4294967296;
}

export function poisson(lambda, rnd) {
  if (lambda <= 0) return 0;
  if (lambda > 40) {
    // normal approximation, Box-Muller
    const u = Math.max(rnd(), 1e-12);
    const v = rnd();
    return Math.max(0, Math.round(lambda + Math.sqrt(lambda) * Math.sqrt(-2 * Math.log(u)) * Math.cos(2 * Math.PI * v)));
  }
  const L = Math.exp(-lambda);
  let k = 0;
  let p = 1;
  do {
    k++;
    p *= rnd();
  } while (p > L);
  return k - 1;
}

export function distKm(a, b) {
  const R = 6371.0088;
  const rad = Math.PI / 180;
  const dLat = (b.lat - a.lat) * rad;
  const dLon = (b.lon - a.lon) * rad;
  const s = Math.sin(dLat / 2) ** 2 + Math.cos(a.lat * rad) * Math.cos(b.lat * rad) * Math.sin(dLon / 2) ** 2;
  return 2 * R * Math.asin(Math.sqrt(s));
}

export function fmt(n, digits = 0) {
  return Number(n).toLocaleString("en-US", { minimumFractionDigits: digits, maximumFractionDigits: digits });
}

export const clamp = (x, lo, hi) => Math.min(hi, Math.max(lo, x));

// ------------------------------------------------------------------- prices

export const country = (c) => COUNTRIES[c] || COUNTRIES.HU;

export function usdToCoins(usd, cc = "HU", priceIndex = MODEL.priceIndex) {
  return (usd / country(cc).plr) * priceIndex;
}

// Reference pump price in coins per litre (or per kWh for "electric").
export function refPrice(fuel, cc = "HU", priceIndex = MODEL.priceIndex) {
  const c = country(cc);
  const usd = fuel === "electric" ? c.publicKwh : fuel === "diesel" ? c.diesel : c.petrol;
  return usdToCoins(usd, cc, priceIndex);
}

export const homeKwhPrice = (cc = "HU", priceIndex = MODEL.priceIndex) => usdToCoins(country(cc).homeKwh, cc, priceIndex);

export function vehicle(id) {
  const v = [...VEHICLES, WALK, TRANSIT].find((x) => x.id === id);
  if (!v) throw new Error(`unknown vehicle ${id}`);
  return v;
}

// Catalogue entry priced for a country: purchase price, per-day fixed and
// depreciation costs in coins. Depreciation is the 5-year average of a
// declining-balance schedule.
export function priced(v, cc = "HU", priceIndex = MODEL.priceIndex) {
  const price = usdToCoins(v.priceUsd, cc, priceIndex);
  const dep = v.depreciation || 0;
  const after5 = price * (1 - dep) ** 5;
  return {
    price,
    fixedPerDay: usdToCoins(v.fixedUsdYear, cc, priceIndex) / 365,
    wearPerKm: usdToCoins(v.wearUsdKm, cc, priceIndex),
    depreciationPerDay: (price - after5) / (5 * 365),
    resale: (years) => price * (1 - dep) ** years * 0.85, // npc_market.buy_back_at
    rangeKm: v.tank && v.cityPer100 ? (v.tank / ((v.cityPer100 * 0.6 + v.hwyPer100 * 0.4) / 100)) : Infinity,
  };
}

// ---------------------------------------------------------------- travelling

// A leg: { straightKm, hwyShare, ascent, descent }  (metres of climb and drop
// along the way). Rush is a speed multiplier on the city part (1 = free flow).
function split(m, leg) {
  const km = leg.straightKm * m.circuity;
  const h = m.noHighway ? 0 : clamp(leg.hwyShare ?? 0, 0, 1);
  return { km, kmH: km * h, kmC: km * (1 - h) };
}

export function legMinutes(m, leg, rush = 1) {
  const { km, kmH, kmC } = split(m, leg);
  const grade = km > 0 ? ((leg.ascent || 0) / (km * 1000)) * 100 : 0;
  const slope = clamp(1 - m.hillSlow * grade, 0.4, 1.1);
  const vc = m.cityKmh * rush * slope;
  const vh = m.hwyKmh * Math.sqrt(rush) * slope;
  return (kmC / vc + (kmH ? kmH / vh : 0)) * 60 + m.overheadMin;
}

// Energy used on a leg, in litres or kWh. Pieces: city and arterial base
// consumption; a stop-and-go term below 30 km/h; an aero term on the arterial
// part (normalised at 80 km/h); climbing as m*g*h over drivetrain efficiency,
// with a share returned on descents for hybrids and EVs.
export function legEnergy(v, leg, rush = 1) {
  if (!v.energy) return { units: 0, per100: 0, km: split(v, leg).km };
  const { km, kmH, kmC } = split(v, leg);
  const cf = 1 + 0.01 * Math.max(0, 30 - v.cityKmh * rush);
  const af = 0.6 + 0.4 * (v.hwyKmh / 80) ** 2;
  const flat = (v.cityPer100 * cf * kmC + v.hwyPer100 * af * kmH) / 100;
  const perM = (v.massKg * 9.81) / 3.6e6; // kWh of potential energy per metre
  const up = (perM * (leg.ascent || 0)) / v.eff;
  const down = ((perM * (leg.descent || 0)) / v.eff) * (v.regen || 0);
  const kwhPerUnit = KWH_PER_UNIT[v.energy];
  const climb = (up - down) / kwhPerUnit;
  const units = Math.max(flat * 0.6, flat + climb);
  return { units, per100: km ? (units / km) * 100 : 0, km };
}

// ----------------------------------------------------------------- stations

// Annual average daily traffic by road class. Rounded from city traffic counts
// (Budapest arterials 20 to 40 thousand vehicles a day).
export const AADT = { motorway: 50000, trunk: 30000, primary: 22000, secondary: 11000, tertiary: 6000, minor: 2500, service: 1500 };

// Chain price level against the reference price (street price comparisons).
const BRAND_MULT = { MOL: 1.0, OMV: 1.02, Shell: 1.03, Orlen: 0.99, Avia: 0.98, Auchan: 0.96, "M.Petrol": 0.97, "M. Petrol": 0.97 };

const DOW = [1.0, 0.98, 0.98, 1.0, 1.15, 0.95, 0.85]; // Monday first, mean 0.99
const HOUR = [0.2, 0.1, 0.1, 0.1, 0.3, 1, 2.2, 4, 5, 4.5, 4.2, 4.6, 5, 4.6, 4.8, 5.4, 6.4, 7, 6.4, 5, 3.4, 2.2, 1.2, 0.6];
const HOUR_SUM = HOUR.reduce((a, b) => a + b, 0);

export function openShare(open) {
  let s = 0;
  for (let h = 0; h < 24; h++) if (isOpen(open, h)) s += HOUR[h];
  return s / HOUR_SUM;
}
export function isOpen(open, hour) {
  const [a, b] = open;
  return a <= b ? hour >= a && hour < b : hour >= a || hour < b;
}

// Turn the extract's stations into a market: traffic, hours, an NPC price
// multiple. `players` maps station id to { mult } for stations a player runs.
export function buildNetwork(extract, cc = "HU", players = {}) {
  const stations = extract.stations.map((s) => {
    const open = hashStr("o" + s.id) < 0.35 ? [0, 24] : [5, 23];
    const brand = s.name in BRAND_MULT ? s.name : null;
    const mult = brand ? BRAND_MULT[s.name] : 0.97 + hashStr("m" + s.id) * 0.05;
    return { ...s, aadt: AADT[s.road] ?? AADT.minor, open, mult: players[s.id]?.mult ?? mult, player: !!players[s.id], chain: !!brand };
  });
  const chargers = (extract.chargers || []).map(([lo, la], i) => ({
    id: `c${i}`,
    lon: lo / 1e5,
    lat: la / 1e5,
    name: "Charger",
    open: [0, 24],
    mult: 0.9 + hashStr("c" + i) * 0.2,
  }));
  return { stations, chargers, cc };
}

export function stationPrice(s, fuel, cc = "HU", priceIndex = MODEL.priceIndex) {
  return refPrice(fuel, cc, priceIndex) * s.mult;
}

// Expected customers per day for each station, by sharing the traffic pool at
// every station among the stations within reach (logit on relative price and
// distance, plus an "outside" option for drivers who skip the area). Pools are
// conserved: what a station loses, a rival or the outside option gains.
export function expectedCustomers(stations, opts = {}) {
  const M = { ...MODEL, ...opts };
  const out = new Map(stations.map((s) => [s.id, 0]));
  const km = 111.32;
  const cosLat = Math.cos((stations[0]?.lat ?? 47.5) * (Math.PI / 180));
  const reachKm = M.reachM / 1000;
  const cell = new Map();
  const key = (x, y) => `${x},${y}`;
  const gx = (s) => Math.floor((s.lon * km * cosLat) / reachKm);
  const gy = (s) => Math.floor((s.lat * km) / reachKm);
  for (const s of stations) {
    const k = key(gx(s), gy(s));
    if (!cell.has(k)) cell.set(k, []);
    cell.get(k).push(s);
  }
  const near = (s) => {
    const res = [];
    for (let dx = -1; dx <= 1; dx++)
      for (let dy = -1; dy <= 1; dy++)
        for (const t of cell.get(key(gx(s) + dx, gy(s) + dy)) || []) {
          const d = distKm(s, t);
          if (d <= reachKm) res.push([t, d]);
        }
    return res;
  };
  const evKeep = 1 - M.evShare;
  for (const s of stations) {
    const pool = s.aadt * M.pStop * evKeep;
    if (!(pool > 0)) continue;
    const cands = near(s);
    const w = cands.map(([t, d]) => (isOpen(t.open, 12) ? Math.exp(-M.elasticityBeta * (t.mult - 1) - M.distPenaltyPer100m * (d * 10)) : 0));
    const w0 = Math.exp(-M.elasticityBeta * M.outsideRel - M.distPenaltyPer100m * M.outsideKm * 10);
    const total = w.reduce((a, b) => a + b, 0) + w0;
    cands.forEach(([t], i) => out.set(t.id, out.get(t.id) + (pool * w[i]) / total));
  }
  // closed hours: a station only sees the demand that arrives while it is open
  for (const s of stations) out.set(s.id, out.get(s.id) * openShare(s.open));
  return out;
}

// Land and staff costs for a station (config/economy.yaml, BALANCE.md).
export function stationCosts({ areaM2 = 600, cc = "HU", priceIndex = 1, openHours = 18, staffPerHour = 1.2, wagePerHour = 12, gdpPcPpp = 45200, sizeFactor = 5.133 } = {}) {
  const perM2 = gdpPcPpp * 0.08 * (0.7 + (0.3 * sizeFactor) / 5) * priceIndex;
  const value = perM2 * areaM2 * 1.4; // commercial kind_mult
  return {
    plotValue: value,
    rentDay: (value * 0.055) / 365,
    upkeepDay: (value * 0.01) / 365,
    propertyTaxDay: (value * 0.006) / 365,
    staffDay: openHours * staffPerHour * wagePerHour,
  };
}

// One player-run station over `days` days. Returns daily rows and a summary.
// `price` is the station's price multiple of the reference (1 = street price).
export function simulateStation(network, stationId, opts = {}) {
  const o = { days: 30, seed: 7, price: null, priceIndex: 1, salesTaxOnMargin: 0.08, salesTaxOnRevenue: 0, shop: true, trafficScale: 1, areaM2: 600, ...opts };
  const cc = network.cc;
  const mine = network.stations.find((s) => s.id === stationId);
  if (!mine) throw new Error("unknown station");
  const lo = MODEL.priceBand[0];
  const hi = MODEL.priceBand[1];
  const mult = clamp(o.price ?? mine.mult, lo, hi);
  const stations = network.stations.map((s) => (s.id === stationId ? { ...s, mult, aadt: s.aadt * o.trafficScale } : { ...s, aadt: s.aadt * o.trafficScale }));
  const exp = expectedCustomers(stations);
  const lambda = exp.get(stationId);
  const ref = (0.62 * refPrice("petrol", cc, o.priceIndex) + 0.38 * refPrice("diesel", cc, o.priceIndex)) * (o.fuelMult ?? 1); // blended street price
  const wholesale = ref * MODEL.wholesaleMult;
  const pump = ref * mult;
  const costs = stationCosts({ areaM2: o.areaM2, cc, priceIndex: o.priceIndex, openHours: mine.open[1] - mine.open[0] });
  const rnd = mulberry32(o.seed);
  const rows = [];
  const shopMargin = o.shop ? 1.1 * o.priceIndex : 0; // coins of shop margin per fuel customer
  for (let d = 0; d < o.days; d++) {
    const dow = DOW[d % 7];
    const customers = poisson(lambda * dow, rnd);
    const litres = customers * MODEL.fillUnits * (0.9 + rnd() * 0.2);
    const revenue = litres * pump;
    const cogs = litres * wholesale;
    const margin = revenue - cogs;
    const tax = Math.max(0, margin) * o.salesTaxOnMargin + revenue * o.salesTaxOnRevenue;
    const shop = customers * shopMargin;
    const operating = margin - tax + shop - costs.staffDay;
    rows.push({ day: d, customers, litres, revenue, cogs, margin, tax, shop, staff: costs.staffDay, operating, profit: operating - costs.rentDay - costs.upkeepDay - costs.propertyTaxDay });
  }
  const sum = (k) => rows.reduce((a, r) => a + r[k], 0);
  const near = stations
    .filter((s) => s.id !== stationId && distKm(s, mine) <= MODEL.reachM / 1000)
    .map((s) => ({ id: s.id, name: s.name, street: s.street, km: distKm(s, mine), mult: s.mult, price: s.mult * ref, customers: exp.get(s.id) }))
    .sort((a, b) => a.km - b.km);
  return {
    opts: o,
    shopMargin,
    station: mine,
    ref,
    pump,
    wholesale,
    mult,
    lambda,
    costs,
    rows,
    competitors: near,
    totals: { customers: sum("customers"), litres: sum("litres"), revenue: sum("revenue"), cogs: sum("cogs"), margin: sum("margin"), tax: sum("tax"), shop: sum("shop"), operating: sum("operating"), profit: sum("profit"), staff: sum("staff") },
  };
}

// Expected (no noise) monthly operating profit for each price multiple.
export function priceCurve(network, stationId, opts = {}, steps = 24) {
  const [lo, hi] = MODEL.priceBand;
  const pts = [];
  for (let i = 0; i <= steps; i++) {
    const price = lo + ((hi - lo) * i) / steps;
    const r = simulateStation(network, stationId, { ...opts, price, days: 28, seed: 1 });
    pts.push({ price, ...expectedMonth(r, 28) });
  }
  return pts;
}
function expectedMonth(r, days) {
  const meanDow = DOW.reduce((a, b) => a + b, 0) / 7;
  const c = r.lambda * meanDow * days;
  const litres = c * MODEL.fillUnits;
  const margin = litres * (r.pump - r.wholesale);
  const tax = Math.max(0, margin) * r.opts.salesTaxOnMargin + litres * r.pump * r.opts.salesTaxOnRevenue;
  const shop = c * r.shopMargin;
  const operating = margin - tax + shop - r.costs.staffDay * days;
  return { customers: c, margin, operating, profit: operating - (r.costs.rentDay + r.costs.upkeepDay + r.costs.propertyTaxDay) * days };
}

// ----------------------------------------------------------- avatar simulation

// Where and how an avatar lives. Places carry lon, lat and elevation (m).
// roughness: metres of climb per km added by rolling streets, both ways.
export function makeLegs(profile, dayIndex) {
  const dow = dayIndex % 7; // 0 = Monday
  const ph = profile.places;
  const rough = profile.roughness ?? 6;
  const leg = (from, to, hour, hwy, label) => {
    const straightKm = distKm(ph[from], ph[to]);
    const dz = (ph[to].elev ?? 0) - (ph[from].elev ?? 0);
    const base = rough * straightKm * 1.3;
    return { from, to, hour, label, straightKm, hwyShare: hwy, ascent: base + Math.max(0, dz), descent: base + Math.max(0, -dz) };
  };
  const out = [];
  const h = profile.hwyShare ?? {};
  if (dow < 5) {
    out.push(leg("home", "work", 8, h.work ?? 0.2, "work"));
    if ((dow === 1 || dow === 3) && ph.shop) {
      out.push(leg("work", "shop", 17.25, h.shop ?? 0, "the shops"));
      out.push(leg("shop", "home", 18, h.shop ?? 0, "home"));
    } else out.push(leg("work", "home", 17.25, h.work ?? 0.2, "home"));
  } else if (dow === 5 && ph.leisure) {
    out.push(leg("home", "leisure", 10.5, h.leisure ?? 0.3, "the park"));
    out.push(leg("leisure", "home", 15, h.leisure ?? 0.3, "home"));
  }
  return out;
}

function makeLegsWeek(profile) {
  return [0, 1, 5].flatMap((d) => makeLegs(profile, d));
}

export function diaryLine(e) {
  const mins = Math.round(e.minutes);
  const toWhere = e.label === "home" ? "home" : `to ${e.label}`;
  const verb = { walk: "Walked", transit: "Took the tram", bike: "Cycled", ebike: "Rode the e-bike", scooter: "Rode the scooter", motorbike: "Rode the motorbike" }[e.mode] || "Drove";
  const base = `${verb} ${toWhere} in ${mins} min`;
  const parts = [];
  if (e.refuel) {
    const r = e.refuel;
    const where = r.street ? `the ${r.name} on ${r.street}` : `the ${r.name}`;
    parts.push(r.kind === "electric" ? `charged at ${where} for ${fmt(r.cost)} coins` : `filled up at ${where} for ${fmt(r.cost)} coins`);
  }
  if (e.fallback === "nofuel") parts.unshift("couldn't afford fuel");
  if (e.fallback === "short") parts.unshift("the tank was too low for the trip");
  if (e.fallback === "rain") parts.unshift("rain");
  if (e.fallback === "elsewhere") parts.unshift("the vehicle was left at the other end");
  if (e.fallback) return `${e.fallbackMode === "walk" ? "Walked" : "Took the tram"} ${toWhere} in ${mins} min (${parts[0]}${e.fare ? `, fare ${fmt(e.fare, 1)} coins` : ""})`;
  return parts.length ? `${base}, ${parts.join(", ")}` : base;
}

function pickStation(list, here, there, fuel, hour, cc, priceIndex, unitsWanted, circ, v, wage, fuelMult = 1) {
  const direct = distKm(here, there);
  let best = null;
  for (const s of list) {
    if (!isOpen(s.open, Math.floor(hour))) continue;
    const detour = Math.max(0, distKm(here, s) + distKm(s, there) - direct) * circ;
    if (detour > MODEL.maxDetourKm) continue;
    const price = fuel === "electric" ? usdToCoins(country(cc).publicKwh, cc, priceIndex) * s.mult : stationPrice(s, fuel, cc, priceIndex);
    const mins = (detour / v.cityKmh) * 60;
    const score = price * unitsWanted + mins * MODEL.detourWeightMin * (wage / 12) + detour * 0.1;
    if (!best || score < best.score) best = { s, price: price * fuelMult, detour, mins, score };
  }
  return best;
}

// Run a month. `mode` is a vehicle id, "walk" or "transit".
export function simulateMonth(profile, modeId, opts = {}) {
  const o = { days: 30, seed: 3, cc: "HU", priceIndex: 1, network: null, homeCharging: true, keepPass: true, fuelMult: 1, ...opts };
  const m = vehicle(modeId);
  const cc = o.cc;
  const pr = m.id === "walk" || m.id === "transit" ? null : priced(m, cc, o.priceIndex);
  const living = profile.rentDay + profile.foodDay;
  const wage = profile.wagePerHour;
  const rnd = mulberry32(o.seed);
  const t = country(cc);
  const passDay = usdToCoins(t.transitPass, cc, o.priceIndex) / 30;
  const fareLeg = usdToCoins(t.transitFare, cc, o.priceIndex);
  const kind = m.energy;
  const cap = m.tank || 0;
  let tank = m.energy === "electric" ? cap : cap * 0.5; // petrol starts half full, so a month does not begin with a free tank
  const tankStart = tank;
  let boughtUnits = 0;
  let wallet = o.startWallet ?? profile.startWallet ?? 2000;
  let vehicleAt = "home";
  const diary = [];
  const stops = [];
  const days = [];
  const tot = { fuel: 0, wear: 0, fixed: 0, fares: 0, pass: 0, income: 0, living: 0, minutes: 0, baseMinutes: 0, km: 0, motorKm: 0, stops: 0, fallbacks: 0, homeCharge: 0, units: 0, shortfall: 0 };
  const reserve = living; // fuel may not eat tomorrow's rent and food
  // the transit baseline holds a pass only if transit beats walking on some leg
  const passNeeded = makeLegsWeek(profile).some((lg) => legMinutes(TRANSIT, lg, 0.9) < legMinutes(WALK, lg, 1));
  const legsAll = [];

  for (let d = 0; d < o.days; d++) {
    const dow = d % 7;
    const rainy = rnd() < MODEL.rainShare;
    const rushNoise = 0.92 + rnd() * 0.16;
    const legs = makeLegs(profile, d);
    const row = { day: d, fuel: 0, wear: 0, minutes: 0, saved: 0 };
    for (const lg of legs) {
      const peak = lg.hour < 9.5 || (lg.hour >= 16.5 && lg.hour < 19);
      const rush = (peak ? 0.82 : 1) * rushNoise;
      const walkMin = legMinutes(WALK, lg, 1);
      const trMin = legMinutes(TRANSIT, lg, peak ? 0.9 : 1);
      const baseMin = Math.min(walkMin, trMin);
      let minutes;
      let used = m.id;
      let ev = { day: d, hour: lg.hour, label: lg.label, from: lg.from, to: lg.to, mode: m.id };
      let useVehicle = !!(m.energy !== undefined && !m.walk && !m.transit);
      let fallback = null;
      if (useVehicle) {
        if (rainy && m.wet) {
          useVehicle = false;
          fallback = "rain";
        } else if (vehicleAt !== lg.from) {
          useVehicle = false;
          fallback = "elsewhere";
        }
      }
      let refuel = null;
      let extraMin = 0;
      if (useVehicle && kind && !m.homeOnly) {
        const need = legEnergy(m, lg, rush).units;
        const wantsFuel = tank < MODEL.refuelBelow * cap || tank < need * MODEL.reserveShare;
        if (wantsFuel) {
          const here = profile.places[lg.from];
          const there = profile.places[lg.to];
          const list = kind === "electric" ? (o.network?.chargers ?? []) : (o.network?.stations ?? []);
          const wantUnits = cap - tank;
          const pick = pickStation(list, here, there, kind, lg.hour, cc, o.priceIndex, wantUnits, m.circuity, m, wage, o.fuelMult);
          if (pick && pick.s) {
            const budget = Math.max(0, wallet - reserve);
            const afford = budget / pick.price;
            const buy = Math.min(wantUnits, afford);
            if (buy >= Math.min(MODEL.minFillUnits[kind], wantUnits) && tank + buy >= need * 1.02) {
              const cost = buy * pick.price;
              wallet -= cost;
              tank += buy;
              boughtUnits += buy;
              tot.fuel += cost;
              row.fuel += cost;
              tot.stops++;
              extraMin = pick.mins + MODEL.fuelStopMin[kind];
              refuel = { id: pick.s.id, name: pick.s.name || "station", street: pick.s.street || "", lon: pick.s.lon, lat: pick.s.lat, units: buy, price: pick.price, cost, kind, detourKm: pick.detour };
              stops.push({ ...refuel, day: d });
            } else fallback = "nofuel";
          } else if (tank < need * 1.02) fallback = "nofuel";
        }
        if (!fallback && tank < need * 1.02) fallback = "short";
        if (fallback) useVehicle = false;
      }
      let fare = 0;
      if (useVehicle) {
        const e = legEnergy(m, lg, rush);
        minutes = legMinutes(m, lg, rush) + extraMin;
        tank -= e.units;
        const wear = pr.wearPerKm * e.km;
        wallet -= wear;
        tot.wear += wear;
        row.wear += wear;
        tot.km += e.km;
        tot.motorKm += e.km;
        tot.units += e.units;
        vehicleAt = lg.to;
        ev = { ...ev, minutes, km: e.km, units: e.units, per100: e.per100, refuel };
      } else {
        // walk or transit, whichever is quicker; a transit leg costs a fare
        // unless the avatar holds a pass
        const modeName = m.walk || walkMin <= trMin ? "walk" : "transit";
        used = modeName;
        const msel = modeName === "walk" ? WALK : TRANSIT;
        minutes = modeName === "walk" ? walkMin : trMin;
        const km = lg.straightKm * msel.circuity;
        tot.km += km;
        if (modeName === "transit" && !(m.transit && passNeeded)) {
          fare = fareLeg;
          wallet -= fare;
          tot.fares += fare;
        }
        ev = { ...ev, mode: modeName, minutes, km, fallback, fallbackMode: modeName, fare };
        if (fallback) tot.fallbacks++;
      }
      ev.mode = useVehicle ? m.id : ev.mode;
      ev.text = diaryLine(ev);
      diary.push(ev);
      legsAll.push({ ...lg, mode: ev.mode, minutes });
      tot.minutes += minutes;
      tot.baseMinutes += baseMin;
      row.minutes += minutes;
      row.saved += baseMin - minutes;
    }
    // end of day
    if (dow < 5) {
      const pay = wage * profile.workHours;
      wallet += pay;
      tot.income += pay;
    }
    // overnight: EV tops up at home, everything else is already full
    if (m.energy === "electric" && o.homeCharging && cap) {
      const need = cap - tank;
      const price = homeKwhPrice(cc, o.priceIndex);
      const pay = Math.min(need * price, Math.max(0, wallet));
      const got = pay / price;
      wallet -= pay;
      tank += got;
      tot.homeCharge += pay;
      tot.fuel += pay;
      row.fuel += pay;
    }
    const fixed = pr ? pr.fixedPerDay : 0;
    const pass = m.transit && passNeeded ? passDay : 0;
    const dayCosts = living + fixed + pass;
    wallet -= dayCosts;
    tot.living += living;
    tot.fixed += fixed;
    tot.pass += pass;
    if (wallet < 0) {
      tot.shortfall += -wallet;
      wallet = 0;
    }
    row.wallet = wallet;
    row.tank = tank;
    days.push(row);
  }
  // Fuel accrued over the month: cash paid, corrected for the tank level at the
  // start and the end (valued at the average price paid, or street price).
  const avg = boughtUnits > 0 ? tot.fuel / boughtUnits : kind && kind !== "electric" ? refPrice(kind, cc, o.priceIndex) * o.fuelMult : 0;
  tot.fuelPaid = tot.fuel;
  if (kind && kind !== "electric") tot.fuel = Math.max(0, tot.fuel + (tankStart - tank) * avg);
  const depreciation = pr ? pr.depreciationPerDay * o.days : 0;
  const net = tot.fuel + tot.wear + tot.fixed + tot.fares + tot.pass;
  return { mode: m, priced: pr, days, diary, stops, legs: legsAll, totals: { ...tot, depreciation, running: net, ownership: net + depreciation, endWallet: wallet, savedMinutes: tot.baseMinutes - tot.minutes } };
}

// All vehicles over the same month and weather, against the transit baseline.
// Net benefit values saved minutes at a share of the wage and subtracts the
// extra cost over transit, depreciation included.
export function compareVehicles(profile, opts = {}) {
  const o = { startWallet: 100000, ...opts }; // rich start: isolate the costs from the broke-avatar fallbacks
  const cc = o.cc || "HU";
  const days = o.days || 30;
  const base = simulateMonth(profile, "transit", o);
  const rows = [base, ...VEHICLES.map((v) => simulateMonth(profile, v.id, o)), simulateMonth(profile, "walk", o)].map((r) => {
    const t = r.totals;
    const extraCost = t.ownership - base.totals.ownership;
    const savedHours = (base.totals.minutes - t.minutes) / 60;
    const timeValue = savedHours * profile.wagePerHour * (o.vot ?? MODEL.valueOfTime);
    return {
      id: r.mode.id,
      name: r.mode.name,
      price: r.priced ? r.priced.price : 0,
      daily: t.ownership / days,
      fuelMonth: t.fuel,
      fixedMonth: t.fixed,
      wearMonth: t.wear,
      depMonth: t.depreciation,
      monthly: t.ownership,
      minutesPerDay: t.minutes / days,
      savedMinutesPerDay: (base.totals.minutes - t.minutes) / days,
      extraCost,
      timeValue,
      net: timeValue - extraCost,
      // hourly value of time, as a share of the wage, at which the vehicle breaks even
      breakEvenVot: savedHours > 0 ? extraCost / (savedHours * profile.wagePerHour) : Infinity,
      stops: t.stops,
      costPerKm: t.motorKm ? (t.fuel + t.wear) / t.motorKm : 0,
      sim: r,
    };
  });
  return rows;
}

export function verdict(row, profile) {
  if (row.id === "transit") return "baseline";
  if (row.net >= 0) return "worth it";
  if (row.timeValue > 0 && row.net > -0.5 * row.extraCost) return "close";
  return "not worth it";
}
