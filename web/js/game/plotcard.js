// Plot card for a server Plot. Actions call `api` and the card redraws from the response.
import { icon } from "./icons.js";
import { t } from "../i18n.js";
import { colourOf, jobsOf } from "../city/poi-categories.js";
import { coinsInputToCenti, esc, formatCoins, localeTag } from "./store.js";

function moneyParams(params) {
  const out = { ...params };
  if (out.needed != null) out.needed = formatCoins(out.needed);
  return out;
}

function errText(err) {
  if (!err) return "";
  return t(err.key || "err.internal", moneyParams(err.params));
}

function bizLabel(b) {
  if (b.name) return b.name;
  if (b.name_parts) {
    const adj = String(b.name_parts.adj || "");
    const noun = String(b.name_parts.noun || "");
    const pretty = (s) => s ? s.charAt(0).toUpperCase() + s.slice(1) : "";
    return `${pretty(adj)} ${pretty(noun)}`.trim();
  }
  return t("cat." + (b.category || b.cat || "cafe"));
}

function titleOf(plot) {
  const biz = (plot.businesses || [])[0];
  if (biz) return bizLabel(biz);
  if (plot.address) return plot.address;
  return t("plot.kind." + (plot.kind || "other"));
}

function isCivic(plot) {
  return plot.kind === "civic" || plot.status === "public" || plot.status === "landmark" || !!plot.civic_kind;
}

function isMine(plot, me) {
  const id = me?.account?.account_id;
  return !!(id && plot.owner?.account_id === id);
}

function rentVacant(plot) {
  const r = plot.rental;
  if (r) return r.status === "listed" || r.status === "vacant";
  return plot.status === "npc" && !!plot.quote?.rent_per_day;
}

function bidBase(auction) {
  if (!auction) return 0;
  return Math.max(auction.min_bid || 0, (auction.top_bid || 0) + 1);
}

function remain(ends) {
  const ms = Date.parse(ends) - Date.now();
  if (!Number.isFinite(ms) || ms <= 0) return null;
  const s = Math.floor(ms / 1000);
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const sec = s % 60;
  const pad = (n) => String(n).padStart(2, "0");
  return h > 0 ? `${h}:${pad(m)}:${pad(sec)}` : `${m}:${pad(sec)}`;
}

function formatQty(n, digits = 0) {
  return new Intl.NumberFormat(localeTag(), { maximumFractionDigits: digits }).format(Number(n) || 0);
}

function stat(ico, label, value) {
  return `<div class="stat">${icon(ico, 22)}<span class="sl">${esc(label)}</span><b>${esc(value)}</b></div>`;
}

export function createPlotCard({ el, api, store, toast, openPanel, openAuth }) {
  let plot = null;
  let quote = null;
  let readOnly = false;
  let busy = false;
  let error = "";
  let form = null;
  let draft = "";
  let mortgage = false;
  let confirmHomeless = false;
  let timer = 0;
  let showGen = 0;

  el.addEventListener("click", onClick);
  el.addEventListener("input", (e) => {
    if (e.target.matches("[data-amount]")) draft = e.target.value;
    if (e.target.matches("[data-mortgage]")) {
      mortgage = e.target.checked;
      render();
    }
  });

  function me() {
    return store.get().me;
  }

  function spectator() {
    return store.get().spectator || !me();
  }

  function hide() {
    plot = null;
    quote = null;
    error = "";
    form = null;
    clearInterval(timer);
    timer = 0;
    el.hidden = true;
    store.set({ selectedPlot: null });
  }

  function render() {
    if (!plot) return;
    const mine = isMine(plot, me());
    const civic = isCivic(plot);
    const status = civic ? (plot.status === "landmark" ? "landmark" : "public")
      : plot.status === "bankrupt" ? "bankrupt"
      : plot.auction ? "auction"
      : plot.listing && !mine ? "listed"
      : mine ? "mine"
      : (plot.status || "npc");
    const slope = plot.slope_deg;
    const buildable = plot.buildable !== false;
    const jobs = jobsOf(plot.civic_kind || (civic ? plot.category : ""));
    const others = (plot.businesses || []).slice(1);
    const q = quote || plot.quote;
    const down = q?.mortgage ? Math.max(0, (q.buy ?? plot.value ?? 0) - q.mortgage.max_principal) : null;

    const rows = [];
    if (plot.owner?.display_name) {
      rows.push(`<div class="prow">${icon("user", 18)}<span>${esc(t("plot.owner"))}</span><b>${esc(plot.owner.display_name)}</b></div>`);
    }
    if (plot.value != null && plot.kind !== "civic") {
      rows.push(`<div class="prow">${icon("coin", 18)}<span>${esc(t("plot.value"))}</span><b>${esc(formatCoins(plot.value))}</b></div>`);
    }
    if (plot.auction?.top_bid != null) {
      rows.push(`<div class="prow warn">${icon("flag", 18)}<span>${esc(t("plot.topBid"))}</span><b>${esc(formatCoins(plot.auction.top_bid))}</b></div>`);
    }
    if (plot.insured) rows.push(`<div class="prow">${icon("check", 18)}<span>${esc(t("plot.insured"))}</span></div>`);
    if (civic && jobs.length) {
      const names = jobs.map((j) => t("job." + j)).join(" / ");
      rows.push(`<div class="prow">${icon("user", 18)}<span>${esc(t("plot.workplaceFor", { jobs: names }))}</span></div>`);
    }

    el.innerHTML = `
      <div class="plot-head">
        <p class="kicker">${esc(t("plot.kind." + (plot.kind || "other")))}</p>
        <span class="chip st-${esc(status)}">${esc(t("plot.status." + status))}</span>
        ${plot.category ? `<span class="chip cat">${esc(t("cat." + plot.category))}</span>` : ""}
        <button type="button" class="round-btn small" data-act="close" aria-label="${esc(t("hud.close"))}">${icon("close", 14)}</button>
      </div>
      <h2>${esc(titleOf(plot))}</h2>
      <p class="plot-address">${plot.address && titleOf(plot) !== plot.address ? esc(plot.address) : ""}</p>
      <div class="plot-stats">
        ${stat("area", t("plot.area"), `${formatQty(plot.area_m2)} m²`)}
        ${plot.height_m != null ? stat("height", t("plot.height"), `${Math.round(plot.height_m)} m`) : ""}
        ${slope != null ? stat("slope", t("plot.slope"), `${Number(slope).toFixed(1)}°`) : ""}
      </div>
      <p class="plot-meta">${slope == null ? "" : buildable
        ? `<span class="badge ok">${icon("check", 14)}${esc(t("plot.buildable"))}</span>`
        : `<span class="badge bad">${icon("danger", 14)}${esc(t("plot.tooSteep"))}</span>`}</p>
      ${plot.status === "bankrupt" ? `<p class="plot-banner">${esc(t("plot.broken"))}</p>` : ""}
      ${civic ? `<p class="plot-note">${esc(t("plot.publicBuilding"))}</p>` : ""}
      ${others.length ? `<div class="plot-biz"><h4>${esc(t("plot.alsoHere"))}</h4><ul>${others.map((b) => {
        const col = colourOf(b.category || b.cat).toString(16).padStart(6, "0");
        return `<li><i class="dot" style="background:#${col}"></i><b>${esc(bizLabel(b))}</b><span>${esc(t("cat." + (b.category || b.cat || "")))}</span></li>`;
      }).join("")}</ul></div>` : ""}
      <div class="plot-price">${rows.join("")}</div>
      ${forms(q, down)}
      <p class="plot-error" role="alert">${esc(error)}</p>
      <div class="plot-actions">${buttons(mine, civic, q)}</div>`;
    const addr = el.querySelector(".plot-address");
    if (addr && !addr.textContent) addr.hidden = true;
    const errEl = el.querySelector(".plot-error");
    if (errEl && !error) errEl.hidden = true;
    armCountdown();
  }

  function forms(q, down) {
    if (form === "bid" && plot.auction) {
      const left = remain(plot.auction.ends_at);
      return `<div class="bidbox">
        <p class="plot-note" data-countdown>${esc(left ? t("plot.ends", { time: left }) : t("plot.ended"))}</p>
        <div class="bid-row">
          <input data-amount type="text" inputmode="decimal" autocomplete="off" aria-label="${esc(t("plot.bidAmount"))}" value="${esc(draft)}" />
          <button type="button" class="btn btn-quick" data-act="bid-min">${esc(t("plot.act.min"))}</button>
          <button type="button" class="btn btn-quick" data-act="bid-1">${esc(t("plot.act.plus1"))}</button>
          <button type="button" class="btn btn-quick" data-act="bid-10">${esc(t("plot.act.plus10"))}</button>
        </div>
      </div>`;
    }
    if (form === "sale" || form === "rent") {
      const label = form === "sale" ? t("plot.ask") : t("plot.rentAsk");
      return `<div class="bidbox"><label class="stack"><span>${esc(label)}</span>
        <input data-amount type="text" inputmode="decimal" autocomplete="off" aria-label="${esc(label)}" value="${esc(draft)}" />
      </label></div>`;
    }
    if (form === "upgrade") {
      return `<div class="plot-actions inline">
        <button type="button" class="btn btn-blue" data-act="do-condition">${esc(t("plot.act.condition"))}</button>
        <button type="button" class="btn btn-blue" data-act="do-floor">${esc(t("plot.act.floor"))}</button>
      </div>`;
    }
    if (!spectator() && !readOnly && plot.status === "npc" && q?.mortgage) {
      return `<label class="check mortgage"><input data-mortgage type="checkbox" ${mortgage ? "checked" : ""} />
        <span>${esc(t("plot.mortgage"))}</span></label>
        <p class="plot-note">${esc(t("plot.mortgageDetail", { down: formatCoins(down), daily: formatCoins(q.mortgage.payment_per_day) }))}</p>`;
    }
    return "";
  }

  function btn(act, label, klass = "btn-green") {
    return `<button type="button" class="btn ${klass}" data-act="${act}" ${busy ? "disabled" : ""}>${esc(label)}</button>`;
  }

  function buttons(mine, civic) {
    if (spectator()) return btn("auth", t("plot.act.signIn"));
    if (readOnly) return `<p class="plot-note">${esc(t("plot.localOnly"))}</p>`;
    if (civic) return "";
    if (plot.status === "bankrupt" || (plot.auction && !mine)) {
      return form === "bid" ? btn("do-bid", t("plot.act.bid")) : btn("show-bid", t("plot.act.bid"));
    }
    if (mine && plot.status !== "bankrupt") {
      const sell = plot.quote?.sell_back ?? quote?.sell_back;
      const parts = [
        btn("show-sale", t("plot.act.listSale"), "btn-blue"),
        btn("sell-back", confirmHomeless ? t("plot.act.confirmSell") : t("plot.act.sellBack", { price: formatCoins(sell) })),
        btn("show-rent", t("plot.act.listRent"), "btn-blue"),
        btn("business", t("plot.act.business"), "btn-blue"),
        btn("show-upgrade", t("plot.act.upgrade"), "btn-blue"),
        btn("insurance", plot.insured ? t("plot.act.insuranceOff") : t("plot.act.insuranceOn"), "btn-blue"),
      ];
      if (plot.listing) parts.push(btn("unlist", t("plot.act.unlist"), "btn-danger"));
      if (form === "sale" || form === "rent") parts.push(btn("confirm-form", t("plot.act.confirm")));
      return parts.join("");
    }
    if (plot.listing && !mine) return btn("buy-listing", t("plot.act.buy"));
    if (plot.status === "npc") {
      const parts = [btn("buy", t("plot.act.buy"))];
      if (rentVacant(plot)) parts.push(btn("rent", t("plot.act.rent"), "btn-blue"));
      return parts.join("");
    }
    return "";
  }

  function armCountdown() {
    clearInterval(timer);
    timer = 0;
    if (form !== "bid" || !plot?.auction?.ends_at) return;
    timer = setInterval(() => {
      const node = el.querySelector("[data-countdown]");
      if (!node || !plot?.auction) return;
      const left = remain(plot.auction.ends_at);
      node.textContent = left ? t("plot.ends", { time: left }) : t("plot.ended");
    }, 1000);
  }

  function setDraftFromBase(mult) {
    const base = bidBase(plot?.auction);
    const amount = Math.round(base * mult);
    draft = formatCoins(amount);
    render();
  }

  async function run(fn) {
    if (busy) return;
    busy = true;
    error = "";
    render();
    try {
      const result = await fn();
      await settle(result);
    } catch (e) {
      if (e?.code === "would_be_homeless" && !confirmHomeless) {
        confirmHomeless = true;
        error = errText(e);
      } else {
        error = errText(e);
        toast(e?.key || "err.internal", "danger", moneyParams(e?.params));
      }
    } finally {
      busy = false;
      if (plot) render();
    }
  }

  async function settle(result) {
    confirmHomeless = false;
    form = null;
    try { await store.refreshMe(); } catch { /* balance still updates over rt */ }
    if (result && result.plot_id) {
      plot = result;
      quote = null;
      store.set({ selectedPlot: plot });
      void loadQuote();
      return;
    }
    if (result && result.account && result.wallet) store.set({ me: result, spectator: false });
    if (plot?.plot_id && !readOnly) {
      try { plot = await api.plot(plot.plot_id); } catch { /* keep previous */ }
      store.set({ selectedPlot: plot });
    }
  }

  function loadQuote() {
    if (!plot || readOnly || spectator()) return;
    const gen = ++showGen;
    const id = plot.plot_id;
    api.quote(id).then((q) => {
      if (gen !== showGen || plot?.plot_id !== id) return;
      quote = q;
      if (!plot.quote) plot = { ...plot, quote: { buy: q.buy, sell_back: q.sell_back, rent_per_day: plot.quote?.rent_per_day } };
      render();
    }).catch(() => {});
  }

  function onClick(e) {
    const b = e.target.closest("[data-act]");
    if (!b || busy) return;
    const act = b.dataset.act;
    if (act === "close") return hide();
    if (act === "auth") return openAuth();
    if (act === "show-bid") { form = "bid"; setDraftFromBase(1); return; }
    if (act === "bid-min") return setDraftFromBase(1);
    if (act === "bid-1") return setDraftFromBase(1.01);
    if (act === "bid-10") return setDraftFromBase(1.1);
    if (act === "show-sale") {
      form = "sale";
      draft = formatCoins(plot.value || plot.quote?.buy || 0);
      error = "";
      render();
      return;
    }
    if (act === "show-rent") {
      form = "rent";
      draft = formatCoins(plot.quote?.rent_per_day || quote?.rent_per_day || 0);
      error = "";
      render();
      return;
    }
    if (act === "show-upgrade") { form = "upgrade"; render(); return; }
    if (act === "business") return openPanel("business", { plotId: plot.plot_id });
    if (act === "buy") {
      const price = quote?.buy ?? plot.quote?.buy ?? plot.value;
      return void run(() => api.buy(plot.plot_id, price, mortgage));
    }
    if (act === "buy-listing") return void run(() => api.buyListing(plot.plot_id, plot.listing.ask_price));
    if (act === "rent") return void run(() => api.rent(plot.plot_id, plot.rental?.rental_id));
    if (act === "sell-back") return void run(() => api.sellBack(plot.plot_id, confirmHomeless));
    if (act === "unlist") return void run(() => api.unlist(plot.plot_id));
    if (act === "insurance") return void run(() => api.insurance(plot.plot_id, !plot.insured));
    if (act === "do-condition") return void run(() => api.upgrade(plot.plot_id, "condition"));
    if (act === "do-floor") return void run(() => api.upgrade(plot.plot_id, "floor"));
    if (act === "do-bid") {
      const amount = coinsInputToCenti(draft);
      if (amount == null) { error = t("err.validation", { field: "amount" }); render(); return; }
      return void run(() => api.bid(plot.auction.auction_id, amount));
    }
    if (act === "confirm-form") {
      const amount = coinsInputToCenti(draft);
      if (amount == null) { error = t("err.validation", { field: "amount" }); render(); return; }
      const kind = form;
      return void run(() => (kind === "sale" ? api.listForSale(plot.plot_id, amount) : api.listRental(plot.plot_id, amount)));
    }
  }

  return {
    show(next, opts = {}) {
      plot = next;
      quote = null;
      readOnly = !!opts.readOnly;
      error = "";
      form = null;
      mortgage = false;
      confirmHomeless = false;
      draft = "";
      el.hidden = false;
      store.set({ selectedPlot: plot });
      render();
      loadQuote();
    },
    hide,
    redraw() { if (plot && !el.hidden) render(); },
    isOpen: () => !el.hidden && !!plot,
  };
}
