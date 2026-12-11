// WebSocket client for /rt/ws. Anonymous connections are allowed.
// Missed notifications are replayed from the API after a reconnect.
import { api } from "./api.js";
import { createSeen, jitter } from "./seen.js";

const listeners = new Map();
let backend = "pending";
let connectWanted = false;
let socket = null;
let backoff = 1000;
let hadOpened = false;
const seen = createSeen();
let watched = [];
let retryTimer = 0;
let mockOpen = false;

function emit(type, payload) {
  const set = listeners.get(type);
  if (!set) return;
  for (const cb of [...set]) {
    try { cb(payload); } catch { /* a listener bug must not break the socket */ }
  }
}

function dispatch(frame) {
  if (!frame || typeof frame.t !== "string") return;
  if (frame.t === "notify" && !seen.accept(frame)) return;
  emit(frame.t, frame);
}

/** First open: remember what the server already has, without delivering it. */
async function prime() {
  try {
    seen.prime(await api.notifications());
  } catch { /* signed out, or API down: replay falls back to unread rows */ }
}

async function replay() {
  let rows = [];
  try {
    // With no timestamp yet this fetches everything; unread rows are deduped by id below.
    rows = await api.notifications(seen.lastSeen);
  } catch {
    return;
  }
  const list = Array.isArray(rows) ? rows : [];
  for (const row of list) {
    if (row.read_at) continue;
    dispatch({
      t: "notify",
      id: row.id,
      kind: row.kind,
      payload: row.payload,
      created_at: row.created_at,
    });
  }
}

function wsUrl() {
  if (typeof location === "undefined") return "ws://localhost/rt/ws";
  const proto = location.protocol === "https:" ? "wss:" : "ws:";
  return `${proto}//${location.host}/rt/ws`;
}

function send(obj) {
  if (socket && socket.readyState === 1) socket.send(JSON.stringify(obj));
}

function sendWatch() {
  if (watched.length) send({ op: "watch", cities: watched });
}

function scheduleReconnect() {
  clearTimeout(retryTimer);
  const wait = jitter(backoff);
  backoff = Math.min(30000, backoff * 2);
  retryTimer = setTimeout(openSocket, wait);
}

function openSocket() {
  if (backend !== "live") return;
  if (socket && (socket.readyState === 0 || socket.readyState === 1)) return;
  let ws;
  try {
    ws = new WebSocket(wsUrl());
  } catch {
    scheduleReconnect();
    return;
  }
  socket = ws;
  ws.onopen = () => {
    const reconnect = hadOpened;
    hadOpened = true;
    backoff = 1000;
    emit("open", {});
    sendWatch();
    if (reconnect) void replay();
    else void prime();
  };
  ws.onmessage = (ev) => {
    let frame;
    try { frame = JSON.parse(ev.data); } catch { return; }
    if (frame && frame.t === "hello") return;
    if (frame && frame.t === "pong") return;
    dispatch(frame);
  };
  ws.onerror = () => { /* the close handler reconnects; the browser already reports the failure */ };
  ws.onclose = () => {
    if (socket === ws) socket = null;
    emit("close", {});
    if (backend === "live" && connectWanted) scheduleReconnect();
  };
}

function openMock() {
  if (mockOpen) return;
  mockOpen = true;
  hadOpened = true;
  emit("open", {});
}

function connectNow() {
  if (backend === "pending") return;
  if (backend === "mock") {
    openMock();
    return;
  }
  openSocket();
}

/**
 * `pending` holds connect() until the HUD knows whether the API is live.
 * `mock` never opens a socket. `live` uses /rt/ws.
 */
export function setBackendMode(mode) {
  if (mode !== "live" && mode !== "mock" && mode !== "pending") return;
  if (backend === "live" && mode === "mock" && socket) {
    const old = socket;
    socket = null;
    try { old.close(); } catch { /* already closed */ }
  }
  backend = mode;
  if (mode === "mock") backoff = 1000;
  if (connectWanted) connectNow();
}

/** Deliver a server frame. The mock backend and tests use this. */
export function pushRtFrame(frame) {
  dispatch(frame);
}

export const rt = {
  connect() {
    connectWanted = true;
    connectNow();
  },
  watch(cityIds) {
    const next = [];
    for (const id of cityIds || []) {
      if (id == null || next.includes(id)) continue;
      next.push(id);
      if (next.length === 9) break;
    }
    watched = next;
    sendWatch();
  },
  on(type, cb) {
    let set = listeners.get(type);
    if (!set) {
      set = new Set();
      listeners.set(type, set);
    }
    set.add(cb);
    return () => set.delete(cb);
  },
};
