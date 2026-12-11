// Seven postcards. Text comes from diary templates; share paints a PNG.

import "./messages.js";
import { t as fallbackT } from "../../i18n.js";
import { icon } from "../icons.js";
import { panelIcon } from "./icons.js";
import { renderFace } from "./face.js";
import { dayWeatherCode, diaryLines } from "./diary-text.js";
import {
  callApi, cityOf, errorHTML, errorText, esc, focusFirst, formatDay,
  headerHTML, lifecycle, loadingHTML, readParams, spinnerLabel, trapFocus,
} from "./util.js";

const WX = {
  clear: "wx-sun", partly: "wx-partly", cloudy: "wx-cloud", rain: "wx-rain",
  drizzle: "wx-rain", snow: "wx-snow", sleet: "wx-snow", storm: "wx-storm",
  fog: "wx-fog", unknown: "wx-cloud",
};

function paintWeather(g, code, x, y) {
  g.save();
  g.translate(x, y);
  if (code === "rain" || code === "drizzle" || code === "storm") {
    g.fillStyle = "#9fb4c8";
    g.beginPath(); g.ellipse(18, 16, 16, 10, 0, 0, Math.PI * 2); g.fill();
    g.strokeStyle = "#3a8dde"; g.lineWidth = 2;
    g.beginPath(); g.moveTo(8, 30); g.lineTo(5, 38); g.moveTo(18, 30); g.lineTo(15, 40); g.stroke();
  } else if (code === "snow" || code === "sleet") {
    g.fillStyle = "#e6edf4";
    g.beginPath(); g.ellipse(18, 16, 16, 10, 0, 0, Math.PI * 2); g.fill();
    g.fillStyle = "#6aa8ee";
    g.beginPath(); g.arc(10, 34, 2.2, 0, 7); g.arc(20, 36, 2.2, 0, 7); g.fill();
  } else if (code === "cloudy" || code === "fog" || code === "unknown") {
    g.fillStyle = code === "fog" ? "#d5dde6" : "#eef3f8";
    g.beginPath(); g.ellipse(18, 18, 16, 10, 0, 0, Math.PI * 2); g.fill();
  } else {
    g.fillStyle = "#fdc83a";
    g.beginPath(); g.arc(16, 16, 10, 0, Math.PI * 2); g.fill();
  }
  g.restore();
}

function paintMap(g, x, y, w, h, fact) {
  g.save();
  g.translate(x, y);
  g.fillStyle = "#d5ead0";
  roundRect(g, 0, 0, w, h, 12); g.fill();
  g.strokeStyle = "#b7d4c4"; g.lineWidth = 2; roundRect(g, 0, 0, w, h, 12); g.stroke();
  g.strokeStyle = "#f4f7f2"; g.lineWidth = 4;
  g.beginPath(); g.moveTo(8, h * 0.7); g.lineTo(w - 8, h * 0.35); g.stroke();
  g.strokeStyle = "#7eb6e0"; g.lineWidth = 3;
  g.beginPath(); g.moveTo(10, 16); g.quadraticCurveTo(w * 0.5, h * 0.8, w - 12, h * 0.45); g.stroke();
  const lon = Number(fact?.lon ?? 19);
  const lat = Number(fact?.lat ?? 47);
  const px = 12 + ((lon + 180) % 1) * (w - 24);
  const py = 12 + ((lat + 90) % 1) * (h - 24);
  g.fillStyle = "#e5534b";
  g.beginPath(); g.moveTo(px, py - 12); g.lineTo(px + 7, py); g.lineTo(px, py + 4); g.lineTo(px - 7, py); g.fill();
  g.restore();
}

function roundRect(g, x, y, w, h, r) {
  g.beginPath();
  g.moveTo(x + r, y);
  g.arcTo(x + w, y, x + w, y + h, r);
  g.arcTo(x + w, y + h, x, y + h, r);
  g.arcTo(x, y + h, x, y, r);
  g.arcTo(x, y, x + w, y, r);
  g.closePath();
}

function loadSvg(svg) {
  return new Promise((resolve, reject) => {
    const blob = new Blob([svg], { type: "image/svg+xml;charset=utf-8" });
    const url = URL.createObjectURL(blob);
    const img = new Image();
    img.onload = () => { URL.revokeObjectURL(url); resolve(img); };
    img.onerror = () => { URL.revokeObjectURL(url); reject(new Error("face")); };
    img.src = url;
  });
}

export async function renderPostcard(entry, lines, faceSvg) {
  const canvas = document.createElement("canvas");
  canvas.width = 880;
  canvas.height = 520;
  const g = canvas.getContext("2d");
  g.fillStyle = "#fff7ea";
  g.fillRect(0, 0, 880, 520);
  g.strokeStyle = "#e7c98a";
  g.lineWidth = 10;
  g.strokeRect(16, 16, 848, 488);
  const face = await loadSvg(faceSvg);
  g.drawImage(face, 48, 70, 200, 220);
  const code = dayWeatherCode(entry?.facts);
  paintWeather(g, code, 760, 48);
  g.fillStyle = "#26323d";
  g.font = "700 28px Fredoka, ui-rounded, sans-serif";
  g.fillText(String(entry?.day || ""), 280, 90);
  g.font = "500 22px Fredoka, ui-rounded, sans-serif";
  let y = 150;
  const text = lines.join(" ");
  const words = text.split(/\s+/);
  let line = "";
  for (const w of words) {
    const trial = line ? `${line} ${w}` : w;
    if (g.measureText(trial).width > 460 && line) {
      g.fillText(line, 280, y);
      y += 34;
      line = w;
      if (y > 360) break;
    } else line = trial;
  }
  if (line && y <= 360) g.fillText(line, 280, y);
  const fact = (entry?.facts || []).find((f) => f.lon != null) || (entry?.facts || [])[0];
  paintMap(g, 560, 300, 260, 160, fact);
  const blob = await new Promise((resolve) => canvas.toBlob(resolve, "image/png"));
  return blob;
}

function setup(el, ctx) {
  readParams("diary", ctx);
  const tr = (k, p) => (ctx.t || fallbackT)(k, p);
  el.classList.add("p-root");
  el.dataset.panel = "diary";
  el.setAttribute("role", "region");
  el.setAttribute("aria-labelledby", "p-diary-title");
  const state = { loading: true, error: "", days: [], busy: null };
  const release = trapFocus(el);
  let dead = false;
  let focused = false;
  const tz = () => cityOf(ctx.store)?.tz || "UTC";
  const seed = () => ctx.store?.get?.()?.me?.account?.account_id || "diary";
  const mood = () => ctx.store?.get?.()?.me?.avatar?.mood || "content";

  function render() {
    if (dead) return;
    const cards = state.days.map((day, i) => {
      const code = dayWeatherCode(day.facts);
      const lines = diaryLines(day, tr);
      const body = lines.map((ln) => `<p>${esc(ln)}</p>`).join("") || `<p class="p-meta">${esc(tr("diary.fallback"))}</p>`;
      const busy = state.busy === String(i);
      const shareOk = typeof navigator !== "undefined" && typeof navigator.share === "function";
      return `<article class="p-card p-post">
        <header class="p-post-head">
          <span class="p-date">${esc(formatDay(day.day, tz()))}</span>
          <span class="p-wx" title="${esc(tr("wx." + (code === "clear" ? "clear" : code)))}">${icon(WX[code] || "wx-cloud", 28)}</span>
        </header>
        ${body}
        <div class="p-actions">
          <button type="button" class="p-btn" data-act="download" data-i="${i}"${busy ? " disabled" : ""}>${spinnerLabel(esc(tr("panel.diary.download")), busy)}</button>
          ${shareOk ? `<button type="button" class="p-btn p-btn-quiet" data-act="share" data-i="${i}"${busy ? " disabled" : ""}>${esc(tr("panel.diary.share"))}</button>` : ""}
        </div>
      </article>`;
    }).join("");
    el.innerHTML = headerHTML(tr, { titleKey: "panel.diary.title", hotkey: "6", titleId: "p-diary-title" })
      + (state.loading ? loadingHTML(tr) : (cards || `<p class="p-empty">${esc(tr("panel.diary.empty"))}</p>`))
      + errorHTML(state.error);
    if (!focused) { focusFirst(el); focused = true; }
  }

  async function load() {
    state.loading = true;
    state.error = "";
    render();
    try {
      const days = await callApi(ctx.api, "diary", [7]);
      state.days = Array.isArray(days) ? days : [];
      state.loading = false;
    } catch (e) {
      state.loading = false;
      state.error = errorText(e, tr);
    }
    if (!dead) render();
  }

  async function paint(i, share) {
    const entry = state.days[i];
    if (!entry || state.busy) return;
    state.busy = String(i);
    state.error = "";
    render();
    try {
      const lines = diaryLines(entry, tr);
      const face = renderFace(seed(), mood());
      const blob = await renderPostcard(entry, lines, face);
      if (!blob) throw new Error("png");
      const file = new File([blob], `diary-${entry.day || "day"}.png`, { type: "image/png" });
      if (share && navigator.share && navigator.canShare?.({ files: [file] })) {
        await navigator.share({ files: [file], title: tr("panel.diary.shareTitle"), text: lines.join(" ") });
      } else {
        const url = URL.createObjectURL(blob);
        const a = document.createElement("a");
        a.href = url;
        a.download = file.name;
        a.click();
        setTimeout(() => URL.revokeObjectURL(url), 1500);
      }
      state.busy = null;
    } catch (err) {
      state.busy = null;
      if (err?.name !== "AbortError") state.error = errorText(err.key ? err : { key: "panel.err.generic" }, tr);
    }
    if (!dead) render();
  }

  function onClick(e) {
    const btn = e.target.closest("[data-act]");
    if (!btn) return;
    const i = Number(btn.dataset.i);
    if (btn.dataset.act === "download") paint(i, false);
    if (btn.dataset.act === "share") paint(i, true);
  }
  el.addEventListener("click", onClick);
  load();
  return () => { dead = true; release(); };
}

const life = lifecycle(setup);
export const diaryPanel = {
  id: "diary",
  icon: panelIcon("diary"),
  titleKey: "panel.diary.title",
  toolbar: true,
  requiresAuth: true,
  hotkey: "6",
  mount: life.mount,
  unmount: life.unmount,
};
