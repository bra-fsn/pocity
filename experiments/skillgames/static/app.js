// Terrastead skill-games prototype client. It renders server state and sends
// moves or timestamps only: every score is computed by the server.
const $ = (s, el = document) => el.querySelector(s);
const main = $('#main');
const GAMES = {
  dash: { name: 'Delivery Dash', blurb: 'Plan the shortest round trip through seven deliveries on a street grid.', icon: '<svg width="30" height="30" viewBox="0 0 30 30" fill="none" stroke="#f4b43f" stroke-width="2"><path d="M4 22h6l4-12h8"/><circle cx="8" cy="24" r="2.5"/><circle cx="23" cy="24" r="2.5"/><path d="M22 10v10"/></svg>' },
  price: { name: 'Fair Price', blurb: 'Rents and weather of real cities. The closer your guess, the more you score.', icon: '<svg width="30" height="30" viewBox="0 0 30 30" fill="none" stroke="#38d3b2" stroke-width="2"><path d="M4 15 15 4l11 11"/><path d="M8 13v12h14V13"/><path d="M13 25v-7h4v7"/></svg>' },
  timing: { name: 'Steady Hand', blurb: 'Stop the needle on the target, five rounds, faster each time.', icon: '<svg width="30" height="30" viewBox="0 0 30 30" fill="none" stroke="#5aa2ff" stroke-width="2"><circle cx="15" cy="16" r="10"/><path d="M15 16 21 9"/><path d="M12 3h6"/></svg>' },
};
const state = { view: 'hall', me: null, lobby: null, game: null, notice: null, timer: null };

// ---- helpers -------------------------------------------------------------
const coins = (cc) => (cc / 100).toLocaleString(undefined, { maximumFractionDigits: 2 });
const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c]));
const uuid = () => (crypto.randomUUID ? crypto.randomUUID() : String(Math.random()).slice(2) + Date.now());
const fmtLeft = (ms) => { const s = Math.max(0, Math.round(ms / 1000)); return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`; };
const ERR = {
  insufficient_funds: 'Not enough coins.', stake_too_high: 'Stake is above the cap.', stake_too_low: 'Stake is below the minimum.',
  daily_loss_cap: 'Daily loss cap reached. Come back tomorrow, or play free practice.', already_entered: 'You are already in.',
  already_submitted: 'This attempt was already submitted.', too_late: 'Too late: the time limit passed.', too_fast: 'That was suspiciously fast. Take your time.',
  rate_limited: 'Slow down a little.', window_closed: 'The entry window is closed.', pair_limit: 'You two already dueled today. Try another opponent.',
  self_duel: 'You cannot accept your own duel.', key_conflict: 'Request conflict.',
};
const errText = (k) => ERR[k] || (k.startsWith('implausible') ? 'Input rejected as implausible (' + k.split('.')[1] + ').' : k.replace(/[._]/g, ' '));

async function api(method, path, body) {
  const r = await fetch('/api' + path, { method, headers: { 'content-type': 'application/json' }, body: body ? JSON.stringify(body) : undefined });
  let j = {};
  try { j = await r.json(); } catch { /* empty body */ }
  if (!r.ok) throw new Error(j.error || 'http_' + r.status);
  return j;
}
function notice(text, ok = false) { state.notice = text ? { text, ok } : null; renderNotice(); }
function renderNotice() { const n = $('#notice'); if (n) n.innerHTML = state.notice ? `<div class="msg ${state.notice.ok ? 'ok' : ''}">${esc(state.notice.text)}</div>` : ''; }
async function guarded(fn) { try { return await fn(); } catch (e) { notice(errText(e.message)); await refresh(); return null; } }

// ---- players (debug switcher) ---------------------------------------------
const loadPlayers = () => { try { return JSON.parse(localStorage.getItem('sg_players') || '[]'); } catch { return []; } };
const savePlayers = (l) => { try { localStorage.setItem('sg_players', JSON.stringify(l)); } catch { /* private mode */ } };
function setCookie(token) { document.cookie = `sg_session=${token}; path=/; SameSite=Lax; max-age=31536000`; }
function rememberMe() {
  const list = loadPlayers().filter((p) => p.token !== state.me.token);
  list.push({ token: state.me.token, name: state.me.name });
  savePlayers(list);
  const sel = $('#players');
  sel.innerHTML = list.map((p) => `<option value="${p.token}" ${p.token === state.me.token ? 'selected' : ''}>${esc(p.name)}</option>`).join('');
}
$('#players').addEventListener('change', (e) => { setCookie(e.target.value); leaveGame(); refresh(); });
$('#newPlayer').addEventListener('click', async () => {
  document.cookie = 'sg_session=; path=/; max-age=0';
  leaveGame(); await refresh();
});
document.querySelectorAll('#tabs button').forEach((b) => b.addEventListener('click', () => { leaveGame(); state.view = b.dataset.view; render(); }));

// ---- refresh / render -----------------------------------------------------
async function refresh() {
  try {
    state.me = await api('GET', '/me');
    rememberMe();
    if (state.view === 'hall') state.lobby = await api('GET', '/lobby');
    if (state.view === 'ledger') state.ledger = await api('GET', '/ledger');
  } catch (e) { notice(errText(e.message)); }
  render();
}
function renderHeader() {
  const m = state.me; if (!m) return;
  $('#balance').textContent = coins(m.balance_cc);
  $('#strip').innerHTML = `<span>Daily loss: <b>${coins(m.daily_loss_cc)} / ${coins(m.daily_loss_cap_cc)}</b></span>
    <span>Stake cap: <b>${coins(m.max_stake_cc)}</b></span><span>House cut: <b>${(m.cut_bp / 100).toFixed(1)}%</b></span>
    <span>Coins destroyed so far: <b>${coins(m.sunk_cc)}</b></span><span>In circulation: <b>${coins(m.circulating_cc)}</b></span>`;
  document.querySelectorAll('#tabs button').forEach((b) => b.classList.toggle('on', b.dataset.view === state.view));
}
function render() {
  renderHeader();
  if (state.game) return; // a game owns the stage
  if (state.view === 'hall') renderHall();
  else if (state.view === 'ledger') renderLedger();
  else renderRules();
  renderNotice();
}
setInterval(() => { if (!state.game && state.view !== 'rules') refresh(); }, 2000);

function renderHall() {
  const l = state.lobby; if (!l) { main.innerHTML = ''; return; }
  const now = l.now_ms;
  const byGame = (g) => l.tournaments.filter((t) => t.game === g);
  let h = '<div id="notice"></div><h2>Practice (free, no coins)</h2><div class="grid">';
  for (const [g, d] of Object.entries(GAMES)) {
    h += `<div class="card cabinet"><div class="ico">${d.icon}</div><h3>${d.name}</h3><p>${d.blurb}</p><button class="btn alt" data-solo="${g}">Practice for free</button></div>`;
  }
  h += '</div><h2>Tournaments (same puzzle for everyone, top three share the pool)</h2><div class="grid">';
  for (const t of l.tournaments) h += tournamentCard(t, now);
  h += '</div><h2>Duels (asynchronous, same puzzle for both)</h2><div class="grid">';
  h += `<div class="card"><b>Challenge someone</b><div class="row" style="margin-top:10px">
      <select id="duelGame">${Object.entries(GAMES).map(([g, d]) => `<option value="${g}">${d.name}</option>`).join('')}</select>
      <input id="duelStake" type="number" min="${state.me.min_stake_cc / 100}" max="${state.me.max_stake_cc / 100}" value="20" style="width:80px"> <span class="tag">coins</span>
      <button class="btn" id="duelCreate">Open duel</button></div>
      <div class="kv"><span>Winner takes</span><b>pot minus ${(state.me.cut_bp / 100).toFixed(1)}%</b><span>Same two players</span><b>once per day</b></div></div>`;
  for (const d of l.open_duels) h += duelCard(d, now);
  for (const d of l.my_duels) h += duelCard(d, now);
  h += '</div>';
  if (l.recent_tournaments.length) {
    h += '<h2>Recent tournament results</h2><div class="grid">';
    for (const t of l.recent_tournaments) h += resultCard(t);
    h += '</div>';
  }
  main.innerHTML = h;
  renderNotice();
  main.querySelectorAll('[data-solo]').forEach((b) => b.addEventListener('click', () => guarded(async () => { notice(null); runStarted(await api('POST', '/solo', { game: b.dataset.solo })); })));
  main.querySelectorAll('[data-enter]').forEach((b) => b.addEventListener('click', () => guarded(async () => {
    notice(null);
    const e = await api('POST', `/tournaments/${b.dataset.enter}/enter`, { idempotency_key: uuid() });
    runStarted(await api('POST', `/attempts/${e.attempt_id}/start`));
  })));
  main.querySelectorAll('[data-play]').forEach((b) => b.addEventListener('click', () => guarded(async () => { notice(null); runStarted(await api('POST', `/attempts/${b.dataset.play}/start`)); })));
  main.querySelectorAll('[data-accept]').forEach((b) => b.addEventListener('click', () => guarded(async () => {
    notice(null);
    const a = await api('POST', `/duels/${b.dataset.accept}/accept`, { idempotency_key: uuid() });
    runStarted(await api('POST', `/attempts/${a.attempt_id}/start`));
  })));
  $('#duelCreate')?.addEventListener('click', () => guarded(async () => {
    const stake = Math.round(parseFloat($('#duelStake').value) * 100);
    const r = await api('POST', '/duels', { game: $('#duelGame').value, stake_cc: stake, idempotency_key: uuid() });
    notice('Duel opened. Play your side now or later; the stake is held until it settles.', true);
    runStarted(await api('POST', `/attempts/${r.attempt_id}/start`));
  }));
  main.querySelectorAll('[data-verify]').forEach((b) => b.addEventListener('click', async () => {
    const ok = await verifyCommit(b.dataset.seed, b.dataset.commit);
    b.outerHTML = ok ? '<span class="ok-t">Hash matches the commitment</span>' : '<span class="bad-t">MISMATCH</span>';
  }));
}
function playBtn(kind, id, t) {
  if (!t.entered) return '';
  if (t.my_state === 'pending' || t.my_state === 'started') return `<button class="btn teal" data-play="${t.my_attempt}">${t.my_state === 'started' ? 'Resume' : 'Play'}</button>`;
  return `<span class="tag">${t.my_state === 'done' ? 'played' : 'forfeited'}</span>`;
}
function tournamentCard(t, now) {
  const left = t.closes_ms - now;
  const prev = t.preview;
  const open = t.phase === 'open';
  const action = open && !t.entered ? `<button class="btn" data-enter="${t.id}">Enter for ${coins(t.fee_cc)}</button>` : playBtn('t', t.id, t);
  return `<div class="card"><div class="row sp"><b>${GAMES[t.game].name}</b><span class="tag ${t.phase}">${open ? 'open ' + fmtLeft(left) : 'waiting for last results'}</span></div>
    <div class="kv"><span>Entry fee</span><b>${coins(t.fee_cc)}</b><span>Players</span><b>${t.players} (min ${t.min_players})</b><span>Pool</span><b>${coins(t.pool_cc)}</b>
    <span>Prizes now</span><b>${prev && prev.prizes_cc.length ? prev.prizes_cc.map(coins).join(' / ') : '-'}</b><span>House cut now</span><b>${prev ? coins(prev.cut_cc) : '0'}</b></div>
    <div class="mono">commit ${t.commit.slice(0, 24)}...</div><div class="row" style="margin-top:10px">${action}</div></div>`;
}
function duelCard(d, now) {
  const stateTag = `<span class="tag ${d.state === 'open' ? 'open' : ''}">${d.state}</span>`;
  let body = `<div class="row sp"><b>${GAMES[d.game].name} duel</b>${stateTag}</div>
    <div class="kv"><span>Stake each</span><b>${coins(d.stake_cc)}</b><span>Creator</span><b>${esc(d.creator)}</b><span>Opponent</span><b>${d.opponent ? esc(d.opponent) : 'open'}</b></div>`;
  if (d.state === 'open' && !d.mine) body += `<button class="btn" data-accept="${d.id}">Accept (${coins(d.stake_cc)})</button>`;
  if (d.mine && (d.state === 'open' || d.state === 'active')) {
    body += (d.my_state === 'pending' || d.my_state === 'started') ? `<button class="btn teal" data-play="${d.my_attempt}">${d.my_state === 'started' ? 'Resume' : 'Play your side'}</button>` : `<span class="tag">your side: ${d.my_state}</span>`;
    body += `<div class="mono">expires in ${fmtLeft(d.expires_ms - now)}</div>`;
  }
  if (d.result) {
    const r = d.result;
    body += `<div>${r.winner ? (r.you_won ? '<b class="ok-t">You won</b>' : `Winner: ${esc(r.winner)}`) : esc(r.note.replace(/_/g, ' '))} - ${r.points.creator ?? '-'} vs ${r.points.opponent ?? '-'} pts, prize ${coins(r.prize_cc)}, cut ${coins(r.cut_cc)}</div>
      <div class="mono">seed ${r.seed.slice(0, 20)}... <button class="ghost" data-verify data-seed="${r.seed}" data-commit="${d.commit}">verify</button></div>`;
  }
  return `<div class="card">${body}</div>`;
}
function resultCard(t) {
  const r = t.result;
  if (r.cancelled) return `<div class="card"><div class="row sp"><b>${GAMES[t.game].name} (${coins(t.fee_cc)})</b><span class="tag bad">cancelled</span></div><p class="mono">${esc(r.cancelled.replace(/_/g, ' '))}: every fee refunded, no cut.</p></div>`;
  return `<div class="card"><div class="row sp"><b>${GAMES[t.game].name} (${coins(t.fee_cc)})</b><span class="tag">pool ${coins(t.pool_cc)}</span></div>
    <table><tr><th>#</th><th>Player</th><th class="r">Pts</th><th class="r">Prize</th></tr>
    ${r.standings.map((s) => `<tr class="${s.you ? 'you' : ''}"><td>${s.rank}</td><td>${esc(s.name)}</td><td class="r">${s.points}</td><td class="r">${s.prize_cc ? coins(s.prize_cc) : ''}</td></tr>`).join('')}</table>
    <div class="kv"><span>Destroyed (cut + rounding)</span><b>${coins(r.cut_cc + r.rounding_cc)}</b></div>
    <div class="mono">seed ${r.seed.slice(0, 24)}... <button class="ghost" data-verify data-seed="${r.seed}" data-commit="${t.commit}">verify</button></div></div>`;
}

function renderLedger() {
  const rows = (state.ledger?.postings || []).map((p) => `<tr><td>#${p.seq}</td><td>${p.kind.replace('_', ' ')}</td><td class="r ${p.amount_cc < 0 ? 'bad-t' : 'ok-t'}">${p.amount_cc > 0 ? '+' : ''}${coins(p.amount_cc)}</td><td class="mono">${esc(p.key)}</td></tr>`).join('');
  main.innerHTML = `<div id="notice"></div><h2>Your ledger</h2><div class="card"><table><tr><th>Seq</th><th>Kind</th><th class="r">Coins</th><th>Idempotency key</th></tr>${rows}</table></div>
   <p class="mono">Every movement is a double-entry posting with a unique key; the sum of all balances in the system is ${state.me.ledger_checksum} (it must stay 0).</p>`;
}
function renderRules() {
  main.innerHTML = `<h2>Why this is a skill hall, not a casino</h2><div class="card"><ul class="list">
  <li><b>No chance decides a result.</b> Every game is a puzzle with a better and a worse answer. Same puzzle, same inputs, same score.</li>
  <li><b>Committed seeds.</b> Before play the server publishes a SHA-256 commitment to the puzzle seed. When the window closes it reveals the seed; the Verify button hashes it in your browser and compares.</li>
  <li><b>Server-side scoring.</b> Your browser sends a route, guesses or press times. It never sends a score.</li>
  <li><b>One entry per player, replay-safe.</b> Each submission carries an idempotency key; resubmitting returns the same result, a second different one is refused.</li>
  <li><b>Limits.</b> Stake cap per entry, a daily loss cap, rate limits, and the same two accounts can duel only once a day.</li>
  <li><b>The fee is a sink.</b> The house cut is destroyed, not kept. Check the strip above: coins destroyed grows, nothing else is created.</li>
  <li><b>Age gate (integration requirement).</b> The real game would require a verified age and region before this hall opens.</li></ul></div>`;
}

// ---- verification ---------------------------------------------------------
async function verifyCommit(seedHex, commit) {
  const seed = Uint8Array.from(seedHex.match(/../g).map((h) => parseInt(h, 16)));
  const pre = new TextEncoder().encode('sg-commit-v1:');
  const all = new Uint8Array(pre.length + seed.length); all.set(pre); all.set(seed, pre.length);
  const d = new Uint8Array(await crypto.subtle.digest('SHA-256', all));
  return [...d].map((b) => b.toString(16).padStart(2, '0')).join('') === commit;
}

// ---- game stage -----------------------------------------------------------
function leaveGame() { if (state.game?.stop) state.game.stop(); state.game = null; }
function backToHall() { leaveGame(); state.view = 'hall'; refresh(); }

function stageShell(s, inner) {
  main.innerHTML = `<div id="notice"></div><div class="stage"><div class="stage-head"><h3>${GAMES[s.game].name} ${s.practice ? '<span class="tag">practice</span>' : '<span class="tag closing">for coins</span>'}</h3>
    <div class="row"><span class="mono">commit ${s.commit.slice(0, 20)}...</span><b id="clock"></b></div></div><div class="bar"><i id="barfill" style="width:100%"></i></div>${inner}</div>`;
  renderNotice();
}
function startClock(s, onTimeout) {
  const t0 = performance.now();
  const total = s.limit_ms;
  const iv = setInterval(() => {
    const left = total - (performance.now() - t0);
    const c = $('#clock'); if (c) c.textContent = fmtLeft(left);
    const f = $('#barfill'); if (f) f.style.width = Math.max(0, (left / total) * 100) + '%';
    if (left <= 0) { clearInterval(iv); onTimeout?.(); }
  }, 200);
  return { t0, stop: () => clearInterval(iv) };
}

function runStarted(s) {
  leaveGame();
  state.game = { stop: null };
  const runner = { dash: runDash, price: runPrice, timing: runTiming }[s.game];
  runner(s);
}

async function submit(s, answer) {
  state.game?.stop?.();
  try {
    const r = await api('POST', `/attempts/${s.attempt_id}/submit`, { idempotency_key: uuid(), answer });
    showResult(s, r);
  } catch (e) {
    state.game = null; state.view = 'hall';
    await refresh(); notice(errText(e.message));
  }
}
function showResult(s, r) {
  let extra = '';
  if (r.practice) {
    extra += resultDetail(s.game, r.detail);
    extra += `<p class="mono">seed ${r.reveal.seed}<br>commit ${r.reveal.commit}</p><button class="btn alt" id="vbtn">Verify the commitment in this browser</button> <span id="vres"></span>`;
  } else {
    extra += '<p>Your score is locked in. The puzzle details and the standings are revealed when the window closes.</p>';
  }
  main.innerHTML = `<div id="notice"></div><div class="stage result"><div class="mono">${GAMES[s.game].name}</div><div class="big">${r.points}</div><div>points out of 1000</div>${extra}<p><button class="btn" id="back">Back to the hall</button></p></div>`;
  $('#back').addEventListener('click', backToHall);
  $('#vbtn')?.addEventListener('click', async () => { $('#vres').innerHTML = (await verifyCommit(r.reveal.seed, r.reveal.commit)) ? '<b class="ok-t">The revealed seed matches the commitment.</b>' : '<b class="bad-t">Mismatch</b>'; });
  state.game = { stop: null, done: true };
  refresh();
}
function resultDetail(game, d) {
  if (game === 'dash') return `<p>Your route: ${d.length} blocks. Best possible: <b>${d.optimum}</b>.</p>`;
  if (game === 'price') return `<table>${d.questions.map((q) => `<tr><td>true ${q.truth}</td><td>you ${q.guess}</td><td class="r">${q.points}</td></tr>`).join('')}</table>`;
  return `<table>${d.rounds.map((q, i) => `<tr><td>Round ${i + 1}</td><td>${q.pressed ? 'off by ' + (q.error * 100).toFixed(1) + '%' : 'no press'}</td><td class="r">${q.points}</td></tr>`).join('')}</table>`;
}

// ---- Delivery dash --------------------------------------------------------
function runDash(s) {
  const p = s.puzzle, C = 56, route = [];
  const blocked = new Set(p.blocked.map(([x, y]) => x + ',' + y));
  const path = (a, b) => { // BFS shortest street path for drawing
    const prev = new Map([[a.join(','), null]]); const q = [a];
    while (q.length) {
      const [x, y] = q.shift();
      if (x === b[0] && y === b[1]) break;
      for (const [dx, dy] of [[1, 0], [-1, 0], [0, 1], [0, -1]]) {
        const nx = x + dx, ny = y + dy, k = nx + ',' + ny;
        if (nx < 0 || ny < 0 || nx >= p.width || ny >= p.height || blocked.has(k) || prev.has(k)) continue;
        prev.set(k, [x, y]); q.push([nx, ny]);
      }
    }
    const out = []; let cur = b.join(',');
    while (cur) { out.push(cur.split(',').map(Number)); const pr = prev.get(cur); cur = pr ? pr.join(',') : null; }
    return out.reverse();
  };
  stageShell(s, `<div class="dash-wrap"><svg class="map" id="map" viewBox="0 0 ${p.width * C} ${p.height * C}"></svg>
    <div><p>Click the deliveries in the order you will drive them. You start and finish at the depot (D). Every block you drive counts.</p>
    <div>Route length: <b id="len">0</b> blocks</div><div class="chips" id="chips"></div>
    <div class="row"><button class="btn alt" id="undo">Undo</button><button class="btn alt" id="reset">Reset</button><button class="btn" id="go" disabled>Deliver</button></div></div></div>`);
  const draw = () => {
    let h = '';
    for (let y = 0; y < p.height; y++) for (let x = 0; x < p.width; x++) {
      const b = blocked.has(x + ',' + y);
      h += `<rect x="${x * C + 2}" y="${y * C + 2}" width="${C - 4}" height="${C - 4}" rx="${b ? 8 : 4}" fill="${b ? '#26364f' : '#16233a'}"/>`;
      if (b) h += `<rect x="${x * C + 14}" y="${y * C + 14}" width="${C - 28}" height="${C - 28}" rx="3" fill="#33465f"/>`;
    }
    let len = 0, prev = p.depot; const pts = [];
    const legs = [...route.map((i) => p.stops[i]), p.depot];
    if (route.length) for (const t of legs) { const seg = path(prev, t); len += seg.length - 1; pts.push(...seg); prev = t; }
    if (pts.length) h += `<polyline fill="none" stroke="#f4b43f" stroke-width="6" stroke-linecap="round" stroke-linejoin="round" opacity=".85" points="${pts.map(([x, y]) => `${x * C + C / 2},${y * C + C / 2}`).join(' ')}"/>`;
    h += `<g><circle cx="${p.depot[0] * C + C / 2}" cy="${p.depot[1] * C + C / 2}" r="17" fill="#38d3b2"/><text x="${p.depot[0] * C + C / 2}" y="${p.depot[1] * C + C / 2 + 5}" text-anchor="middle" font-weight="800" fill="#04241d">D</text></g>`;
    p.stops.forEach(([x, y], i) => {
      const at = route.indexOf(i);
      h += `<g class="stop" data-i="${i}"><circle cx="${x * C + C / 2}" cy="${y * C + C / 2}" r="16" fill="${at >= 0 ? '#f4b43f' : '#5aa2ff'}"/><text x="${x * C + C / 2}" y="${y * C + C / 2 + 5}" text-anchor="middle" font-weight="800" fill="#0b111b">${at >= 0 ? at + 1 : '·'}</text></g>`;
    });
    $('#map').innerHTML = h;
    $('#len').textContent = route.length ? len : 0;
    $('#chips').innerHTML = route.map((i, k) => `<span class="chip">${k + 1}</span>`).join('') || '<span class="mono">no stops chosen</span>';
    $('#go').disabled = route.length !== p.stops.length;
    $('#map').querySelectorAll('.stop').forEach((g) => g.addEventListener('click', () => { const i = +g.dataset.i; if (!route.includes(i)) { route.push(i); draw(); } }));
  };
  draw();
  $('#undo').onclick = () => { route.pop(); draw(); };
  $('#reset').onclick = () => { route.length = 0; draw(); };
  $('#go').onclick = () => submit(s, { order: route });
  const clock = startClock(s, () => submit(s, { order: route.length === p.stops.length ? route : p.stops.map((_, i) => i) }));
  state.game.stop = clock.stop;
}

// ---- Fair price -----------------------------------------------------------
function runPrice(s) {
  const qs = s.puzzle.questions;
  const toVal = (q, t) => (q.scale === 'log' ? q.lo * Math.pow(q.hi / q.lo, t) : q.lo + (q.hi - q.lo) * t);
  const toPos = (q, v) => (q.scale === 'log' ? Math.log(v / q.lo) / Math.log(q.hi / q.lo) : (v - q.lo) / (q.hi - q.lo));
  const fmt = (q, v) => (q.scale === 'log' ? Math.round(v) : Math.round(v * 10) / 10);
  stageShell(s, `<p>Estimate each value. Rents come from the game's economy formula; temperatures are typical daily highs. Closer is better, within a factor of two for rents and 8 degrees for weather.</p>
    ${qs.map((q, i) => `<div class="q"><div class="p">${i + 1}. ${esc(q.prompt)}</div><div class="ctl"><input type="range" min="0" max="1000" value="500" data-r="${i}"><div class="row"><input type="number" step="any" data-n="${i}" style="width:90px"><small>${esc(q.unit)}</small></div></div></div>`).join('')}
    <p><button class="btn" id="go">Lock in my guesses</button></p>`);
  const guesses = qs.map((q) => fmt(q, toVal(q, 0.5)));
  qs.forEach((q, i) => {
    const r = $(`[data-r="${i}"]`), n = $(`[data-n="${i}"]`);
    n.value = guesses[i];
    r.oninput = () => { guesses[i] = fmt(q, toVal(q, r.value / 1000)); n.value = guesses[i]; };
    n.oninput = () => { const v = parseFloat(n.value); if (Number.isFinite(v)) { guesses[i] = v; r.value = Math.max(0, Math.min(1000, toPos(q, Math.max(v, q.lo * 0.01)) * 1000)); } };
  });
  $('#go').onclick = () => submit(s, { guesses });
  const clock = startClock(s, () => submit(s, { guesses }));
  state.game.stop = clock.stop;
}

// ---- Steady hand ----------------------------------------------------------
function runTiming(s) {
  const p = s.puzzle, R = p.round_ms, total = R * p.rounds.length;
  stageShell(s, `<canvas id="cv" width="760" height="260"></canvas><div class="row" style="justify-content:center"><button class="btn" id="stop" style="font-size:20px;padding:12px 44px">STOP</button></div>
    <p class="mono" style="text-align:center">Press the button or Space. Rounds are fixed at ${R / 1000} s; you can press once per round. Pressing in the first ${p.min_reaction_ms} ms of a round does not count.</p>`);
  const cv = $('#cv'), g = cv.getContext('2d');
  const presses = p.rounds.map(() => null); const marks = p.rounds.map(() => null);
  const needle = (period, t) => { const ph = (t % period) / period; return ph < 0.5 ? ph * 2 : 2 - ph * 2; };
  const t0 = performance.now(); let raf = 0, finished = false;
  const press = () => {
    const t = performance.now() - t0, i = Math.floor(t / R);
    if (finished || i >= p.rounds.length || presses[i] !== null || t - i * R < p.min_reaction_ms) return;
    presses[i] = Math.round(t); marks[i] = needle(p.rounds[i].period_ms, t);
  };
  const key = (e) => { if (e.code === 'Space') { e.preventDefault(); press(); } };
  document.addEventListener('keydown', key);
  $('#stop').onclick = press;
  const frame = () => {
    const t = performance.now() - t0;
    const clock = $('#clock'); if (clock) clock.textContent = fmtLeft(total - t);
    const f = $('#barfill'); if (f) f.style.width = Math.max(0, (1 - t / total) * 100) + '%';
    if (t >= total) { finished = true; stop(); submit(s, { presses_ms: presses }); return; }
    const i = Math.floor(t / R), r = p.rounds[i];
    g.clearRect(0, 0, 760, 260);
    g.fillStyle = '#e7edf6'; g.font = '600 18px system-ui'; g.fillText(`Round ${i + 1} of ${p.rounds.length}`, 24, 34);
    const x0 = 40, w = 680, y = 120;
    g.fillStyle = '#1b2940'; g.fillRect(x0, y - 30, w, 60);
    g.fillStyle = 'rgba(56,211,178,.35)'; g.fillRect(x0 + (r.target - r.half_width) * w, y - 30, r.half_width * 2 * w, 60);
    g.fillStyle = '#38d3b2'; g.fillRect(x0 + r.target * w - 2, y - 36, 4, 72);
    if (presses[i] === null) { g.fillStyle = '#f4b43f'; g.fillRect(x0 + needle(r.period_ms, t) * w - 3, y - 40, 6, 80); }
    else { g.fillStyle = '#8fa2bf'; g.fillRect(x0 + marks[i] * w - 3, y - 40, 6, 80); g.fillStyle = '#8fa2bf'; g.font = '16px system-ui'; g.fillText('locked in, next round in ' + ((R - (t - i * R)) / 1000).toFixed(1) + ' s', 24, 200); }
    p.rounds.forEach((_, k) => { g.fillStyle = k < i ? (presses[k] !== null ? '#38d3b2' : '#ff7388') : k === i ? '#f4b43f' : '#2a3b57'; g.beginPath(); g.arc(24 + k * 26, 236, 7, 0, 7); g.fill(); });
    raf = requestAnimationFrame(frame);
  };
  const stop = () => { cancelAnimationFrame(raf); document.removeEventListener('keydown', key); };
  state.game.stop = stop;
  raf = requestAnimationFrame(frame);
}

refresh();
