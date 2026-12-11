// Four-step first session: name, profession, hobbies, home. Names come from the builder only.
import { t, getLang } from "../i18n.js";
import { ApiError } from "../net/api.js";
import { FALLBACK_CENTER, esc, formatCoins, formatWageHint } from "./store.js";

const HOBBIES = ["sport", "reading", "cinema", "music", "food", "nature", "shopping", "nightlife", "culture"];

export function namePairs(payload) {
  const src = payload?.words || payload || {};
  const adj = src.adj || src.adjectives || {};
  const noun = src.noun || src.nouns || {};
  const pairs = (v) => {
    if (Array.isArray(v)) {
      return v.map((x) => (typeof x === "string" ? { id: x, label: x } : { id: x.id, label: x.label || x.id }));
    }
    return Object.entries(v || {}).map(([id, label]) => ({ id, label: String(label) }));
  };
  return { adj: pairs(adj), noun: pairs(noun) };
}

export function professionList(payload) {
  if (Array.isArray(payload)) return payload;
  return payload?.list || payload?.professions || [];
}

/** Cheapest five NPC plots, or a fallback when the route is still 501/404. */
export async function loadBuyables(api, bbox) {
  try {
    const rows = await api.buyable(bbox);
    const items = (Array.isArray(rows) ? rows : rows?.items || []).slice(0, 5);
    return { items, unavailable: false };
  } catch (e) {
    if (e instanceof ApiError && (e.status === 501 || e.status === 404 || e.code === "not_implemented")) {
      return { items: [], unavailable: true };
    }
    throw e;
  }
}

export async function loadRentals(api, bbox) {
  const res = await api.rentalsSearch({ bbox });
  const items = (res?.items || []).slice().sort((a, b) => (a.rent_per_day || 0) - (b.rent_per_day || 0));
  return items.slice(0, 10);
}

function localBbox(center) {
  const lon = center[0];
  const lat = center[1];
  // Half-side 1 km: the diagonal (2.83 km) stays under the API's 3 km cluster
  // limit, so /rentals/search returns units, not clusters.
  const dLat = 1 / 111;
  const dLon = 1 / (111 * Math.cos((lat * Math.PI) / 180) || 1);
  return [lon - dLon, lat - dLat, lon + dLon, lat + dLat];
}

function pick(list) {
  return list[Math.floor(Math.random() * list.length)];
}

export function createOnboarding({ root, api, store, flyTo, toast }) {
  const host = root.querySelector("#onboarding");
  if (!host) return { open() {}, close() {}, isOpen: () => false, refresh() {} };

  let step = 0;
  let names = { adj: [], noun: [] };
  let adj = null;
  let noun = null;
  let jobs = [];
  let job = null;
  let hobbies = [];
  let homeKind = null;
  let rentals = [];
  let buyables = [];
  let buyUnavailable = false;
  let rentLoaded = false;
  let buyLoaded = false;
  let picked = null;
  let mortgage = false;
  let error = "";
  let busy = false;
  let open = false;
  let maxHobbies = 3;

  host.addEventListener("click", onClick);
  host.addEventListener("change", onChange);

  function center() {
    return store.get().view?.center || FALLBACK_CENTER;
  }

  function isOpen() { return open; }

  function close() {
    open = false;
    host.hidden = true;
  }

  async function openWizard() {
    if (open) return;
    open = true;
    step = 0;
    error = "";
    homeKind = null;
    picked = null;
    hobbies = [];
    job = null;
    host.hidden = false;
    maxHobbies = store.get().config?.bond?.max_hobbies || 3;
    await render();
  }

  async function ensureCity() {
    const here = center();
    let city = store.get().city;
    if (!city?.city_id) {
      try {
        city = await api.cityAt(here[0], here[1]);
        store.set({ city });
      } catch { /* professions may still answer */ }
    }
    return city;
  }

  async function render() {
    if (!open) return;
    host.innerHTML = `<div class="onb-card panel" role="dialog" aria-modal="true" aria-labelledby="onb-title">
      <p class="kicker">${esc(t("onb.kicker"))}</p>
      <div class="onb-steps">${[0, 1, 2, 3].map((i) => `<i class="${i === step ? "on" : i < step ? "done" : ""}"></i>`).join("")}</div>
      <h2 id="onb-title">${esc(title())}</h2>
      <div class="onb-body">${await body()}</div>
      <p class="plot-error" role="alert"${error ? "" : " hidden"}>${esc(error)}</p>
      <div class="onb-nav">
        ${step > 0 ? `<button type="button" class="btn btn-blue" data-onb="back" ${busy ? "disabled" : ""}>${esc(t("onb.back"))}</button>` : ""}
        <button type="button" class="btn btn-green" data-onb="next" ${busy ? "disabled" : ""}>${esc(step === 3 ? t("onb.start") : t("onb.next"))}</button>
      </div>
    </div>`;
    host.querySelector("[data-onb='next']")?.focus();
  }

  function title() {
    return [t("onb.stepName"), t("onb.stepJob"), t("onb.stepHobby"), t("onb.stepHome")][step];
  }

  async function body() {
    if (step === 0) return nameBody();
    if (step === 1) return jobBody();
    if (step === 2) return hobbyBody();
    return homeBody();
  }

  async function nameBody() {
    if (!names.adj.length) {
      try { names = namePairs(await api.names(getLang())); } catch (e) { error = t(e.key || "err.network", e.params); }
    }
    if (!adj && names.adj[0]) adj = names.adj[0];
    if (!noun && names.noun[0]) noun = names.noun[0];
    const opts = (list, cur) => list.map((p) => `<option value="${esc(p.id)}"${p.id === cur?.id ? " selected" : ""}>${esc(p.label)}</option>`).join("");
    const shown = adj && noun ? `${adj.label} ${noun.label}` : "";
    return `<p>${esc(t("onb.nameHelp"))}</p>
      <p class="onb-name">${esc(shown)}</p>
      <label class="stack">${esc(t("onb.adjective"))}<select data-name="adj">${opts(names.adj, adj)}</select></label>
      <label class="stack">${esc(t("onb.noun"))}<select data-name="noun">${opts(names.noun, noun)}</select></label>
      <button type="button" class="btn btn-blue" data-onb="shuffle">${esc(t("onb.shuffle"))}</button>`;
  }

  async function jobBody() {
    if (!jobs.length) {
      const city = await ensureCity();
      try { jobs = professionList(await api.professions(city?.city_id)); } catch (e) { error = t(e.key || "err.network", e.params); }
    }
    return `<div class="onb-grid">${jobs.map((p) => {
      const wage = formatWageHint(p.wage_per_hour_hint);
      const label = t("onb.prof." + p.id) === "onb.prof." + p.id ? p.id : t("onb.prof." + p.id);
      return `<button type="button" class="choice${job === p.id ? " on" : ""}" data-job="${esc(p.id)}">
        <b>${esc(label)}</b>${wage ? `<span>${esc(t("onb.wage", { wage }))}</span>` : ""}
      </button>`;
    }).join("")}</div>`;
  }

  function hobbyBody() {
    return `<p>${esc(t("onb.hobbyHelp", { max: maxHobbies }))}</p>
      <div class="onb-grid">${HOBBIES.map((id) => `<button type="button" class="choice${hobbies.includes(id) ? " on" : ""}" data-hobby="${id}" aria-pressed="${hobbies.includes(id)}">${esc(t("onb.hobby." + id))}</button>`).join("")}</div>`;
  }

  async function homeBody() {
    if (homeKind === "rent" && !rentLoaded) {
      rentLoaded = true;
      try { rentals = await loadRentals(api, localBbox(center())); } catch (e) { error = t(e.key || "err.network", e.params); }
    }
    if (homeKind === "buy" && !buyLoaded) {
      buyLoaded = true;
      try {
        const res = await loadBuyables(api, localBbox(center()));
        buyables = res.items;
        buyUnavailable = res.unavailable;
      } catch (e) { error = t(e.key || "err.network", e.params); }
    }
    const card = (kind, title, note) => `<button type="button" class="choice home${homeKind === kind ? " on" : ""}" data-home="${kind}"><b>${esc(title)}</b><span>${esc(note)}</span></button>`;
    let extra = "";
    if (homeKind === "rent") {
      extra = rentals.length
        ? `<div class="onb-list">${rentals.map((r) => `<button type="button" class="choice${picked?.plot_id === r.plot_id ? " on" : ""}" data-rent="${esc(r.plot_id)}"><b>${esc(t("onb.perDay", { price: formatCoins(r.rent_per_day) }))}</b><span>${esc(String(r.area_m2 || ""))} m²</span></button>`).join("")}</div>`
        : `<p>${esc(t("onb.rentEmpty"))}</p>`;
    }
    if (homeKind === "buy") {
      extra = buyUnavailable
        ? `<p class="plot-banner">${esc(t("onb.buyLater"))}</p>`
        : `<div class="onb-list">${buyables.map((b) => `<button type="button" class="choice${picked?.plot_id === b.plot_id ? " on" : ""}" data-buy="${esc(b.plot_id)}"><b>${esc(formatCoins(b.buy ?? b.value))}</b><span>${esc(b.address || "")}</span></button>`).join("")}</div>
           <label class="check"><input data-onb-mortgage type="checkbox" ${mortgage ? "checked" : ""}/><span>${esc(t("plot.mortgage"))}</span></label>`;
    }
    return `<div class="onb-grid homes">
      ${card("homeless", t("onb.bench"), t("onb.benchNote"))}
      ${card("rent", t("onb.rent"), t("onb.rentNote"))}
      ${card("buy", t("onb.buy"), t("onb.buyNote"))}
    </div>${extra}`;
  }

  function onChange(e) {
    const sel = e.target;
    if (sel.matches("[data-name='adj']")) adj = names.adj.find((p) => p.id === sel.value) || adj;
    if (sel.matches("[data-name='noun']")) noun = names.noun.find((p) => p.id === sel.value) || noun;
    if (sel.matches("[data-onb-mortgage]")) mortgage = sel.checked;
    const nameEl = host.querySelector(".onb-name");
    if (nameEl && adj && noun) nameEl.textContent = `${adj.label} ${noun.label}`;
  }

  function onClick(e) {
    const el = e.target.closest("[data-onb], [data-job], [data-hobby], [data-home], [data-rent], [data-buy]");
    if (!el || busy) return;
    if (el.dataset.job) { job = el.dataset.job; void render(); return; }
    if (el.dataset.hobby) {
      const id = el.dataset.hobby;
      if (hobbies.includes(id)) hobbies = hobbies.filter((h) => h !== id);
      else if (hobbies.length < maxHobbies) hobbies = [...hobbies, id];
      void render();
      return;
    }
    if (el.dataset.home) {
      homeKind = el.dataset.home;
      picked = null;
      if (homeKind !== "rent") { rentals = []; rentLoaded = false; }
      if (homeKind !== "buy") { buyables = []; buyUnavailable = false; buyLoaded = false; }
      void render();
      return;
    }
    if (el.dataset.rent) {
      picked = rentals.find((r) => r.plot_id === el.dataset.rent) || null;
      void render();
      return;
    }
    if (el.dataset.buy) {
      picked = buyables.find((b) => b.plot_id === el.dataset.buy) || null;
      void render();
      return;
    }
    if (el.dataset.onb === "shuffle") {
      if (names.adj.length) adj = pick(names.adj);
      if (names.noun.length) noun = pick(names.noun);
      void render();
      return;
    }
    if (el.dataset.onb === "back") { step = Math.max(0, step - 1); error = ""; void render(); return; }
    if (el.dataset.onb === "next") void advance();
  }

  async function advance() {
    error = "";
    if (step === 0 && (!adj || !noun)) { error = t("onb.needName"); await render(); return; }
    if (step === 1 && !job) { error = t("onb.needJob"); await render(); return; }
    if (step === 2) { step = 3; await render(); return; }
    if (step < 3) { step += 1; await render(); return; }
    if (!homeKind || (homeKind === "rent" && !picked) || (homeKind === "buy" && (!picked || buyUnavailable))) {
      error = t("onb.needHome");
      await render();
      return;
    }
    const here = center();
    let home;
    if (homeKind === "homeless") home = { type: "homeless" };
    else if (homeKind === "rent") home = { type: "rent", rental_id: picked.rental_id, plot_id: picked.plot_id };
    else home = { type: "buy", plot_id: picked.plot_id, mortgage };
    busy = true;
    await render();
    try {
      const me = await api.onboarding({
        name_parts: { adj: adj.id, noun: noun.id },
        profession: job,
        hobbies,
        lon: here[0],
        lat: here[1],
        home,
      });
      store.set({ me, spectator: false });
      await celebrate(me);
    } catch (e) {
      error = t(e.key || "err.network", e.params);
      toast(e.key || "err.network", "danger", e.params);
      busy = false;
      await render();
    }
  }

  async function celebrate(me) {
    const name = me?.account?.display_name || "";
    host.innerHTML = `<div class="onb-card panel onb-celebrate" role="status">
      <h2>${esc(t("hud.welcome", { name }))}</h2>
      <p>${esc(t("onb.celebrate"))}</p>
    </div>`;
    await new Promise((r) => setTimeout(r, 1400));
    const avatar = me?.avatar;
    if (avatar && Number.isFinite(avatar.lon) && Number.isFinite(avatar.lat)) {
      flyTo({ lon: avatar.lon, lat: avatar.lat, zoom: 17, name });
    }
    busy = false;
    close();
  }

  return { open: openWizard, close, isOpen, refresh: () => { if (open) void render(); } };
}
