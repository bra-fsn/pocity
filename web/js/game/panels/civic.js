// City rules, council, proposals and the election. Spectators can look.

import "./messages.js";
import { t as fallbackT } from "../../i18n.js";
import { panelIcon } from "./icons.js";
import {
  CATEGORIES, callApi, cityOf, donutSVG, errorHTML, errorText, esc, focusFirst,
  formatPercent, headerHTML, isSpectator, lifecycle, loadingHTML,
  pubConfig, readParams, spinnerLabel, trapFocus,
} from "./util.js";

const PHASES = ["notice", "candidacy", "voting", "closed"];
const LEVERS = ["property_tax_rate", "sales_tax_rate", "inactivity_n", "budget", "zoning"];
const BUDGET_KEYS = ["parks", "roads", "buses"];

function leverSpec(config) {
  const L = config?.civic?.levers || {};
  return {
    property_tax_rate: { min: L.property_tax_rate?.min ?? 0, max: L.property_tax_rate?.max ?? 0.03, step: 0.001 },
    sales_tax_rate: { min: L.sales_tax_rate?.min ?? 0, max: L.sales_tax_rate?.max ?? 0.25, step: 0.005 },
    inactivity_n: { min: L.inactivity_n?.min ?? 2, max: L.inactivity_n?.max ?? 20, step: 1, def: L.inactivity_n?.default ?? 5 },
  };
}

function setup(el, ctx, params) {
  readParams("civic", ctx, params);
  const tr = (k, p) => (ctx.t || fallbackT)(k, p);
  el.classList.add("p-root");
  el.dataset.panel = "civic";
  el.setAttribute("role", "region");
  el.setAttribute("aria-labelledby", "p-civic-title");
  const state = {
    loading: true,
    error: "",
    notice: "",
    busy: null,
    city: null,
    council: null,
    proposals: [],
    election: null,
    lever: null,
    rate: null,
    budget: { parks: 34, roads: 33, buses: 33 },
    zoning: [],
    candidate: null,
  };
  const release = trapFocus(el);
  let dead = false;
  let focused = false;

  function meId() {
    return ctx.store?.get?.()?.me?.account?.account_id || null;
  }
  function onCouncil() {
    const id = meId();
    return !!id && (state.council?.members || []).some((m) => m.account_id === id);
  }
  function render() {
    if (dead) return;
    el.innerHTML = headerHTML(tr, { titleKey: "panel.civic.title", titleId: "p-civic-title" })
      + (state.loading ? loadingHTML(tr) : page())
      + errorHTML(state.error)
      + (state.notice ? `<p class="p-note" role="status">${esc(state.notice)}</p>` : "");
    if (!focused) { focusFirst(el); focused = true; }
  }
  function page() {
    const city = state.city;
    if (!city) return `<p class="p-empty">${esc(tr("panel.err.generic"))}</p>`;
    const spec = isSpectator(ctx.store);
    const cfg = pubConfig(ctx.store);
    const property = city.rules?.property_tax_rate ?? cfg?.economy?.default_taxes?.property_rate_per_year ?? 0.006;
    const sales = city.rules?.sales_tax_rate ?? cfg?.economy?.default_taxes?.sales_rate ?? 0.08;
    const budget = normalizeBudget(city.rules?.budget);
    const parts = [
      { value: budget.parks, color: "#3bb273" },
      { value: budget.roads, color: "#f6b93b" },
      { value: budget.buses, color: "#3a8dde" },
    ];
    const legend = BUDGET_KEYS.map((k, i) => `<span><i style="background:${parts[i].color}"></i>${esc(tr("panel.civic.budget." + k))} ${esc(formatPercent(budget[k]))}</span>`).join("");
    const zoning = zoningText(city.rules?.zoning);
    const npc = state.council?.npc_council ?? city.npc_council;
    const members = state.council?.members || city.council || [];
    const memberList = members.length
      ? `<ul class="p-list">${members.map((m) => `<li class="p-row"><span class="p-choice-name">${esc(m.display_name || "")}</span><span class="p-meta">${esc(tr("panel.civic.missed", { n: m.missed_votes ?? 0 }))}</span></li>`).join("")}</ul>`
      : `<p class="p-meta">${esc(tr("panel.civic.noCouncil"))}</p>`;
    return `
      <p class="p-built">${esc(city.name || "")}</p>
      ${spec ? `<p class="p-note">${esc(tr("panel.civic.spectator"))}</p>` : ""}
      ${npc ? `<p class="p-banner">${esc(tr("panel.civic.npc"))}</p>` : ""}
      <article class="p-card">
        <h3>${esc(tr("panel.civic.rules"))}</h3>
        <p class="p-row"><span>${esc(tr("panel.civic.propertyTax"))}</span><b>${esc(formatPercent(property))}</b></p>
        <p class="p-row"><span>${esc(tr("panel.civic.salesTax"))}</span><b>${esc(formatPercent(sales))}</b></p>
        <h3>${esc(tr("panel.civic.budget"))}</h3>
        <div class="p-donut-wrap">${donutSVG(parts, tr("panel.civic.budget"))}<div class="p-legend">${legend}</div></div>
        <h3>${esc(tr("panel.civic.zoning"))}</h3>
        <p>${esc(zoning)}</p>
      </article>
      <article class="p-card"><h3>${esc(tr("panel.civic.council"))}</h3>${memberList}</article>
      ${spec ? "" : proposalsHTML() + electionHTML()}`;
  }
  function proposalsHTML() {
    const rows = state.proposals.map((p) => {
      const mine = onCouncil() && p.status === "open";
      const yesBusy = state.busy === "yes:" + p.proposal_id;
      const noBusy = state.busy === "no:" + p.proposal_id;
      const vote = mine ? `<div class="p-actions">
        <button type="button" class="p-btn" data-act="vote" data-id="${esc(p.proposal_id)}" data-yes="1"${state.busy ? " disabled" : ""}>${spinnerLabel(esc(tr("panel.civic.voteYes")), yesBusy)}</button>
        <button type="button" class="p-btn p-btn-quiet" data-act="vote" data-id="${esc(p.proposal_id)}" data-yes="0"${state.busy ? " disabled" : ""}>${spinnerLabel(esc(tr("panel.civic.voteNo")), noBusy)}</button>
      </div>` : "";
      const value = formatLever(p.lever, p.value);
      return `<li class="p-card">
        <p class="p-kicker">${esc(tr("panel.civic.status." + (p.status || "open")))}</p>
        <p class="p-choice-name">${esc(tr("panel.civic.lever." + p.lever))}</p>
        <p>${esc(value)}</p>
        <p class="p-meta">${esc(tr("panel.civic.tally", { yes: p.yes ?? 0, no: p.no ?? 0 }))}${p.my_vote != null ? ` · ${esc(p.my_vote ? tr("panel.civic.voteYes") : tr("panel.civic.voteNo"))}` : ""}</p>
        ${vote}
      </li>`;
    }).join("");
    const propose = onCouncil() ? proposeHTML() : "";
    return `<h3>${esc(tr("panel.civic.proposals"))}</h3>${rows ? `<ul class="p-list">${rows}</ul>` : `<p class="p-empty">${esc(tr("panel.civic.noProposals"))}</p>`}${propose}`;
  }
  function proposeHTML() {
    const spec = leverSpec(pubConfig(ctx.store));
    const picks = LEVERS.map((id) => `<button type="button" class="p-chip${state.lever === id ? " on" : ""}" data-act="lever" data-id="${id}">${esc(tr("panel.civic.lever." + id))}</button>`).join("");
    let control = "";
    if (state.lever === "property_tax_rate" || state.lever === "sales_tax_rate") {
      const s = spec[state.lever];
      const v = state.rate ?? s.min;
      control = `<label class="p-label"><span data-rate-label>${esc(formatPercent(v))}</span>
        <input class="p-slider" type="range" min="${s.min}" max="${s.max}" step="${s.step}" value="${v}" data-field="rate" />
      </label>`;
    } else if (state.lever === "inactivity_n") {
      const s = spec.inactivity_n;
      const v = state.rate ?? s.def;
      control = `<label class="p-label"><span data-rate-label>${esc(String(v))}</span>
        <input class="p-slider" type="range" min="${s.min}" max="${s.max}" step="1" value="${v}" data-field="n" />
      </label>`;
    } else if (state.lever === "budget") {
      control = BUDGET_KEYS.map((k) => `<label class="p-label"><span data-budget-label="${k}">${esc(tr("panel.civic.budget." + k))} ${state.budget[k]}%</span>
        <input class="p-slider" type="range" min="0" max="100" step="1" value="${state.budget[k]}" data-field="budget" data-key="${k}" />
      </label>`).join("");
    } else if (state.lever === "zoning") {
      control = `<div class="p-chips">${CATEGORIES.map((c) => {
        const on = state.zoning.includes(c);
        return `<button type="button" class="p-chip${on ? " on" : ""}" data-act="zone" data-id="${c}" aria-pressed="${on}">${esc(tr("cat." + c))}</button>`;
      }).join("")}</div>`;
    }
    const go = state.lever
      ? `<button type="button" class="p-btn" data-act="propose"${state.busy === "propose" ? " disabled" : ""}>${spinnerLabel(esc(tr("panel.civic.proposeGo")), state.busy === "propose")}</button>`
      : "";
    return `<article class="p-card"><h3>${esc(tr("panel.civic.propose"))}</h3><div class="p-chips">${picks}</div>${control}${go}</article>`;
  }
  function electionHTML() {
    const elx = state.election;
    if (!elx) return `<h3>${esc(tr("panel.civic.election"))}</h3><p class="p-meta">${esc(tr("panel.civic.noElection"))}</p>`;
    const rail = PHASES.map((p) => `<li class="${elx.phase === p ? "on" : ""}">${esc(tr("panel.civic.phase." + p))}</li>`).join("");
    const names = Object.fromEntries((elx.candidates || []).map((c) => [c.account_id, c.display_name]));
    const mine = elx.my_ballot ? `<p class="p-note">${esc(tr("panel.civic.myBallot", { name: names[elx.my_ballot] || elx.my_ballot }))}</p>` : "";
    const cands = (elx.candidates || []).map((c) => `<button type="button" class="p-choice${state.candidate === c.account_id ? " on" : ""}" data-act="cand" data-id="${esc(c.account_id)}"${elx.phase === "voting" ? "" : " disabled"}>
      <span class="p-choice-name">${esc(c.display_name || "")}</span>
      ${c.votes != null ? `<span class="p-meta">${esc(tr("panel.civic.votes", { n: c.votes }))}</span>` : ""}
    </button>`).join("");
    const stand = elx.phase === "candidacy"
      ? `<button type="button" class="p-btn" data-act="stand"${state.busy === "stand" ? " disabled" : ""}>${spinnerLabel(esc(tr("panel.civic.stand")), state.busy === "stand")}</button>`
      : "";
    const cast = elx.phase === "voting"
      ? `<button type="button" class="p-btn" data-act="ballot"${!state.candidate || state.busy === "ballot" ? " disabled" : ""}>${spinnerLabel(esc(tr("panel.civic.ballot")), state.busy === "ballot")}</button>`
      : "";
    return `<article class="p-card"><h3>${esc(tr("panel.civic.election"))}</h3><ol class="p-phases">${rail}</ol>${mine}<div class="p-list">${cands}</div>${stand}${cast}</article>`;
  }
  function zoningText(zoning) {
    if (!zoning || typeof zoning !== "object" || !Object.keys(zoning).length) return tr("panel.civic.zoningAll");
    return Object.entries(zoning).map(([zone, cats]) => {
      const list = (Array.isArray(cats) ? cats : []).map((c) => tr("cat." + c)).join(", ");
      return `${zone}: ${list}`;
    }).join(" · ");
  }
  function formatLever(lever, value) {
    if (lever === "property_tax_rate" || lever === "sales_tax_rate") return formatPercent(value);
    if (lever === "inactivity_n") return String(value ?? "");
    if (lever === "budget" && value && typeof value === "object") {
      return BUDGET_KEYS.map((k) => `${tr("panel.civic.budget." + k)} ${formatPercent(value[k] || 0)}`).join(" · ");
    }
    if (lever === "zoning") {
      const list = Array.isArray(value) ? value : (value?.allowed || []);
      return list.map((c) => tr("cat." + c)).join(", ");
    }
    return "";
  }
  function proposalValue() {
    if (state.lever === "property_tax_rate" || state.lever === "sales_tax_rate") return Number(state.rate);
    if (state.lever === "inactivity_n") return Number(state.rate);
    if (state.lever === "budget") {
      const sum = BUDGET_KEYS.reduce((s, k) => s + state.budget[k], 0) || 1;
      const out = {};
      for (const k of BUDGET_KEYS) out[k] = Math.round((state.budget[k] / sum) * 1000) / 1000;
      return out;
    }
    if (state.lever === "zoning") return state.zoning.slice();
    return null;
  }

  async function load() {
    state.loading = true;
    state.error = "";
    render();
    const cityId = cityOf(ctx.store)?.city_id || ctx.store?.get?.()?.me?.avatar?.city_id;
    if (!cityId) { state.loading = false; state.error = tr("panel.err.generic"); render(); return; }
    try {
      state.city = await callApi(ctx.api, "city", [cityId]);
      if (!isSpectator(ctx.store)) {
        const [council, proposals, election] = await Promise.all([
          callApi(ctx.api, "council", [cityId]).catch(() => null),
          callApi(ctx.api, "proposals", [cityId, "open"]).catch(() => []),
          callApi(ctx.api, "election", [cityId]).catch(() => null),
        ]);
        state.council = council;
        state.proposals = Array.isArray(proposals) ? proposals : [];
        state.election = election;
      }
      state.loading = false;
    } catch (e) {
      state.loading = false;
      state.error = errorText(e, tr);
    }
    if (!dead) render();
  }

  function setBudget(key, pctValue) {
    const next = pctValue;
    const others = BUDGET_KEYS.filter((k) => k !== key);
    const rest = Math.max(0, 100 - next);
    const sum = others.reduce((s, k) => s + state.budget[k], 0) || 1;
    const out = { ...state.budget, [key]: next };
    let used = 0;
    others.forEach((k, i) => {
      if (i === others.length - 1) out[k] = rest - used;
      else {
        out[k] = Math.round(rest * (state.budget[k] / sum));
        used += out[k];
      }
    });
    state.budget = out;
  }

  async function onClick(e) {
    const btn = e.target.closest("[data-act]");
    if (!btn || isSpectator(ctx.store)) return;
    const act = btn.dataset.act;
    if (act === "lever") {
      state.lever = btn.dataset.id;
      const spec = leverSpec(pubConfig(ctx.store));
      if (state.lever === "inactivity_n") state.rate = spec.inactivity_n.def;
      if (state.lever === "property_tax_rate") state.rate = state.city?.rules?.property_tax_rate ?? spec.property_tax_rate.min;
      if (state.lever === "sales_tax_rate") state.rate = state.city?.rules?.sales_tax_rate ?? spec.sales_tax_rate.min;
      render();
      return;
    }
    if (act === "zone") {
      const id = btn.dataset.id;
      state.zoning = state.zoning.includes(id) ? state.zoning.filter((c) => c !== id) : state.zoning.concat(id);
      render();
      return;
    }
    if (act === "vote") {
      const id = btn.dataset.id;
      const yes = btn.dataset.yes === "1";
      state.busy = (yes ? "yes:" : "no:") + id;
      state.error = "";
      render();
      try {
        const updated = await callApi(ctx.api, "vote", [id, yes]);
        state.proposals = state.proposals.map((p) => p.proposal_id === id ? { ...p, ...updated } : p);
        state.notice = tr("panel.civic.voted");
        state.busy = null;
      } catch (err) {
        state.busy = null;
        state.error = errorText(err, tr);
      }
      render();
      return;
    }
    if (act === "propose") {
      const cityId = state.city?.city_id;
      const value = proposalValue();
      if (!cityId || value == null || Number.isNaN(value)) return;
      state.busy = "propose"; state.error = ""; render();
      try {
        const created = await callApi(ctx.api, "propose", [cityId, state.lever, value]);
        state.proposals = [created, ...state.proposals];
        state.notice = tr("panel.civic.proposed");
        state.busy = null;
        state.lever = null;
      } catch (err) {
        state.busy = null;
        state.error = errorText(err, tr);
      }
      render();
      return;
    }
    if (act === "cand") { state.candidate = btn.dataset.id; render(); return; }
    if (act === "stand") {
      state.busy = "stand"; render();
      try {
        await callApi(ctx.api, "candidacy", [state.city.city_id]);
        state.notice = tr("panel.civic.stood");
        state.busy = null;
        state.election = await callApi(ctx.api, "election", [state.city.city_id]);
      } catch (err) {
        state.busy = null;
        state.error = errorText(err, tr);
      }
      render();
      return;
    }
    if (act === "ballot") {
      if (!state.candidate) return;
      state.busy = "ballot"; render();
      try {
        await callApi(ctx.api, "ballot", [state.city.city_id, state.candidate]);
        state.notice = tr("panel.civic.balloted");
        state.busy = null;
        state.election = await callApi(ctx.api, "election", [state.city.city_id]);
      } catch (err) {
        state.busy = null;
        state.error = errorText(err, tr);
      }
      render();
    }
  }
  function onInput(e) {
    const field = e.target?.dataset?.field;
    if (field === "rate" || field === "n") {
      state.rate = Number(e.target.value);
      const label = el.querySelector("[data-rate-label]");
      if (label) label.textContent = field === "rate" ? formatPercent(state.rate) : String(state.rate);
      return;
    }
    if (field === "budget") {
      setBudget(e.target.dataset.key, Number(e.target.value));
      const doc = e.target.ownerDocument;
      for (const k of BUDGET_KEYS) {
        const input = el.querySelector(`[data-field="budget"][data-key="${k}"]`);
        const label = el.querySelector(`[data-budget-label="${k}"]`);
        if (input && doc?.activeElement !== input) input.value = String(state.budget[k]);
        if (label) label.textContent = `${tr("panel.civic.budget." + k)} ${state.budget[k]}%`;
      }
    }
  }
  el.addEventListener("click", onClick);
  el.addEventListener("input", onInput);
  const unsub = ctx.store?.subscribe?.((next, prev) => {
    if (dead) return;
    const was = !prev || prev.spectator === true || !prev.me;
    const now = !next || next.spectator === true || !next.me;
    const cityChanged = next?.city?.city_id !== prev?.city?.city_id;
    if (was !== now || cityChanged) load();
  });
  load();
  return () => { dead = true; release(); unsub?.(); };
}

function normalizeBudget(raw) {
  const src = raw && typeof raw === "object" ? raw : {};
  const parks = Number(src.parks);
  const roads = Number(src.roads);
  const buses = Number(src.buses);
  if ([parks, roads, buses].every((n) => Number.isFinite(n))) return { parks, roads, buses };
  return { parks: 1 / 3, roads: 1 / 3, buses: 1 / 3 };
}

const life = lifecycle(setup);
export const civicPanel = {
  id: "civic",
  icon: panelIcon("civic"),
  titleKey: "panel.civic.title",
  toolbar: true,
  requiresAuth: false,
  mount: life.mount,
  unmount: life.unmount,
};
