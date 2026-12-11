import { t } from "./i18n.js";
import { postJson } from "./api.js";

export function el(tag, attrs = {}, children = []) {
  const node = document.createElement(tag);
  for (const [key, value] of Object.entries(attrs)) {
    if (key === "class") node.className = value;
    else if (key.startsWith("on") && typeof value === "function") node.addEventListener(key.slice(2), value);
    else if (value !== undefined && value !== null) node.setAttribute(key, String(value));
  }
  for (const child of children) {
    node.append(child instanceof Node ? child : document.createTextNode(String(child)));
  }
  return node;
}

export function field(name, label, value = "", type = "text") {
  const input = el("input", { name, type, value });
  return { wrap: el("label", {}, [label, input]), input };
}

export function selectField(name, label, options, value) {
  const select = el("select", { name });
  for (const option of options) {
    const node = el("option", { value: option }, [option]);
    if (option === value) node.selected = true;
    select.append(node);
  }
  return { wrap: el("label", {}, [label, select]), input: select };
}

/** Server-paged table. `load` receives {q, sort, desc, offset}. */
export function table(columns, rows, state, onChange) {
  const head = el("tr", {}, columns.map((column) => {
    const button = el("button", { type: "button", onclick: () => {
      if (state.sort === column) state.desc = !state.desc;
      else { state.sort = column; state.desc = true; }
      state.offset = 0;
      onChange();
    }}, [column]);
    return el("th", {}, [button]);
  }));
  const body = rows.map((row) => el("tr", {}, columns.map((column) => {
    const value = row[column];
    const text = value === undefined || value === null ? "" : typeof value === "object" ? JSON.stringify(value) : String(value);
    const cell = el("td", {}, [text]);
    if (column.endsWith("id") || column === "plot_id" || column === "account_id") {
      cell.replaceChildren(linkFor(column, text));
    }
    return cell;
  })));
  return el("table", {}, [el("thead", {}, [head]), el("tbody", {}, body)]);
}

function linkFor(column, text) {
  if (!text) return document.createTextNode("");
  let href = "";
  if (column === "plot_id") href = `#/property/${encodeURIComponent(text)}`;
  else if (column === "account_id" || column === "id" && text.includes("-")) href = `#/players/${encodeURIComponent(text)}`;
  else if (column === "business_id") href = `#/businesses/${encodeURIComponent(text)}`;
  else if (column === "city_id") href = `#/cities/${encodeURIComponent(text)}`;
  else return document.createTextNode(text);
  return el("a", { href }, [text]);
}

export function pager(state, total, onChange) {
  const page = Math.floor(state.offset / state.limit) + 1;
  return el("div", { class: "pager" }, [
    el("button", { type: "button", class: "quiet", onclick: () => {
      state.offset = Math.max(0, state.offset - state.limit);
      onChange();
    }}, [t("previous")]),
    document.createTextNode(`${page} / ${Math.max(1, Math.ceil((total || 0) / state.limit))}`),
    el("button", { type: "button", class: "quiet", onclick: () => {
      if (state.offset + state.limit < (total || 0)) state.offset += state.limit;
      onChange();
    }}, [t("next")]),
  ]);
}

/**
 * Reason, preview, then confirm. Destructive actions require the short id.
 * `fields` is a list of {name, label, value, type}.
 */
export function actionForm(view, { title, path, fields = [], destructive = "", extra = {} }) {
  const form = el("form", { class: "card" });
  form.append(el("h2", {}, [title]));
  const inputs = {};
  for (const item of fields) {
    const built = item.options
      ? selectField(item.name, item.label, item.options, item.value ?? item.options[0])
      : field(item.name, item.label, item.value ?? "", item.type || "text");
    inputs[item.name] = built.input;
    form.append(built.wrap);
  }
  const reason = field("reason", t("reason"), "", "text");
  reason.input.required = true;
  form.append(reason.wrap);
  let typed = null;
  if (destructive) {
    typed = field("confirm_id", `${t("typeId")} (${destructive})`, "");
    form.append(typed.wrap);
  }
  const result = el("div", { class: "result" });
  const previewed = { value: false };
  form.append(el("div", { class: "actions" }, [
    el("button", { type: "button", class: "quiet", onclick: () => submit(true) }, [t("preview")]),
    el("button", { type: "button", onclick: () => submit(false) }, [t("confirm")]),
  ]));
  form.append(result);
  view.append(form);

  async function submit(preview) {
    result.replaceChildren(t("loading"));
    if (!preview && !previewed.value) {
      result.replaceChildren("Preview this action first.");
      return;
    }
    if (!preview && typed && typed.input.value.trim() !== destructive) {
      result.replaceChildren(t("typeId"));
      return;
    }
    const payload = { ...extra, reason: reason.input.value };
    for (const [name, input] of Object.entries(inputs)) {
      const raw = cast(name, input);
      if (raw === "" || raw === null) continue;
      payload[name] = raw;
    }
    try {
      const body = await postJson(path, payload, preview);
      previewed.value = preview || previewed.value;
      result.replaceChildren(renderResult(body));
    } catch (error) {
      result.replaceChildren(error.message || t("error"));
    }
  }
}

function cast(name, input) {
  const text = input.value.trim();
  if (input.type === "number") {
    return text === "" ? null : Number(text);
  }
  if (input.tagName === "SELECT" && (text === "true" || text === "false")) {
    return text === "true";
  }
  if (text.startsWith("{") || text.startsWith("[")) {
    try {
      return JSON.parse(text);
    } catch {
      return text;
    }
  }
  if (name === "value" && text !== "" && !Number.isNaN(Number(text))) {
    return Number(text);
  }
  return input.value;
}

function renderResult(body) {
  const box = el("div", {});
  box.append(el("p", {}, [body.preview ? t("preview") : body.replay ? t("replay") : t("confirm")]));
  if (body.audit_id) {
    box.append(el("a", { href: `#/audit/${body.audit_id}` }, [`${t("auditLink")} ${body.audit_id}`]));
  }
  box.append(el("pre", { class: "pretty" }, [JSON.stringify({ effects: body.effects, result: body.result, nats_error: body.nats_error }, null, 2)]));
  return box;
}

export function jsonBlock(value) {
  return el("pre", { class: "pretty" }, [JSON.stringify(value, null, 2)]);
}

export function note(text) {
  return el("p", { class: "note" }, [text]);
}
