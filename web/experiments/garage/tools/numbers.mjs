// Prints the tables quoted in README.md.   node web/experiments/garage/tools/numbers.mjs
import { readFileSync } from "node:fs";
import * as M from "../model.js";
import { PROFILES } from "../profiles.js";
const ex = JSON.parse(readFileSync(new URL("../fuel-extract.json", import.meta.url)));
const net = M.buildNetwork(ex, "HU");
const f = (n, d = 0) => M.fmt(n, d);

console.log("## Catalogue priced in Hungary (coins)");
for (const v of M.VEHICLES) {
  const p = M.priced(v);
  const e = M.legEnergy(v, { straightKm: 10, hwyShare: 0.3 });
  console.log(`${v.name} | price ${f(p.price)} | per100 km mixed ${f(e.per100, 1)} | fixed/day ${f(p.fixedPerDay, 2)} | dep/day ${f(p.depreciationPerDay, 2)} | wear/km ${f(p.wearPerKm, 3)} | range ${f(p.rangeKm)} km | resale 3y ${f(p.resale(3))}`);
}
console.log("\n## Street prices in coins per litre / kWh");
for (const [k, c] of Object.entries(M.COUNTRIES)) console.log(`${k} petrol ${f(M.refPrice("petrol", k), 2)} diesel ${f(M.refPrice("diesel", k), 2)} public kWh ${f(M.refPrice("electric", k), 2)} home kWh ${f(M.homeKwhPrice(k), 2)}`);

for (const p of PROFILES) {
  const netDay = p.wagePerHour * p.workHours * (5 / 7) - p.rentDay - p.foodDay;
  console.log(`\n## ${p.name}  (net pay after rent and food ${f(netDay, 1)}/day)`);
  for (const r of M.compareVehicles(p, { network: net })) {
    if (r.id === "walk") continue;
    console.log(`${r.name} | price ${f(r.price)} | fuel/mo ${f(r.fuelMonth)} | cost/day ${f(r.daily, 1)} (${f((r.daily / netDay) * 100)}% of net pay) | min/day ${f(r.minutesPerDay)} | saved ${f(r.savedMinutesPerDay)} | stops ${r.stops} | net ${f(r.net)} | breakEvenVOT ${isFinite(r.breakEvenVot) ? f(r.breakEvenVot * 100) + "%" : "never"} | ${M.verdict(r, p)}`);
  }
}
const classic = PROFILES[1];
console.log("\n## Classic commute, extra scenarios");
const cmp = (o) => Object.fromEntries(M.compareVehicles(classic, { network: net, ...o }).map((r) => [r.id, r]));
const base = cmp({}), x2 = cmp({ fuelMult: 2 }), pub = cmp({ homeCharging: false });
for (const id of ["scooter", "petrol", "hybrid", "ev"]) console.log(`${id}: fuel/mo ${f(base[id].fuelMonth)} -> x2 fuel price ${f(x2[id].fuelMonth)}; cost/day ${f(base[id].daily, 1)} -> ${f(x2[id].daily, 1)}`);
console.log(`EV public charging only: fuel/mo ${f(pub.ev.fuelMonth)} cost/day ${f(pub.ev.daily, 1)} (home ${f(base.ev.fuelMonth)})`);
const first = M.simulateMonth(classic, "petrol", { network: net });
const t = first.totals;
console.log(`petrol month: fuel ${f(t.fuel)}, wear ${f(t.wear)}, fixed ${f(t.fixed)}, depreciation ${f(t.depreciation)}, income ${f(t.income)}, stops ${t.stops}, ${f(t.km)} km, avg fill ${f(first.stops.reduce((a, s) => a + s.cost, 0) / Math.max(1, first.stops.length))} coins`);
console.log("share of wages:", f(((t.fuel + t.wear + t.fixed + t.depreciation) / t.income) * 100) + "%", "| fuel alone", f((t.fuel / t.income) * 100) + "%");
const tight = { ...classic, wagePerHour: 7, rentDay: 45, foodDay: 18 };
for (const seed of [1, 2, 3]) {
  const r = M.simulateMonth(tight, "petrol", { network: net, seed, startWallet: 150 });
  console.log(`tight budget seed ${seed}: fallbacks ${r.totals.fallbacks}, nofuel ${r.diary.filter((d) => d.fallback === "nofuel").length}, end wallet ${f(r.totals.endWallet)}`);
}
const ex1 = M.simulateMonth(tight, "petrol", { network: net, seed: 1, startWallet: 150 }).diary.find((d) => d.fallback);
if (ex1) console.log("example:", ex1.text);

console.log("\n## Stations");
const exp = M.expectedCustomers(net.stations);
for (const road of ["motorway", "primary", "secondary", "tertiary", "minor", "service"]) {
  const l = net.stations.filter((s) => s.road === road);
  const rs = l.map((s) => M.simulateStation(net, s.id, { price: 1.0, days: 28, seed: 1 }));
  const avg = (k) => rs.reduce((a, r) => a + r.totals[k], 0) / rs.length;
  const cur = l.map((s) => M.priceCurve(net, s.id));
  const bestP = cur.map((c) => c.reduce((a, b) => (b.operating > a.operating ? b : a)).price);
  console.log(`${road}: n ${l.length} | customers/day ${f(avg("customers") / 28)} | operating/mo ${f(avg("operating"))} | after plot ${f(avg("profit"))} | share profitable after plot ${f((rs.filter((r) => r.totals.profit > 0).length / rs.length) * 100)}% | best price avg ${f((bestP.reduce((a, b) => a + b, 0) / bestP.length) * 100, 1)}%`);
}
const all = net.stations.map((s) => M.simulateStation(net, s.id, { price: 1.0, days: 28, seed: 1 }));
const tot = (k) => all.reduce((a, r) => a + r.totals[k], 0);
console.log(`all ${net.stations.length} stations at street price, 28 days: customers/day ${f(tot("customers") / 28)}, litres/day ${f(tot("litres") / 28)}, revenue/day ${f(tot("revenue") / 28)}, wholesale burned/day ${f(tot("cogs") / 28)}, margin created/day ${f(tot("margin") / 28)}, shop ${f(tot("shop") / 28)}, tax ${f(tot("tax") / 28)}`);
const loss = all.filter((r) => r.totals.operating < 0).length;
console.log(`stations with negative operating profit: ${loss} of ${all.length}`);
const tax8 = net.stations.slice(0, 40).map((s) => M.simulateStation(net, s.id, { price: 1.0, days: 28, seed: 1, salesTaxOnMargin: 0, salesTaxOnRevenue: 0.08 }));
console.log(`8% sales tax on revenue instead: median operating/mo ${f(tax8.map((r) => r.totals.operating).sort((a, b) => a - b)[20])} (margin only: ${f(net.stations.slice(0, 40).map((s) => M.simulateStation(net, s.id, { price: 1.0, days: 28, seed: 1 }).totals.operating).sort((a, b) => a - b)[20])})`);
// busiest primary station in the centre, with its closest rivals
const centre = net.stations.filter((s) => s.road === "primary" && Math.abs(s.lat - 47.5) < 0.05 && Math.abs(s.lon - 19.06) < 0.08).sort((a, b) => exp.get(b.id) - exp.get(a.id))[0];
const rr = M.simulateStation(net, centre.id, { price: 1.0 });
console.log(`example: ${centre.name} ${centre.street}: ${f(rr.lambda)} customers/day, ${rr.competitors.length} rivals within 700 m; month operating ${f(rr.totals.operating)}, after plot ${f(rr.totals.profit)}; plot ${f(rr.costs.plotValue)}; pump ${f(rr.pump, 2)} cost ${f(rr.wholesale, 2)}`);
for (const mult of [0.97, 1.0, 1.04, 1.08, 1.12]) {
  const r = M.simulateStation(net, centre.id, { price: mult, days: 28, seed: 1 });
  console.log(`  price ${f(mult * 100)}%: customers ${f(r.lambda)}/day, operating/mo ${f(r.totals.operating)}`);
}
const rival = rr.competitors[0];
if (rival) {
  const at = (m) => M.expectedCustomers(M.buildNetwork(ex, "HU", { [centre.id]: { mult: 1.0 }, [rival.id]: { mult: m } }).stations).get(centre.id);
  console.log(`  rival ${rival.name} ${f(rival.km * 1000)} m away: at 100% ${f(at(1.0))} customers/day, at 95% ${f(at(0.95))}, at 105% ${f(at(1.05))} (you at 100%)`);
}
console.log("\n## Coin flows (Classic commute, petrol car, one month)");
console.log(`avatar spends: fuel ${f(t.fuel)} + wear ${f(t.wear)} + fixed ${f(t.fixed)} + depreciation ${f(t.depreciation)} = ${f(t.fuel + t.wear + t.fixed + t.depreciation)}; wages ${f(t.income)}`);
const pg = M.simulateStation(net, centre.id, { price: 1.0, days: 28, seed: 1 }).totals;
console.log(`fuel sold at NPC station: all ${f(t.fuel)} destroyed. At a player station: wholesale share ${f(t.fuel * M.MODEL.wholesaleMult)} destroyed, margin ${f(t.fuel * (1 - M.MODEL.wholesaleMult))} moves to the owner`);
console.log(`player station, NPC drivers (28 days): ${f(pg.revenue)} revenue created, ${f(pg.cogs)} burned, net created ${f(pg.revenue - pg.cogs)} before staff ${f(pg.staff)} (staff wages are paid to NPC staff or avatars)`);
