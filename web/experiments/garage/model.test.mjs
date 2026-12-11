// Run with: node --test web/experiments/garage/model.test.mjs
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import * as M from "./model.js";
import { PROFILES } from "./profiles.js";

const extract = JSON.parse(readFileSync(new URL("./fuel-extract.json", import.meta.url)));
const network = M.buildNetwork(extract, "HU");
const classic = PROFILES.find((p) => p.id === "classic");
const close = (a, b, tol, msg) => assert.ok(Math.abs(a - b) <= tol, `${msg || ""} ${a} vs ${b}`);

test("coins use the PPP price level ratio", () => {
  close(M.usdToCoins(1.55, "HU"), 1.55 / 0.53, 1e-9);
  close(M.usdToCoins(1.55, "HU", 1.1), (1.55 / 0.53) * 1.1, 1e-9, "price_index scales");
  // fuel is a world-market good: the same litre costs more coins where wages are low
  assert.ok(M.refPrice("petrol", "IN") > M.refPrice("petrol", "DE"));
  assert.ok(M.refPrice("petrol", "HU") > M.refPrice("petrol", "US") * 2);
});

test("catalogue has the eight classes plus muscle, with sane real-world figures", () => {
  assert.equal(M.VEHICLES.length, 8);
  for (const v of M.VEHICLES) {
    assert.ok(v.priceUsd > 0 && v.fixedUsdYear > 0 && v.depreciation > 0 && v.depreciation < 0.3, v.id);
    if (v.energy) assert.ok(v.tank > 0 && v.cityPer100 > 0, v.id);
  }
  const p = (id) => M.vehicle(id);
  assert.ok(p("petrol").cityPer100 > p("hybrid").cityPer100, "hybrid wins in town");
  assert.ok(p("hybrid").hwyPer100 > p("hybrid").cityPer100, "hybrid loses its edge on the road");
  assert.ok(p("ev").hwyPer100 > p("ev").cityPer100, "EV uses more at speed");
  const range = M.priced(p("ev")).rangeKm;
  assert.ok(range > 250 && range < 450, `EV range ${range}`);
  assert.ok(M.priced(p("petrol")).rangeKm > 500);
});

test("consumption: city vs arterial, congestion, speed", () => {
  const car = M.vehicle("petrol");
  const city = M.legEnergy(car, { straightKm: 10, hwyShare: 0 });
  const road = M.legEnergy(car, { straightKm: 10, hwyShare: 1 });
  assert.ok(city.per100 > road.per100);
  const jam = M.legEnergy(car, { straightKm: 10, hwyShare: 0 }, 0.6);
  assert.ok(jam.per100 > city.per100, "stop and go costs more");
  const fast = M.legEnergy({ ...car, hwyKmh: 130 }, { straightKm: 10, hwyShare: 1 });
  assert.ok(fast.per100 > road.per100 * 1.3, "130 km/h costs much more than 70");
  assert.equal(M.legEnergy(M.vehicle("bike"), { straightKm: 5 }).units, 0);
});

test("consumption: slope adds fuel uphill, EV and hybrid recover part downhill", () => {
  const flat = { straightKm: 8, hwyShare: 0.2, ascent: 0, descent: 0 };
  const up = { ...flat, ascent: 150, descent: 0 };
  const down = { ...flat, ascent: 0, descent: 150 };
  for (const id of ["petrol", "diesel", "hybrid", "ev"]) {
    const v = M.vehicle(id);
    assert.ok(M.legEnergy(v, up).units > M.legEnergy(v, flat).units, `${id} climbs`);
  }
  assert.equal(M.legEnergy(M.vehicle("petrol"), down).units, M.legEnergy(M.vehicle("petrol"), flat).units, "no regen on a petrol car");
  assert.ok(M.legEnergy(M.vehicle("ev"), down).units < M.legEnergy(M.vehicle("ev"), flat).units);
  // round trip on a hill still costs extra for everyone
  const rt = (v) => M.legEnergy(v, { ...flat, ascent: 150, descent: 150 }).units - M.legEnergy(v, flat).units;
  for (const id of ["petrol", "hybrid", "ev"]) assert.ok(rt(M.vehicle(id)) > 0, id);
  // 150 m of climb in a 1,250 kg petrol car is about 0.2 to 0.3 litres
  const extra = M.legEnergy(M.vehicle("petrol"), up).units - M.legEnergy(M.vehicle("petrol"), flat).units;
  assert.ok(extra > 0.15 && extra < 0.45, `climb litres ${extra}`);
});

test("time: motor vehicles beat walking and transit on a long trip, lose on a short one", () => {
  const long = { straightKm: 10, hwyShare: 0.35, ascent: 30, descent: 30 };
  const short = { straightKm: 0.8, hwyShare: 0, ascent: 0, descent: 0 };
  const t = (m, l, r = 1) => M.legMinutes(m, l, r);
  assert.ok(t(M.vehicle("petrol"), long) < t(M.TRANSIT, long));
  assert.ok(t(M.TRANSIT, long) < t(M.WALK, long));
  assert.ok(t(M.vehicle("scooter"), long) < t(M.vehicle("petrol"), long), "a scooter filters through traffic");
  assert.ok(t(M.WALK, short) < t(M.TRANSIT, short), "short trips are faster on foot than waiting for a tram");
  assert.ok(t(M.vehicle("petrol"), long, 0.8) > t(M.vehicle("petrol"), long, 1), "rush hour is slower");
  const hilly = { ...long, ascent: 250 };
  assert.ok(t(M.vehicle("bike"), hilly) > t(M.vehicle("bike"), long) * 1.1, "hills slow a bike");
  assert.ok(t(M.vehicle("ebike"), hilly) < t(M.vehicle("bike"), hilly), "an e-bike flattens them");
});

test("a month: the tank drops, the avatar refuels automatically at a real station and pays its price", () => {
  const r = M.simulateMonth(classic, "petrol", { network, seed: 5 });
  assert.ok(r.stops.length >= 1, "at least one fuel stop in a month");
  const s = r.stops[0];
  const station = network.stations.find((x) => x.id === s.id);
  assert.ok(station, "stop is at a station from the extract");
  close(s.price, M.stationPrice(station, "petrol", "HU"), 1e-9, "paid the station's own price");
  assert.ok(s.detourKm <= M.MODEL.maxDetourKm);
  assert.ok(Math.abs(s.cost - s.units * s.price) < 1e-6);
  assert.ok(r.diary.some((d) => /filled up at the .+ for [\d,]+ coins/.test(d.text)), "diary mentions the stop");
  assert.ok(r.totals.fuel > 0 && r.totals.km > 400);
  // tank never negative, never above capacity
  for (const d of r.days) assert.ok(d.tank >= -1e-9 && d.tank <= 40 + 1e-9);
});

test("no money: no refuelling, the avatar walks or rides transit and the diary says so", () => {
  const broke = { ...classic, wagePerHour: 7, rentDay: 45, foodDay: 18 }; // earns about 40 a day, spends 63
  const r = M.simulateMonth(broke, "petrol", { network, seed: 5, startWallet: 5 });
  const fb = r.diary.filter((d) => d.fallback);
  assert.ok(fb.length > 0, "some legs fell back");
  assert.ok(fb.every((d) => d.mode === "transit" || d.mode === "walk"));
  assert.ok(fb.some((d) => /couldn't afford fuel/.test(d.text)), fb.map((d) => d.text).join("|"));
  assert.ok(r.totals.fallbacks > 0);
  // nobody is stranded: every leg got a duration
  assert.ok(r.diary.every((d) => d.minutes > 0));
  // rich avatar has no fallbacks from fuel
  const rich = M.simulateMonth(classic, "petrol", { network, seed: 5, startWallet: 50000 });
  assert.ok(!rich.diary.some((d) => d.fallback === "nofuel"));
});

test("EV: charges at home overnight at the home tariff; without a home charger it uses public points", () => {
  const home = M.simulateMonth(classic, "ev", { network, homeCharging: true });
  assert.ok(home.totals.homeCharge > 0 && home.stops.length === 0);
  const pub = M.simulateMonth(classic, "ev", { network, homeCharging: false });
  assert.ok(pub.stops.length >= 1 && pub.stops.every((s) => s.kind === "electric"));
  assert.ok(pub.totals.fuel > home.totals.fuel * 1.5, "public charging costs much more");
});

test("rain keeps two-wheelers at home but not cars", () => {
  const hist = (id) => M.simulateMonth(classic, id, { network, seed: 11, startWallet: 50000 }).diary.filter((d) => d.fallback === "rain").length;
  assert.ok(hist("scooter") > 0 && hist("bike") > 0);
  assert.equal(hist("petrol"), 0);
});

test("money and time comparisons across vehicles", () => {
  const rows = M.compareVehicles(classic, { network });
  const by = Object.fromEntries(rows.map((r) => [r.id, r]));
  assert.ok(by.petrol.price > by.scooter.price * 4);
  assert.ok(by.ev.fuelMonth < by.petrol.fuelMonth / 3, "home charging is far cheaper than petrol");
  assert.ok(by.hybrid.fuelMonth < by.petrol.fuelMonth);
  assert.equal(by.bike.fuelMonth, 0);
  assert.ok(by.petrol.savedMinutesPerDay > 20, "a car saves time on a 10 km commute");
  assert.ok(by.petrol.breakEvenVot > by.scooter.breakEvenVot);
  // ownership cost per day for a car is a large share of a clerk's day, not a rounding error
  const net = classic.wagePerHour * classic.workHours * (5 / 7) - classic.rentDay - classic.foodDay;
  assert.ok(by.petrol.daily / net > 0.3);
  assert.equal(M.verdict(by.transit, classic), "baseline");
});

test("same seed, same month; different seed, different weather", () => {
  const a = M.simulateMonth(classic, "petrol", { network, seed: 9 });
  const b = M.simulateMonth(classic, "petrol", { network, seed: 9 });
  assert.deepEqual(a.totals, b.totals);
  const c = M.simulateMonth(classic, "petrol", { network, seed: 10 });
  assert.notDeepEqual(a.days.map((d) => d.minutes), c.days.map((d) => d.minutes));
});

test("diary lines read like the game's diary", () => {
  const line = M.diaryLine({ mode: "petrol", label: "work", minutes: 14.2, refuel: { name: "Shell", street: "Váci út", cost: 2300, kind: "petrol" } });
  assert.equal(line, "Drove to work in 14 min, filled up at the Shell on Váci út for 2,300 coins");
  assert.equal(M.diaryLine({ mode: "petrol", label: "home", minutes: 30 }), "Drove home in 30 min");
  assert.match(M.diaryLine({ mode: "transit", label: "work", minutes: 41, fallback: "nofuel", fallbackMode: "transit", fare: 2.4 }), /Took the tram to work in 41 min \(couldn't afford fuel, fare 2\.4 coins\)/);
});

test("stations: traffic classes, conservation, competition", () => {
  assert.ok(network.stations.length > 150);
  const exp = M.expectedCustomers(network.stations);
  const total = [...exp.values()].reduce((a, b) => a + b, 0);
  const pools = network.stations.reduce((a, s) => a + s.aadt * M.MODEL.pStop * (1 - M.MODEL.evShare), 0);
  assert.ok(total < pools && total > pools * 0.5, "customers never exceed the traffic pool");
  const mean = total / network.stations.length;
  assert.ok(mean > 60 && mean < 160, `mean customers per day ${mean}`);
  const avgBy = (road) => {
    const xs = network.stations.filter((s) => s.road === road).map((s) => exp.get(s.id));
    return xs.reduce((a, b) => a + b, 0) / xs.length;
  };
  assert.ok(avgBy("primary") > avgBy("secondary") && avgBy("secondary") > avgBy("minor"));
  // litres per station per year is about the real national average of 2 to 3 million litres
  const ml = (mean * M.MODEL.fillUnits * 365) / 1e6;
  assert.ok(ml > 1.2 && ml < 3.5, `${ml} ML/yr`);
});

test("stations: a higher price loses customers, a cheaper rival takes them, cost is the floor", () => {
  const cluster = network.stations.map((s) => ({ s, n: network.stations.filter((t) => t.id !== s.id && M.distKm(s, t) < 0.4).length })).sort((a, b) => b.n - a.n)[0].s;
  const at = (price, extra = {}) => M.simulateStation(network, cluster.id, { price, days: 28, seed: 2, ...extra });
  assert.ok(at(1.0).lambda > at(1.1).lambda);
  assert.ok(at(1.0).lambda > at(1.14).lambda);
  // clamp to the band
  assert.equal(at(0.5).mult, M.MODEL.priceBand[0]);
  assert.equal(at(5).mult, M.MODEL.priceBand[1]);
  // below wholesale-plus-nothing the margin is non-positive
  assert.ok(at(M.MODEL.wholesaleMult).totals.margin <= 1e-6);
  // a rival that undercuts by 4 % takes customers
  const rival = network.stations.find((t) => t.id !== cluster.id && M.distKm(cluster, t) < 0.4);
  const cheap = M.buildNetwork(extract, "HU", { [rival.id]: { mult: 0.95 } });
  const before = M.expectedCustomers(M.buildNetwork(extract, "HU", { [cluster.id]: { mult: 1.0 }, [rival.id]: { mult: 1.0 } }).stations).get(cluster.id);
  const after = M.expectedCustomers(M.buildNetwork(extract, "HU", { [cluster.id]: { mult: 1.0 }, [rival.id]: { mult: 0.95 } }).stations).get(cluster.id);
  assert.ok(after < before * 0.9, `${after} vs ${before}`);
  assert.ok(cheap.stations.length === network.stations.length);
});

test("stations: profit has an interior optimum, busy roads beat quiet ones, the plot is what hurts", () => {
  const prim = network.stations.find((s) => s.road === "primary" && M.distKm(s, { lat: 47.5, lon: 19.05 }) < 8);
  const curve = M.priceCurve(network, prim.id);
  const best = curve.reduce((a, b) => (b.operating > a.operating ? b : a));
  assert.ok(best.price > curve[0].price && best.price < curve.at(-1).price, `optimum at ${best.price}`);
  const quiet = network.stations.find((s) => s.road === "minor");
  const q = M.simulateStation(network, quiet.id, { price: 1.0 });
  const b = M.simulateStation(network, prim.id, { price: 1.0 });
  assert.ok(b.totals.profit > q.totals.profit);
  assert.ok(q.totals.profit < 0, "a quiet-street station does not cover its plot");
  close(b.costs.plotValue, 3644.95 * 600 * 1.4, 4000, "plot value follows economy.yaml");
});
