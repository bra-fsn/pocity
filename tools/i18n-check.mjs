#!/usr/bin/env node
// Checks locale catalogues and user-facing string literals.
//
//   node tools/i18n-check.mjs                 # scan web/js, exit 1 on problems
//   node tools/i18n-check.mjs --js web/js/i18n.js
//   node tools/i18n-check.mjs --self-test     # fixtures under /tmp/terrastead-t24
//
// A DOM literal is flagged when it is assigned to textContent or innerHTML
// (including a const string used as that assignment) and it is not the
// argument of t() or tr(). A lowercase single token (icon id, class) is
// treated as technical. Reviewed exceptions live in web/locales/allowlist.txt.
//
// HTML pages (web/index.html, web/business/index.html) are checked too: visible
// text needs data-i18n on the element (or an ancestor), and title, aria-label,
// placeholder and alt attributes need a data-i18n-attr entry. The keys they
// name must exist in en.json. web/admin is English-only by design (plan 25).
//
// Keys are the dotted string arguments of t( or tr(. A call such as t("level")
// with no dot is a local helper, not a catalogue key.

import { readdir, readFile, mkdir, writeFile, rm } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";

const LAUNCH = ["en", "hu", "de", "es", "fr", "pt", "ja"];
const HERE = path.dirname(fileURLToPath(import.meta.url));
const DEFAULT_ROOT = path.resolve(HERE, "..");

const MULTI = [
  ">>>=", ">>=", "<<=", "===", "!==", ">>>", "**=", "&&=", "||=", "??=",
  "==", "!=", "<=", ">=", "=>", "&&", "||", "??", "?.", "++", "--",
  "<<", ">>", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "**",
];

function hasLetter(s) {
  return /\p{L}/u.test(s);
}

function normalizeSnippet(s) {
  return String(s).replace(/\s+/g, " ").trim();
}

/** Prose, as opposed to an icon id, a class token, or a split HTML tag. */
export function isProse(raw) {
  const s = normalizeSnippet(raw);
  if (!s || !hasLetter(s)) return false;
  if (/^[a-z0-9_.:/-]+$/.test(s)) return false;
  if (/[<>]/.test(s)) return false;
  if (/="|'=$|="$/.test(s)) return false;
  if (/^(aria-|data-|class=|style=)/.test(s)) return false;
  return true;
}

function extractHtmlBits(fragment) {
  const bits = [];
  const attr = /(?:title|aria-label|aria-placeholder|placeholder|alt)\s*=\s*("([^"]*)"|'([^']*)')/gi;
  let m;
  while ((m = attr.exec(fragment))) {
    bits.push(m[2] ?? m[3] ?? "");
  }
  const text = fragment
    .replace(/<!--[\s\S]*?-->/g, " ")
    .replace(/<(?:[^>"']|"[^"]*"|'[^']*')*>/g, " ");
  bits.push(text);
  return bits.map(normalizeSnippet).filter(isProse);
}

function startsRegex(prev) {
  if (!prev) return true;
  if (prev.type === "ident") {
    return /^(return|case|throw|else|do|in|of|typeof|void|delete|await|yield|new|instanceof)$/.test(prev.value);
  }
  if (prev.type === "punct") return prev.value !== ")" && prev.value !== "]" && prev.value !== "++" && prev.value !== "--";
  return false;
}

function readRegex(src, i) {
  let j = i + 1;
  let cls = false;
  while (j < src.length) {
    const c = src[j];
    if (c === "\\") {
      j += 2;
      continue;
    }
    if (c === "[") cls = true;
    else if (c === "]") cls = false;
    else if (c === "/" && !cls) {
      j += 1;
      while (j < src.length && /[a-z]/i.test(src[j])) j += 1;
      return j;
    } else if (c === "\n") return -1;
    j += 1;
  }
  return -1;
}

/**
 * Tokenise JS well enough to see assignments, calls, strings and templates.
 * Returns tokens: {type, value, parts?, from, to}.
 */
export function tokenize(src) {
  const tokens = [];
  let prev = null;

  const scanTemplate = (from) => {
    const parts = [];
    let buf = "";
    let j = from + 1;
    while (j < src.length) {
      const c = src[j];
      if (c === "\\") {
        const n = src[j + 1];
        if (n === "n") buf += "\n";
        else if (n === "t") buf += "\t";
        else if (n === "`" || n === "\\" || n === "$") buf += n;
        else buf += n ?? "";
        j += 2;
        continue;
      }
      if (c === "`") {
        parts.push({ text: buf });
        return { end: j + 1, parts };
      }
      if (c === "$" && src[j + 1] === "{") {
        parts.push({ text: buf });
        buf = "";
        const exprStart = j + 2;
        const expr = scanCode(exprStart, true);
        parts.push({ interp: true, tokens: expr.tokens });
        j = expr.end;
        continue;
      }
      buf += c;
      j += 1;
    }
    parts.push({ text: buf });
    return { end: src.length, parts };
  };

  const scanCode = (start, stopOnInterp) => {
    const local = [];
    const localPush = (tok) => {
      local.push(tok);
      if (tok.type !== "comment") prev = tok;
    };
    let j = start;
    let depth = 0;
    while (j < src.length) {
      const c = src[j];
      if (stopOnInterp && c === "}" && depth === 0) {
        return { end: j + 1, tokens: local };
      }
      if (c === "{" ) depth += 1;
      else if (c === "}") depth = Math.max(0, depth - 1);

      if (c === "/" && src[j + 1] === "/") {
        const eol = src.indexOf("\n", j);
        j = eol < 0 ? src.length : eol + 1;
        continue;
      }
      if (c === "/" && src[j + 1] === "*") {
        const end = src.indexOf("*/", j + 2);
        j = end < 0 ? src.length : end + 2;
        continue;
      }
      if (c === "'" || c === '"') {
        const q = c;
        let k = j + 1;
        let value = "";
        while (k < src.length && src[k] !== q) {
          if (src[k] === "\\") {
            value += src[k + 1] ?? "";
            k += 2;
            continue;
          }
          if (src[k] === "\n") break;
          value += src[k];
          k += 1;
        }
        localPush({ type: "string", value, from: j, to: k + 1 });
        j = k + 1;
        continue;
      }
      if (c === "`") {
        const tmpl = scanTemplate(j);
        localPush({ type: "template", parts: tmpl.parts, from: j, to: tmpl.end });
        j = tmpl.end;
        continue;
      }
      if (c === "/" && startsRegex(prev)) {
        const end = readRegex(src, j);
        if (end > 0) {
          localPush({ type: "regex", value: src.slice(j, end), from: j, to: end });
          j = end;
          continue;
        }
      }
      if (/[A-Za-z_$]/.test(c)) {
        let k = j + 1;
        while (k < src.length && /[A-Za-z0-9_$]/.test(src[k])) k += 1;
        localPush({ type: "ident", value: src.slice(j, k), from: j, to: k });
        j = k;
        continue;
      }
      if (/[0-9]/.test(c)) {
        let k = j + 1;
        while (k < src.length && /[0-9._xXa-fA-Fn]/.test(src[k])) k += 1;
        localPush({ type: "number", value: src.slice(j, k), from: j, to: k });
        j = k;
        continue;
      }
      if (/\s/.test(c)) {
        j += 1;
        continue;
      }
      let punct = null;
      for (const op of MULTI) {
        if (src.startsWith(op, j)) {
          punct = op;
          break;
        }
      }
      if (!punct) punct = c;
      localPush({ type: "punct", value: punct, from: j, to: j + punct.length });
      j += punct.length;
    }
    return { end: j, tokens: local };
  };

  tokens.push(...scanCode(0, false).tokens);
  return tokens;
}

function skipGroup(tokens, openIdx, open, close) {
  let depth = 0;
  for (let i = openIdx; i < tokens.length; i++) {
    const v = tokens[i].value;
    if (v === open) depth += 1;
    else if (v === close) {
      depth -= 1;
      if (depth === 0) return i;
    }
  }
  return tokens.length - 1;
}

function constStrings(tokens) {
  const map = new Map();
  for (let i = 0; i < tokens.length; i++) {
    if (tokens[i].type !== "ident" || (tokens[i].value !== "const" && tokens[i].value !== "let")) continue;
    const name = tokens[i + 1];
    const eq = tokens[i + 2];
    const init = tokens[i + 3];
    if (!name || name.type !== "ident" || !eq || eq.value !== "=" || !init) continue;
    if (init.type === "string") map.set(name.value, [{ kind: "text", text: init.value, at: init.from }]);
    else if (init.type === "template") map.set(name.value, [{ kind: "template", tok: init, at: init.from }]);
  }
  return map;
}

function bitsFromToken(tok, mode) {
  if (!tok) return [];
  if (tok.type === "string") {
    return mode === "html" ? extractHtmlBits(tok.value).map((text) => ({ text, at: tok.from })) : (isProse(tok.value) ? [{ text: normalizeSnippet(tok.value), at: tok.from }] : []);
  }
  if (tok.type === "template") {
    const out = [];
    for (const part of tok.parts) {
      if (part.interp) continue;
      const texts = mode === "html" ? extractHtmlBits(part.text) : (isProse(part.text) ? [normalizeSnippet(part.text)] : []);
      for (const text of texts) out.push({ text, at: tok.from });
    }
    return out;
  }
  return [];
}

function walkLiterals(tokens, mode, out, consts) {
  for (let i = 0; i < tokens.length; i++) {
    const tok = tokens[i];
    if ((tok.type === "ident" && (tok.value === "t" || tok.value === "tr")) && tokens[i + 1]?.value === "(") {
      i = skipGroup(tokens, i + 1, "(", ")");
      continue;
    }
    if (tok.type === "template") {
      out.push(...bitsFromToken(tok, mode));
      for (const part of tok.parts) {
        if (part.interp) walkLiterals(part.tokens, mode, out, consts);
      }
      continue;
    }
    if (tok.type === "string") {
      out.push(...bitsFromToken(tok, mode));
      continue;
    }
    if (tok.type === "ident" && consts.has(tok.value)) {
      for (const bit of consts.get(tok.value)) {
        if (bit.kind === "template") {
          out.push(...bitsFromToken(bit.tok, mode));
          for (const part of bit.tok.parts) {
            if (part.interp) walkLiterals(part.tokens, mode, out, consts);
          }
          continue;
        }
        const texts = mode === "html" ? extractHtmlBits(bit.text) : (isProse(bit.text) ? [normalizeSnippet(bit.text)] : []);
        for (const text of texts) out.push({ text, at: bit.at });
      }
    }
  }
}

function lineOf(src, index) {
  let line = 1;
  for (let i = 0; i < index && i < src.length; i++) if (src[i] === "\n") line += 1;
  return line;
}

export function domProblems(src, file, allow) {
  const tokens = tokenize(src);
  const consts = constStrings(tokens);
  const problems = [];
  for (let i = 0; i < tokens.length; i++) {
    const tok = tokens[i];
    if (tok.type !== "ident" || (tok.value !== "textContent" && tok.value !== "innerHTML")) continue;
    const prev = tokens[i - 1];
    if (!prev || prev.type !== "punct" || (prev.value !== "." && prev.value !== "?.")) continue;
    const eq = tokens[i + 1];
    if (!eq || (eq.value !== "=" && eq.value !== "+=")) continue;
    const mode = tok.value === "innerHTML" ? "html" : "text";
    let end = tokens.length;
    let depthP = 0;
    let depthB = 0;
    let depthK = 0;
    for (let j = i + 2; j < tokens.length; j++) {
      const v = tokens[j].value;
      if (v === "(") depthP += 1;
      else if (v === ")") depthP -= 1;
      else if (v === "[") depthB += 1;
      else if (v === "]") depthB -= 1;
      else if (v === "{") depthK += 1;
      else if (v === "}") depthK -= 1;
      else if (v === ";" && depthP <= 0 && depthB <= 0 && depthK <= 0) {
        end = j;
        break;
      }
    }
    const slice = tokens.slice(i + 2, end);
    const bits = [];
    walkLiterals(slice, mode, bits, consts);
    for (const bit of bits) {
      if (allow.has(bit.text)) continue;
      problems.push({ file, line: lineOf(src, bit.at), kind: "dom", text: bit.text });
    }
  }
  return problems;
}

function collectKeys(tokens, src, keys) {
  for (let i = 0; i < tokens.length; i++) {
    const tok = tokens[i];
    if (tok.type === "template") {
      for (const part of tok.parts) {
        if (part.interp) collectKeys(part.tokens, src, keys);
      }
    }
    if (tok.type !== "ident" || (tok.value !== "t" && tok.value !== "tr")) continue;
    if (tokens[i - 1]?.value === ".") continue;
    if (tokens[i + 1]?.value !== "(") continue;
    const arg = tokens[i + 2];
    if (!arg) continue;
    let key = null;
    if (arg.type === "string") key = arg.value;
    else if (arg.type === "template" && arg.parts.length === 1 && !arg.parts[0].interp) key = arg.parts[0].text;
    if (!key || !key.includes(".") || key.endsWith(".")) continue;
    keys.push({ key, line: lineOf(src, arg.from) });
  }
}

export function usedKeys(src) {
  const keys = [];
  collectKeys(tokenize(src), src, keys);
  return keys;
}

async function walkJs(dir, out) {
  let entries;
  try {
    entries = await readdir(dir, { withFileTypes: true });
  } catch {
    return;
  }
  for (const ent of entries) {
    if (ent.name === "node_modules") continue;
    const p = path.join(dir, ent.name);
    if (ent.isDirectory()) await walkJs(p, out);
    else if (ent.isFile() && ent.name.endsWith(".js")) out.push(p);
  }
}

const HTML_PAGES = ["web/index.html", "web/business/index.html"];
const VOID = new Set(["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track", "wbr"]);
const TEXT_ATTRS = ["title", "aria-label", "placeholder", "alt"];

function attrsOf(raw) {
  const out = new Map();
  const re = /([^\s=\/"'>]+)(?:\s*=\s*("([^"]*)"|'([^']*)'|[^\s"'>]+))?/g;
  let m;
  while ((m = re.exec(raw))) out.set(m[1].toLowerCase(), m[3] ?? m[4] ?? (m[2] || ""));
  return out;
}

function decodeEntities(s) {
  return s
    .replace(/&nbsp;/g, " ")
    .replace(/&#x27;|&#39;|&apos;/g, "'")
    .replace(/&(?:amp|lt|gt|quot|copy|middot);|&#x?[0-9a-f]+;/gi, (e) => (e === "&amp;" ? "&" : e === "&copy;" ? "\u00a9" : e === "&middot;" ? "\u00b7" : " "));
}

/** Untranslated visible text and attributes in one HTML page, plus the i18n keys it names. */
export function htmlProblems(src, file, allow) {
  const problems = [];
  const keys = [];
  const stack = []; // { tag, i18n, skip }
  const re = /<!--[\s\S]*?-->|<(script|style|noscript)\b[^>]*>[\s\S]*?<\/\1\s*>|<(\/?)([a-zA-Z][\w-]*)((?:[^>"']|"[^"]*"|'[^']*')*)>|([^<]+)/g;
  let m;
  while ((m = re.exec(src))) {
    const at = m.index;
    if (m[3] === undefined && m[5] === undefined) continue; // comment, script, style, noscript
    if (m[5] !== undefined) {
      if (stack.some((e) => e.i18n)) continue;
      const text = normalizeSnippet(decodeEntities(m[5]));
      if (isProse(text) && !allow.has(text)) problems.push({ file, line: lineOf(src, at), kind: "html-text", text });
      continue;
    }
    const closing = m[2] === "/";
    const tag = m[3].toLowerCase();
    if (closing) {
      for (let i = stack.length - 1; i >= 0; i--) {
        if (stack[i].tag === tag) { stack.length = i; break; }
      }
      continue;
    }
    const attrs = attrsOf(m[4]);
    const i18nAttr = attrs.get("data-i18n-attr") || "";
    const covered = new Set(i18nAttr.split(",").map((p) => p.split(":")[0].trim()).filter(Boolean));
    if (attrs.has("data-i18n")) keys.push({ key: attrs.get("data-i18n"), line: lineOf(src, at) });
    for (const pair of i18nAttr.split(",")) {
      const key = pair.slice(pair.indexOf(":") + 1).trim();
      if (pair.includes(":") && key) keys.push({ key, line: lineOf(src, at) });
    }
    if (tag !== "meta" && tag !== "link") {
      for (const a of TEXT_ATTRS) {
        const v = attrs.get(a);
        if (v == null || covered.has(a) || attrs.has("data-i18n")) continue;
        const text = normalizeSnippet(decodeEntities(v));
        if (isProse(text) && !allow.has(text)) problems.push({ file, line: lineOf(src, at), kind: "html-attr", text: `${a}="${text}"` });
      }
    }
    if (!VOID.has(tag) && !m[0].endsWith("/>")) stack.push({ tag, i18n: attrs.has("data-i18n") });
  }
  return { problems, keys };
}

function parseAllow(text) {
  const allow = new Set();
  for (const line of String(text || "").split("\n")) {
    const trimmed = line.trim();
    if (!trimmed || trimmed.startsWith("#")) continue;
    allow.add(normalizeSnippet(trimmed));
  }
  return allow;
}

export async function checkTree(root, { jsFiles = null } = {}) {
  const problems = [];
  const localeDir = path.join(root, "web", "locales");
  const catalogues = new Map();
  for (const id of LAUNCH) {
    const file = path.join(localeDir, `${id}.json`);
    let raw;
    try {
      raw = await readFile(file, "utf8");
    } catch {
      problems.push({ file: path.relative(root, file), line: 1, kind: "locale", text: "missing locale file" });
      continue;
    }
    let data;
    try {
      data = JSON.parse(raw);
    } catch (err) {
      problems.push({ file: path.relative(root, file), line: 1, kind: "locale", text: `invalid JSON (${err.message})` });
      continue;
    }
    if (!data || typeof data !== "object" || Array.isArray(data)) {
      problems.push({ file: path.relative(root, file), line: 1, kind: "locale", text: "catalogue is not a flat object" });
      continue;
    }
    const flat = new Map();
    for (const [k, v] of Object.entries(data)) {
      if (typeof v !== "string") {
        problems.push({ file: path.relative(root, file), line: 1, kind: "locale", text: `key ${k} is not a string` });
        continue;
      }
      if (v.trim() === "") {
        problems.push({ file: path.relative(root, file), line: 1, kind: "locale", text: `key ${k} is empty` });
      }
      flat.set(k, v);
    }
    catalogues.set(id, flat);
  }

  const en = catalogues.get("en");
  if (en) {
    for (const id of LAUNCH) {
      if (id === "en") continue;
      const other = catalogues.get(id);
      if (!other) continue;
      for (const key of en.keys()) {
        if (!other.has(key)) {
          problems.push({ file: `web/locales/${id}.json`, line: 1, kind: "missing-translation", text: key });
        }
      }
      for (const key of other.keys()) {
        if (!en.has(key)) {
          problems.push({ file: `web/locales/${id}.json`, line: 1, kind: "extra-translation", text: key });
        }
      }
    }
  }

  let allow = new Set();
  try {
    allow = parseAllow(await readFile(path.join(localeDir, "allowlist.txt"), "utf8"));
  } catch {
    allow = new Set();
  }

  const files = [];
  if (jsFiles && jsFiles.length) {
    for (const rel of jsFiles) files.push(path.isAbsolute(rel) ? rel : path.join(root, rel));
  } else {
    await walkJs(path.join(root, "web", "js"), files);
  }

  let keyUses = 0;
  let htmlCount = 0;
  for (const file of files) {
    let src;
    try {
      src = await readFile(file, "utf8");
    } catch (err) {
      problems.push({ file: path.relative(root, file), line: 1, kind: "read", text: err.message });
      continue;
    }
    const rel = path.relative(root, file);
    for (const prob of domProblems(src, rel, allow)) problems.push(prob);
    for (const use of usedKeys(src)) {
      keyUses += 1;
      if (en && !en.has(use.key)) {
        problems.push({ file: rel, line: use.line, kind: "missing-key", text: use.key });
      }
    }
  }

  for (const rel of HTML_PAGES) {
    let src;
    try {
      src = await readFile(path.join(root, rel), "utf8");
    } catch {
      continue; // fixtures and partial trees have no pages
    }
    const res = htmlProblems(src, rel, allow);
    problems.push(...res.problems);
    for (const use of res.keys) {
      keyUses += 1;
      if (en && !en.has(use.key)) problems.push({ file: rel, line: use.line, kind: "missing-key", text: use.key });
    }
    htmlCount += 1;
  }

  return {
    problems,
    htmlCount,
    localeCount: catalogues.size,
    keyCount: en ? en.size : 0,
    jsCount: files.length,
    keyUses,
  };
}

function printReport(result) {
  if (result.problems.length === 0) {
    console.log(`i18n-check: ok`);
    console.log(`  locales: ${result.localeCount}`);
    console.log(`  keys: ${result.keyCount}`);
    console.log(`  js files: ${result.jsCount}`);
    console.log(`  html pages: ${result.htmlCount}`);
    console.log(`  dotted t() keys: ${result.keyUses}`);
    return;
  }
  console.log(`i18n-check: ${result.problems.length} problem(s)`);
  const shown = result.problems.slice(0, 40);
  for (const p of shown) {
    console.log(`  [${p.kind}] ${p.file}:${p.line}: ${p.text}`);
  }
  if (result.problems.length > shown.length) {
    console.log(`  … ${result.problems.length - shown.length} more`);
  }
  const byKind = new Map();
  for (const p of result.problems) byKind.set(p.kind, (byKind.get(p.kind) || 0) + 1);
  for (const [kind, n] of byKind) console.log(`  ${kind}: ${n}`);
}

async function selfTest() {
  const root = "/tmp/terrastead-t24/self-test";
  await rm(root, { recursive: true, force: true });
  await mkdir(path.join(root, "web", "locales"), { recursive: true });
  await mkdir(path.join(root, "web", "js"), { recursive: true });
  const en = {
    "plot.count": "{n, plural, one {# plot} other {# plots}}",
    "hud.ok": "OK",
  };
  for (const id of LAUNCH) {
    await writeFile(path.join(root, "web", "locales", `${id}.json`), JSON.stringify(en, null, 2));
  }
  await writeFile(path.join(root, "web", "locales", "allowlist.txt"), "# none\n");
  await writeFile(
    path.join(root, "web", "js", "ok.js"),
    'import { t } from "./i18n.js";\nconst tdom = (k) => k;\nel.textContent = t("plot.count");\nel.innerHTML = `<b>${t("hud.ok")}</b>`;\ntdom("level").textContent = "1";\n',
  );
  const good = await checkTree(root);
  if (good.problems.length) {
    console.log("self-test: clean fixture was reported dirty");
    printReport(good);
    process.exitCode = 1;
    return;
  }
  await writeFile(
    path.join(root, "web", "js", "bad.js"),
    'el.textContent = "Hello mayor";\nel.innerHTML = `<span class="spin"></span>Auction running… ${tr("also.missing")}`;\nt("missing.key");\nconst t = (k) => document.querySelector(k);\nt("level");\n',
  );
  const hu = { ...en };
  delete hu["hud.ok"];
  await writeFile(path.join(root, "web", "locales", "hu.json"), JSON.stringify(hu));
  const bad = await checkTree(root);
  const kinds = new Set(bad.problems.map((p) => p.kind));
  const texts = bad.problems.map((p) => p.text);
  const want = ["Hello mayor", "Auction running…", "missing.key", "also.missing", "hud.ok"];
  const missing = want.filter((w) => !texts.includes(w));
  if (missing.length || !kinds.has("dom") || !kinds.has("missing-key") || !kinds.has("missing-translation")) {
    console.log("self-test: dirty fixture did not report the expected problems");
    console.log("missing snippets:", missing.join(" | ") || "(none)");
    printReport(bad);
    process.exitCode = 1;
    return;
  }
  if (texts.includes("level")) {
    console.log("self-test: undotted local t() was treated as a catalogue key");
    process.exitCode = 1;
    return;
  }
  const dirtyHtml = htmlProblems('<title>Hello</title><p data-i18n="hud.ok">OK</p><button title="Close">x</button><a aria-label="Go" data-i18n-attr="aria-label:no.such">Fly to</a><noscript>Skip me</noscript>', "t.html", new Set());
  const htmlKinds = dirtyHtml.problems.map((p) => `${p.kind}:${p.text}`).sort().join("|");
  if (htmlKinds !== 'html-attr:title="Close"|html-text:Fly to|html-text:Hello' || dirtyHtml.keys.length !== 2) {
    console.log("self-test: html scan reported", htmlKinds, dirtyHtml.keys.length);
    process.exitCode = 1;
    return;
  }
  console.log("i18n-check self-test: ok");
  console.log(`  clean fixture: 0 problems, ${good.keyCount} keys`);
  console.log(`  dirty fixture: ${bad.problems.length} problems (${[...kinds].sort().join(", ")})`);
}

async function main() {
  const args = process.argv.slice(2);
  if (args.includes("--self-test")) {
    await selfTest();
    return;
  }
  let root = DEFAULT_ROOT;
  const jsFiles = [];
  for (let i = 0; i < args.length; i++) {
    if (args[i] === "--root") root = path.resolve(args[++i]);
    else if (args[i] === "--js") jsFiles.push(args[++i]);
    else {
      console.error(`unknown argument: ${args[i]}`);
      process.exitCode = 2;
      return;
    }
  }
  const result = await checkTree(root, { jsFiles: jsFiles.length ? jsFiles : null });
  printReport(result);
  if (result.problems.length) process.exitCode = 1;
}

const invoked = process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url);
if (invoked) main();
