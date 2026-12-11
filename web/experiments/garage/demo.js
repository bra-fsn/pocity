// Demo page for the garage experiment. All numbers come from model.js.
import * as M from "./model.js";
import { PROFILES } from "./profiles.js";

const $ = (id) => document.getElementById(id);
const fmt = M.fmt;
const COS = Math.cos((47.5 * Math.PI) / 180);

let extract = null;
let network = null;
let roadPaths = null;
const state = { profile: PROFILES[1].id, vehicle: "petrol", station: null, terrain: "built-in elevations" };

const css = (name) => getComputedStyle(document.documentElement).getPropertyValue(name).trim();

// ------------------------------------------------------------------ terrain

// Elevation from the game's own terrain tiles (Terrarium PNG, z14), read-only.
const tileImg = new Map();
async function elevAt(lon, lat, source) {
  const n = 2 ** 14;
  const fx = ((lon + 180) / 360) * n;
  const r = (lat * Math.PI) / 180;
  const fy = ((1 - Math.log(Math.tan(r) + 1 / Math.cos(r)) / Math.PI) / 2) * n;
  const x = Math.floor(fx);
  const y = Math.floor(fy);
  const key = `${x}/${y}`;
  if (!tileImg.has(key)) {
    tileImg.set(
      key,
      (async () => {
        const bytes = await source.getTerrainTile(14, x, y);
        const bmp = await createImageBitmap(new Blob([bytes]));
        const c = document.createElement("canvas");
        c.width = bmp.width;
        c.height = bmp.height;
        const g = c.getContext("2d", { willReadFrequently: true });
        g.drawImage(bmp, 0, 0);
        return g.getImageData(0, 0, c.width, c.height);
      })(),
    );
  }
  const img = await tileImg.get(key);
  const px = Math.min(img.width - 1, Math.floor((fx - x) * img.width));
  const py = Math.min(img.height - 1, Math.floor((fy - y) * img.height));
  const i = (py * img.width + px) * 4;
  return img.data[i] * 256 + img.data[i + 1] + img.data[i + 2] / 256 - 32768;
}

async function loadTerrain() {
  try {
    const source = await import("/js/city/source.js");
    let ok = 0;
    for (const p of PROFILES)
      for (const pl of Object.values(p.places)) {
        const e = await elevAt(pl.lon, pl.lat, source);
        if (Number.isFinite(e) && e > -50 && e < 900) {
          pl.elev = Math.round(e);
          ok++;
        }
      }
    if (ok) state.terrain = "elevations read from the game's terrain tiles";
  } catch (err) {
    console.info("garage: terrain tiles unavailable, using built-in elevations", err && err.message);
  }
}

// -------------------------------------------------------------- svg helpers

function lineChart({ w = 560, h = 220, series, xTicks, yLabel, marks = [], yMin = null }) {
  const m = { l: 46, r: 10, t: 10, b: 24 };
  const all = series.flatMap((s) => s.pts.map((p) => p[1]));
  let lo = yMin ?? Math.min(...all);
  let hi = Math.max(...all);
  if (hi - lo < 1) hi = lo + 1;
  const pad = (hi - lo) * 0.06;
  hi += pad;
  if (yMin === null) lo -= pad;
  const xs = series.flatMap((s) => s.pts.map((p) => p[0]));
  const x0 = Math.min(...xs);
  const x1 = Math.max(...xs);
  const X = (x) => m.l + ((x - x0) / (x1 - x0 || 1)) * (w - m.l - m.r);
  const Y = (y) => h - m.b - ((y - lo) / (hi - lo)) * (h - m.t - m.b);
  let s = `<svg viewBox="0 0 ${w} ${h}" role="img" aria-label="${yLabel}">`;
  for (let i = 0; i <= 4; i++) {
    const v = lo + ((hi - lo) * i) / 4;
    s += `<line x1="${m.l}" x2="${w - m.r}" y1="${Y(v)}" y2="${Y(v)}" stroke="${css("--line")}"/><text x="${m.l - 6}" y="${Y(v) + 4}" text-anchor="end">${fmt(v)}</text>`;
  }
  for (const t of xTicks) s += `<text x="${X(t.x)}" y="${h - 6}" text-anchor="middle">${t.label}</text>`;
  for (const sr of series) {
    const d = sr.pts.map((p, i) => `${i ? "L" : "M"}${X(p[0]).toFixed(1)},${Y(p[1]).toFixed(1)}`).join("");
    s += `<path d="${d}" fill="none" stroke="${sr.color}" stroke-width="${sr.width || 2}" ${sr.dash ? `stroke-dasharray="${sr.dash}"` : ""}/>`;
  }
  for (const mk of marks) {
    const y = mk.y !== undefined ? Y(mk.y) : h - m.b;
    s += `<circle cx="${X(mk.x)}" cy="${y}" r="${mk.r || 4}" fill="${mk.color}"><title>${mk.title || ""}</title></circle>`;
  }
  return s + "</svg>";
}

function barChart({ w = 560, h = 150, bars, line, color }) {
  const m = { l: 46, r: 10, t: 8, b: 20 };
  const hi = Math.max(...bars, 1);
  const bw = (w - m.l - m.r) / bars.length;
  let s = `<svg viewBox="0 0 ${w} ${h}" role="img" aria-label="daily customers">`;
  s += `<text x="${m.l - 6}" y="${m.t + 8}" text-anchor="end">${fmt(hi)}</text><text x="${m.l - 6}" y="${h - m.b}" text-anchor="end">0</text>`;
  bars.forEach((b, i) => {
    const bh = (b / hi) * (h - m.t - m.b);
    s += `<rect x="${m.l + i * bw + 1}" y="${h - m.b - bh}" width="${bw - 2}" height="${bh}" fill="${color}" opacity="0.8"><title>day ${i + 1}: ${fmt(b)}</title></rect>`;
  });
  if (line) {
    const lo = Math.min(...line, 0);
    const top = Math.max(...line, 1);
    const Y = (v) => h - m.b - ((v - lo) / (top - lo || 1)) * (h - m.t - m.b);
    s += `<path d="${line.map((v, i) => `${i ? "L" : "M"}${(m.l + i * bw + bw / 2).toFixed(1)},${Y(v).toFixed(1)}`).join("")}" fill="none" stroke="${css("--warn")}" stroke-width="2"/>`;
    s += `<text x="${w - m.r}" y="${m.t + 8}" text-anchor="end" fill="${css("--warn")}" style="fill:${css("--warn")}">profit/day ${fmt(lo)} to ${fmt(top)}</text>`;
  }
  return s + "</svg>";
}

// Planar coordinates for the map: x = lon * cos(lat), y = -lat, in degrees.
const px = (lon) => lon * COS;
const py = (lat) => -lat;

function buildRoadPaths() {
  roadPaths = {};
  for (const [cls, lines] of Object.entries(extract.roads)) {
    roadPaths[cls] = lines.map((l) => l.map(([lo, la], i) => `${i ? "L" : "M"}${(px(lo / 1e4)).toFixed(5)},${(py(la / 1e4)).toFixed(5)}`).join("")).join("");
  }
}

function mapSvg({ bbox, width = 560, layers }) {
  const [w0, s0, e0, n0] = bbox;
  const vx = px(w0);
  const vy = py(n0);
  const vw = px(e0) - px(w0);
  const vh = n0 - s0;
  const h = Math.round(width * (vh / vw));
  const k = vw / width; // degrees per pixel
  const stroke = (px_) => (px_ * k).toFixed(6);
  let s = `<svg viewBox="${vx} ${vy} ${vw} ${vh}" width="${width}" height="${h}" role="img" aria-label="map">`;
  s += `<path d="${roadPaths.secondary || ""}" fill="none"/>`;
  s += `<path d="${roadPaths.primary}" fill="none" stroke="${css("--road")}" stroke-width="${stroke(1.2)}"/>`;
  s += `<path d="${roadPaths.trunk}" fill="none" stroke="${css("--road2")}" stroke-width="${stroke(1.8)}"/>`;
  s += `<path d="${roadPaths.motorway}" fill="none" stroke="${css("--road2")}" stroke-width="${stroke(2.4)}"/>`;
  return s + layers(k) + "</svg>";
}

// ------------------------------------------------------------- commute page

function currentProfile() {
  const p = PROFILES.find((x) => x.id === state.profile);
  return { ...p, startWallet: Number($("wallet").value) };
}

function opts() {
  return {
    network,
    seed: Number($("seed").value) || 3,
    fuelMult: Number($("fuelMult").value) / 100,
    homeCharging: $("home").checked,
    startWallet: Number($("wallet").value),
  };
}

function renderCommute() {
  const p = currentProfile();
  const o = opts();
  const vot = Number($("vot").value) / 100;
  $("fuelMultOut").textContent = `${$("fuelMult").value} %`;
  $("votOut").textContent = `${$("vot").value} % of wage`;
  const sim = M.simulateMonth(p, state.vehicle, o);
  const base = M.simulateMonth(p, "transit", o);
  const t = sim.totals;
  const v = sim.mode;
  const days = 30;
  const falls = sim.diary.filter((d) => d.fallback);
  $("kpis").innerHTML = [
    ["Upfront price", v.priceUsd ? `${fmt(sim.priced.price)} coins` : "free", v.priceUsd ? `${fmt(sim.priced.price / (p.wagePerHour * p.workHours * (5 / 7) - p.rentDay - p.foodDay))} days of net pay` : ""],
    ["Fuel and charging", `${fmt(t.fuel)} coins`, `${t.stops} stop${t.stops === 1 ? "" : "s"}${t.homeCharge ? " + home charging" : ""}`],
    ["Cost of owning", `${fmt(t.ownership / days, 1)} coins/day`, `fuel ${fmt(t.fuel / days, 1)}, wear ${fmt(t.wear / days, 1)}, fixed ${fmt(t.fixed / days, 1)}, depreciation ${fmt(t.depreciation / days, 1)}`],
    ["Time on the road", `${fmt(t.minutes / days)} min/day`, `transit: ${fmt(base.totals.minutes / days)} min`],
    ["Time saved", `${fmt((base.totals.minutes - t.minutes) / days)} min/day`, `${fmt((base.totals.minutes - t.minutes) / 60)} h this month`],
    ["Wallet on day 30", `${fmt(t.endWallet)}`, `transit: ${fmt(base.totals.endWallet)}`],
    ["Days without the vehicle", `${falls.length}`, falls.length ? "rain, empty wallet or left at the other end" : "none"],
  ]
    .map(([a, b, c]) => `<div class="kpi"><span>${a}</span><b>${b}</b><span>${c}</span></div>`)
    .join("");

  // wallet curve
  const pts = [[0, o.startWallet], ...sim.days.map((d, i) => [i + 1, d.wallet])];
  const bpts = [[0, o.startWallet], ...base.days.map((d, i) => [i + 1, d.wallet])];
  const marks = [];
  for (const s of sim.stops) marks.push({ x: s.day + 1, y: sim.days[s.day].wallet, color: css("--warn"), title: `day ${s.day + 1}: ${fmt(s.cost)} coins at ${s.name}`, r: 5 });
  for (const d of falls) marks.push({ x: d.day + 1, y: sim.days[d.day].wallet, color: css("--bad"), title: d.text, r: 4 });
  $("wallet-chart").innerHTML = lineChart({
    series: [
      { pts: bpts, color: css("--muted"), dash: "4 3", width: 1.5 },
      { pts, color: css("--accent") },
    ],
    xTicks: [0, 5, 10, 15, 20, 25, 30].map((x) => ({ x, label: x })),
    yLabel: "wallet in coins",
    marks,
  });
  $("wallet-legend").innerHTML = `<span><i style="background:${css("--accent")}"></i>${v.name}</span><span><i style="background:${css("--muted")}"></i>transit baseline</span><span><i style="background:${css("--warn")}"></i>fuel stop</span><span><i style="background:${css("--bad")}"></i>left the vehicle at home</span>`;

  // map
  const pl = Object.values(p.places);
  const lons = pl.map((a) => a.lon);
  const lats = pl.map((a) => a.lat);
  const padLon = (Math.max(...lons) - Math.min(...lons)) * 0.3 + 0.01;
  const padLat = (Math.max(...lats) - Math.min(...lats)) * 0.3 + 0.008;
  let bbox = [Math.min(...lons) - padLon, Math.min(...lats) - padLat, Math.max(...lons) + padLon, Math.max(...lats) + padLat];
  // keep a roughly 4:3 box
  const cx = (bbox[0] + bbox[2]) / 2;
  const cy = (bbox[1] + bbox[3]) / 2;
  let hw = (bbox[2] - bbox[0]) / 2;
  let hh = (bbox[3] - bbox[1]) / 2;
  if ((hw * COS) / hh < 1.25) hw = (hh * 1.25) / COS;
  else hh = (hw * COS) / 1.25;
  bbox = [cx - hw, cy - hh, cx + hw, cy + hh];
  const used = new Set(sim.stops.map((s) => s.id));
  const usedList = sim.stops;
  $("map").innerHTML = mapSvg({
    bbox,
    layers: (k) => {
      let s = "";
      const legs = [["home", "work"], ["work", "shop"], ["home", "leisure"]];
      for (const [a, b] of legs) if (p.places[a] && p.places[b]) s += `<line x1="${px(p.places[a].lon)}" y1="${py(p.places[a].lat)}" x2="${px(p.places[b].lon)}" y2="${py(p.places[b].lat)}" stroke="${css("--accent")}" stroke-width="${(1.6 * k).toFixed(6)}" stroke-dasharray="${(5 * k).toFixed(5)} ${(4 * k).toFixed(5)}" opacity=".7"/>`;
      for (const st of network.stations) {
        if (st.lon < bbox[0] || st.lon > bbox[2] || st.lat < bbox[1] || st.lat > bbox[3]) continue;
        s += `<circle cx="${px(st.lon)}" cy="${py(st.lat)}" r="${(used.has(st.id) ? 6 : 2.6) * k}" fill="${used.has(st.id) ? css("--warn") : css("--muted")}" opacity="${used.has(st.id) ? 1 : 0.55}"><title>${st.name} ${st.street || ""}</title></circle>`;
      }
      for (const [name, a] of Object.entries(p.places)) {
        s += `<rect x="${px(a.lon) - 5 * k}" y="${py(a.lat) - 5 * k}" width="${10 * k}" height="${10 * k}" fill="${css("--accent")}" stroke="#fff" stroke-width="${k}"/><text x="${px(a.lon) + 8 * k}" y="${py(a.lat) + 4 * k}" style="font-size:${11 * k}px;fill:${css("--ink")}">${name} (${a.name}, ${a.elev} m)</text>`;
      }
      return s;
    },
  });
  $("map-legend").innerHTML = `<span><i style="background:${css("--warn")}"></i>used this month${usedList.length ? ": " + [...new Set(usedList.map((s) => s.name + (s.street ? " on " + s.street : "")))].join(", ") : ""}</span><span><i style="background:${css("--muted")}"></i>petrol station (OpenStreetMap)</span><span>${state.terrain}</span>`;

  // comparison
  const rows = M.compareVehicles(p, { ...o, startWallet: 100000, vot });
  $("compare").innerHTML = `<table><thead><tr><th>Option</th><th>Price</th><th>Fuel/mo</th><th>Wear+fixed/mo</th><th>Depreciation/mo</th><th>Cost/day</th><th>Min/day</th><th>Saved min/day</th><th>Net benefit/mo</th><th>Break-even time value</th><th></th></tr></thead><tbody>${rows
    .filter((r) => r.id !== "walk")
    .map((r) => {
      const vd = M.verdict(r, p);
      const cls = vd === "worth it" ? "good" : vd === "close" ? "close" : vd === "baseline" ? "base" : "bad";
      const be = r.id === "transit" ? "" : Number.isFinite(r.breakEvenVot) && r.breakEvenVot > 0 ? `${fmt(r.breakEvenVot * 100)} % of wage` : r.breakEvenVot <= 0 ? "always" : "never";
      return `<tr data-id="${r.id}" class="${r.id === state.vehicle ? "sel" : ""}"><td>${r.name}</td><td>${r.price ? fmt(r.price) : "pass"}</td><td>${fmt(r.fuelMonth)}</td><td>${fmt(r.wearMonth + r.fixedMonth)}</td><td>${fmt(r.depMonth)}</td><td>${fmt(r.daily, 1)}</td><td>${fmt(r.minutesPerDay)}</td><td>${fmt(r.savedMinutesPerDay)}</td><td>${r.id === "transit" ? "" : fmt(r.net)}</td><td>${be}</td><td><span class="tag ${cls}">${vd}</span></td></tr>`;
    })
    .join("")}</tbody></table>`;
  for (const tr of $("compare").querySelectorAll("tr[data-id]")) {
    tr.onclick = () => {
      if (tr.dataset.id === "transit") return;
      state.vehicle = tr.dataset.id;
      $("vehicle").value = state.vehicle;
      renderCommute();
    };
  }

  // diary
  $("diary").innerHTML = sim.diary
    .map((d) => `<li class="${d.refuel ? "fuel" : d.fallback ? "fb" : ""}"><small>day ${d.day + 1}, ${String(Math.floor(d.hour)).padStart(2, "0")}:${String(Math.round((d.hour % 1) * 60)).padStart(2, "0")}</small>${d.text}</li>`)
    .join("");
}

// ------------------------------------------------------------- station page

function stationOpts() {
  return {
    price: Number($("price").value) / 100,
    fuelMult: Number($("sFuel").value) / 100,
    trafficScale: Number($("traffic").value) / 100,
    shop: $("shop").checked,
    salesTaxOnMargin: $("taxMargin").checked ? 0.08 : 0,
    salesTaxOnRevenue: $("taxMargin").checked ? 0 : 0.08,
    days: 30,
  };
}

function renderStation() {
  const id = Number($("station").value);
  state.station = id;
  const o = stationOpts();
  $("sFuelOut").textContent = `${$("sFuel").value} %`;
  $("trafficOut").textContent = `${$("traffic").value} %`;
  const r = M.simulateStation(network, id, o);
  const t = r.totals;
  $("priceOut").textContent = `${fmt(r.pump, 2)} coins/l (${fmt(o.price * 100, 1)} % of street price ${fmt(r.ref, 2)}); cost ${fmt(r.wholesale, 2)}`;
  $("skpis").innerHTML = [
    ["Customers per day", fmt(t.customers / 30), `${fmt(t.litres / 30)} litres a day`],
    ["Fuel margin", `${fmt(t.margin)} coins`, `${fmt((r.pump - r.wholesale) * 1, 2)} coins/l`],
    ["Operating profit", `${fmt(t.operating)} coins`, `after staff ${fmt(r.costs.staffDay)}/day, tax and shop`],
    ["After plot cost", `${fmt(t.profit)} coins`, `rent forgone ${fmt(r.costs.rentDay)}/day, plot value ${fmt(r.costs.plotValue / 1e6, 1)} M`],
    ["Payback on the plot", t.profit > 0 ? `${fmt(r.costs.plotValue / (t.operating * 12) , 1)} years` : "never", "plot value over yearly operating profit"],
    ["Coin effect, NPC drivers", `+${fmt(t.margin + t.shop - t.tax)} created`, `wholesale ${fmt(t.cogs)} burned`],
  ]
    .map(([a, b, c]) => `<div class="kpi"><span>${a}</span><b>${b}</b><span>${c}</span></div>`)
    .join("");
  const cur = M.priceCurve(network, id, { ...o, days: 28 });
  const best = cur.reduce((a, b) => (b.operating > a.operating ? b : a));
  $("curve").innerHTML = lineChart({
    series: [{ pts: cur.map((c) => [c.price * 100, c.operating]), color: css("--accent") }, { pts: cur.map((c) => [c.price * 100, c.profit]), color: css("--muted"), dash: "4 3", width: 1.5 }],
    xTicks: [93, 97, 101, 105, 109, 113].map((x) => ({ x, label: `${x} %` })),
    yLabel: "monthly profit by price",
    marks: [{ x: o.price * 100, y: cur.reduce((a, c) => (Math.abs(c.price - o.price) < Math.abs(a.price - o.price) ? c : a)).operating, color: css("--warn"), r: 5, title: "your price" }],
  });
  $("curve-note").textContent = `Best operating profit near ${fmt(best.price * 100)} % of street price (${fmt(best.operating)} coins a month, ${fmt(best.customers / 28)} customers a day). Solid: operating profit. Dashed: after plot cost.`;
  $("daily").innerHTML = barChart({ bars: r.rows.map((d) => d.customers), line: r.rows.map((d) => d.profit), color: css("--accent") });
  $("comp").innerHTML = r.competitors.length
    ? `<table><thead><tr><th>Station</th><th>Street</th><th>Distance</th><th>Pump price</th><th>vs yours</th><th>Customers/day</th></tr></thead><tbody>${r.competitors
        .map((c) => `<tr><td>${c.name}</td><td>${c.street || ""}</td><td>${fmt(c.km * 1000)} m</td><td>${fmt(c.price, 2)}</td><td>${c.price > r.pump ? "+" : ""}${fmt(((c.price - r.pump) / r.pump) * 100, 1)} %</td><td>${fmt(c.customers)}</td></tr>`)
        .join("")}</tbody></table>`
    : `<p class="note">No other station within 700 m: a local monopoly on its traffic, so the only brake on price is drivers filling up elsewhere on their route.</p>`;

  // map around the station
  const s = r.station;
  const dLon = 0.012 / COS;
  const dLat = 0.012 * 0.75;
  const bbox = [s.lon - dLon, s.lat - dLat, s.lon + dLon, s.lat + dLat];
  const compIds = new Set(r.competitors.map((c) => c.id));
  $("smap").innerHTML = mapSvg({
    bbox,
    layers: (k) => {
      let g = `<circle cx="${px(s.lon)}" cy="${py(s.lat)}" r="${0.7 / 111.32}" fill="${css("--accent")}" opacity="0.08" stroke="${css("--accent")}" stroke-width="${k}" stroke-dasharray="${4 * k} ${3 * k}"/>`;
      for (const st of network.stations) {
        if (st.lon < bbox[0] || st.lon > bbox[2] || st.lat < bbox[1] || st.lat > bbox[3]) continue;
        const me = st.id === id;
        g += `<circle class="st" data-id="${st.id}" cx="${px(st.lon)}" cy="${py(st.lat)}" r="${(me ? 7 : 4.5) * k}" fill="${me ? css("--accent") : compIds.has(st.id) ? css("--warn") : css("--muted")}" stroke="#fff" stroke-width="${0.8 * k}"><title>${st.name} ${st.street || ""} (${st.road})</title></circle>`;
      }
      return g + `<text x="${px(s.lon) + 10 * k}" y="${py(s.lat) - 8 * k}" style="font-size:${12 * k}px;fill:${css("--ink")}">${s.name} ${s.street || ""}</text>`;
    },
  });
  for (const c of $("smap").querySelectorAll("circle.st")) {
    c.onclick = () => {
      $("station").value = c.dataset.id;
      renderStation();
    };
  }
  $("smap-legend").innerHTML = `<span><i style="background:${css("--accent")}"></i>yours</span><span><i style="background:${css("--warn")}"></i>competitor in reach</span><span><i style="background:${css("--muted")}"></i>other</span><span>${s.road} road, about ${fmt(s.aadt)} vehicles a day, ${s.open[1] - s.open[0] === 24 ? "open 24 h" : "open 05 to 23"}; click a dot to switch</span>`;
}

// --------------------------------------------------------------------- init

function populate() {
  $("profile").innerHTML = PROFILES.map((p) => `<option value="${p.id}">${p.name}</option>`).join("");
  $("profile").value = state.profile;
  $("vehicle").innerHTML = M.VEHICLES.map((v) => `<option value="${v.id}">${v.name} (${fmt(M.priced(v).price)} coins)</option>`).join("");
  $("vehicle").value = state.vehicle;
  $("wallet").value = PROFILES.find((p) => p.id === state.profile).startWallet;
  // stations sorted by traffic so the interesting ones come first
  const exp = M.expectedCustomers(network.stations);
  const list = [...network.stations].sort((a, b) => exp.get(b.id) - exp.get(a.id));
  $("station").innerHTML = list.map((s) => `<option value="${s.id}">${s.name} ${s.street || "(no street)"}, ${s.road}, about ${fmt(exp.get(s.id))}/day</option>`).join("");
  // default: a busy primary-road station near the centre of the city
  const pick = list.find((s) => s.road === "primary" && Math.abs(s.lat - 47.5) < 0.05 && Math.abs(s.lon - 19.06) < 0.08) || list[0];
  $("station").value = pick.id;
}

function bind() {
  $("profile").onchange = () => {
    state.profile = $("profile").value;
    $("wallet").value = PROFILES.find((p) => p.id === state.profile).startWallet;
    renderCommute();
  };
  $("vehicle").onchange = () => {
    state.vehicle = $("vehicle").value;
    renderCommute();
  };
  for (const id of ["wallet", "fuelMult", "vot", "home", "seed"]) $(id).oninput = renderCommute;
  for (const id of ["station", "price", "sFuel", "traffic", "shop", "taxMargin"]) $(id).oninput = renderStation;
  const tabs = { commute: "p-commute", station: "p-station" };
  for (const [k, panel] of Object.entries(tabs)) {
    $("tab-" + k).onclick = () => {
      for (const [k2, p2] of Object.entries(tabs)) {
        $(p2).hidden = k2 !== k;
        $("tab-" + k2).setAttribute("aria-selected", String(k2 === k));
      }
      (k === "commute" ? renderCommute : renderStation)();
    };
  }
}

async function main() {
  const res = await fetch("fuel-extract.json");
  extract = await res.json();
  network = M.buildNetwork(extract, "HU");
  buildRoadPaths();
  populate();
  bind();
  renderCommute();
  loadTerrain().then(() => renderCommute());
}
main().catch((e) => {
  document.body.insertAdjacentHTML("beforeend", `<pre style="color:red;padding:16px">${e.stack || e}</pre>`);
});
