// Terrastead for Business: language, sign-in by magic link, and the signed-in state.
// All text is in the business.* locale keys; the static English in index.html is
// what crawlers and no-JS visitors see.
import { t, setLang, whenReady, onLangChange, getLang, LOCALES } from "/js/i18n.js";

const NEXT = "/business/";
const $ = (id) => document.getElementById(id);

const form = $("signin");
const emailEl = $("email");
const errEl = $("signin-err");
const okEl = $("signin-ok");
const sendBtn = $("send");
const cta = $("cta");
const signed = $("signed");

const ids = new Set(LOCALES.map((l) => l.id));
const wanted = new URLSearchParams(location.search).get("lang");
// A ?lang= link shows that language for this visit only; it is not saved as the visitor's choice.
if (wanted && ids.has(wanted.toLowerCase())) setLang(wanted.toLowerCase(), { persist: false }).catch(() => {});

// #lang is bound by i18n.js (autobind); binding it here too would double every change.

let account = null;

function paintMeta() {
  document.title = t("business.meta.title");
  const desc = t("business.meta.desc");
  const title = t("business.meta.title");
  for (const sel of ['meta[name="description"]', 'meta[property="og:description"]', 'meta[name="twitter:description"]']) {
    document.querySelector(sel)?.setAttribute("content", desc);
  }
  for (const sel of ['meta[property="og:title"]', 'meta[name="twitter:title"]']) {
    document.querySelector(sel)?.setAttribute("content", title);
  }
  if (account) $("signed-msg").textContent = t("business.signed.msg", { name: account.display_name || "…" });
}
onLangChange(paintMeta);
whenReady().then(paintMeta);

function openForm() {
  if (account) return;
  form.hidden = false;
  form.scrollIntoView({ block: "center", behavior: matchMedia("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth" });
  emailEl.focus({ preventScroll: true });
}
function closeForm() {
  form.hidden = true;
  $("claim").focus();
}
$("claim").addEventListener("click", openForm);
$("claim2").addEventListener("click", () => {
  window.scrollTo({ top: 0, behavior: "auto" });
  openForm();
});
$("signin-link").addEventListener("click", (e) => {
  e.preventDefault();
  openForm();
});
$("signin-close").addEventListener("click", closeForm);
form.addEventListener("keydown", (e) => {
  if (e.key === "Escape") closeForm();
});

async function postMagicLink(email, withNext) {
  const body = { email, locale: getLang() };
  if (withNext) body.next = NEXT;
  return fetch("/api/v1/auth/magic-link", {
    method: "POST",
    credentials: "same-origin",
    headers: { "Content-Type": "application/json", Accept: "application/json", "X-Terra-CSRF": "1" },
    body: JSON.stringify(body),
  });
}

/** True only when the API rejected the `next` field itself, not the email. */
async function rejectsNext(res) {
  if (res.status !== 400 && res.status !== 422) return false;
  try {
    const body = await res.clone().json();
    return body?.error?.params?.field === "next";
  } catch {
    return false;
  }
}

form.addEventListener("submit", async (e) => {
  e.preventDefault();
  errEl.hidden = true;
  okEl.hidden = true;
  const email = emailEl.value.trim();
  if (!/^[^@\s]+@[^@\s]+\.[^@\s]+$/.test(email)) {
    errEl.textContent = t("business.signin.invalid");
    errEl.hidden = false;
    emailEl.focus();
    return;
  }
  sendBtn.disabled = true;
  try {
    let res = await postMagicLink(email, true);
    // An API that does not know `next` yet rejects the body; retry plain so sign-in still works.
    if (await rejectsNext(res)) res = await postMagicLink(email, false);
    if (res.status === 400 || res.status === 422) {
      errEl.textContent = t("business.signin.invalid");
      errEl.hidden = false;
    } else if (!res.ok) {
      errEl.textContent = t("business.signin.failed");
      errEl.hidden = false;
    } else {
      okEl.hidden = false;
    }
  } catch {
    errEl.textContent = t("business.signin.failed");
    errEl.hidden = false;
  } finally {
    sendBtn.disabled = false;
  }
});

async function loadMe() {
  try {
    const res = await fetch("/api/v1/me", { credentials: "same-origin", headers: { Accept: "application/json" } });
    if (!res.ok) return;
    const me = await res.json();
    if (!me || !me.account) return;
    account = me.account;
    cta.hidden = true;
    form.hidden = true;
    signed.hidden = false;
    $("claim2").hidden = true;
    paintMeta();
  } catch { /* signed out, or no API: the page stays a plain info page */ }
}
loadMe();
