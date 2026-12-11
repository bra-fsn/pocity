/** JSON calls to the admin API. The browser already sent Basic auth to nginx. */

function headers(mutation) {
  const value = {
    accept: "application/json",
  };
  if (mutation) {
    value["content-type"] = "application/json";
    value["x-terra-csrf"] = "1";
    value["idempotency-key"] = crypto.randomUUID();
  }
  return value;
}

export async function getJson(path) {
  const response = await fetch(path, { headers: headers(false) });
  const body = await response.json().catch(() => ({}));
  if (!response.ok) {
    const error = new Error(body?.error?.code || String(response.status));
    error.body = body;
    throw error;
  }
  return body;
}

export async function postJson(path, payload, preview) {
  const url = preview ? `${path}?preview=true` : path;
  const response = await fetch(url, {
    method: "POST",
    headers: headers(true),
    body: JSON.stringify(payload),
  });
  const body = await response.json().catch(() => ({}));
  if (!response.ok) {
    const error = new Error(body?.error?.code || String(response.status));
    error.body = body;
    throw error;
  }
  return body;
}

export function query(params) {
  const search = new URLSearchParams();
  for (const [key, value] of Object.entries(params)) {
    if (value !== undefined && value !== null && value !== "") {
      search.set(key, String(value));
    }
  }
  const text = search.toString();
  return text ? `?${text}` : "";
}
