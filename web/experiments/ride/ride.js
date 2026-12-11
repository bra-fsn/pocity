// Ride-along camera experiment (opt-in: ?exp=ride). See README.md.
// Everything is read through window.pocity; nothing in web/js/** is modified except the
// one import() hook in main.js. We (1) add a layer to the city to see the chunks,
// (2) wrap renderer.render to draw with our own perspective camera while riding,
// (3) steer the engine's own view (lon/lat/zoom) so chunks stream around the car.

import * as THREE from "/js/vendor/three.module.js";
import { dataZoomFor, latToTileY, lonToTileX, verticalScale } from "/js/coords.js";
import { clock } from "/js/clock.js";
import { VEHICLES } from "/js/layers/logic.js";
import { createCar, createNet, curvatureAhead, driveStep, kAt, latOf, lonOf, makePath, pathAt } from "./net.js";

// Tours: [lon, lat] waypoints, the first is the start. The autopilot drives them in order, 120 s in total.
const TOURS = {
  andrassy: { dur: 120, wps: [["Hosok tere", 19.0775, 47.5146], ["Oktogon", 19.0637, 47.5046], ["Deak ter", 19.0541, 47.4978], ["Chain Bridge", 19.0443, 47.4992]] },
  chain: { dur: 60, wps: [["Szechenyi ter", 19.0470, 47.5008], ["Chain Bridge", 19.0432, 47.4992], ["Clark Adam ter", 19.0395, 47.4966], ["Attila ut", 19.0270, 47.4999], ["Szell Kalman ter", 19.0258, 47.5073]] },
  hills: { dur: 60, wps: [["Huvosvolgyi ut", 19.0160, 47.5130], ["Huvosvolgyi ut 2", 19.0040, 47.5200], ["Huvosvolgy", 18.9860, 47.5300], ["Budakeszi erdo", 18.9700, 47.5420]] },
};
let WAYPOINTS = TOURS.andrassy.wps;
let TOUR_MS = 120000;
const PLACES = {
  andrassy: [19.0640, 47.5030, "Andrassy ut (Oktogon)"],
  chain: [19.0443, 47.4992, "Chain Bridge"],
  hills: [19.0100, 47.5170, "Buda hills (Huvosvolgy)"],
};

export function start(P) {
  const { renderer, scene, city, view } = P;
  const qs = new URLSearchParams(location.search);
  const RIDE_ZOOM = Number(qs.get("zoom")) || 16;
  const fogCfg = (qs.get("fog") || "60,700").split(",").map(Number);
  const net = createNet();
  const car = createCar();
  const S = { s: 1, cx: 0, cy: 0, K: 1650, m2u: 1, vs9: 0.0002, zoom: 16, lat: 47.5, lon: 19, time: 0, valid: false };
  const state = {
    active: false, mode: "chase", vehicle: "idle", // idle | follow | route | drive | tour
    labels: false, bigCrowd: false, borders: qs.get("borders") === "1", hud: true, shadows: qs.get("shadows") === "1",
    saved: null, picking: 0, pickPts: [],
  };
  const rcam = new THREE.PerspectiveCamera(62, 1, 0.1, 100);
  const orbit = { yaw: 0, pitch: 0.28, dist: 9 };
  const sm = { h: 0, init: false, pos: new THREE.Vector3(), look: new THREE.Vector3(), pitch: 0 };
  const keys = new Set();

  const groups = new Map(); // chunk key -> THREE.Group (the crowd layer parks its meshes in group.children[name=crowd])
  // ---------- layer: gives us chunks, roads, ground ----------
  city.addLayer({
    id: "ride",
    onChunk: (key, info, group) => { groups.set(key, group); net.onChunk(key, info); },
    offChunk: (key) => { groups.delete(key); net.offChunk(key); },
    update(frame) {
      S.lon = frame.lon; S.lat = frame.lat; S.zoom = frame.zoom; S.time = frame.time;
      const dz = dataZoomFor(frame.zoom);
      S.s = 2 ** (dz - 14);
      S.cx = lonToTileX(frame.lon, 14);
      S.cy = latToTileY(frame.lat, 14);
      S.K = kAt(frame.lat);
      S.m2u = S.s / S.K;
      S.vs9 = verticalScale(frame.zoom, frame.lat) / 9000;
      S.valid = true;
    },
  });

  // ---------- my cars: one instanced mesh, true size ----------
  const carGeo = buildCarGeometry();
  const carMat = new THREE.MeshLambertMaterial({ vertexColors: true, flatShading: true });
  const MAXC = 200;
  const cars = new THREE.InstancedMesh(carGeo, carMat, MAXC);
  cars.frustumCulled = false;
  cars.count = 0;
  cars.visible = false;
  scene.add(cars);
  const PAL = [0xbf2e29, 0x2a4a8c, 0x38383f, 0xdadade, 0x267361, 0xb3b8c2, 0xebb826, 0x692e73, 0xe07324, 0x598ec7];
  const _col = new THREE.Color();
  const _m = new THREE.Matrix4();
  const _q = new THREE.Quaternion();
  const _e = new THREE.Euler(0, 0, 0, "YXZ");
  const _p = new THREE.Vector3();
  const _s = new THREE.Vector3();
  let around = []; // [{it, rec, id}]
  let aroundAt = 0;
  let aroundTx = 0, aroundTy = 0;
  let followed = null;
  const pose = { tx: 0, ty: 0, y: 0, h: 0, state: 0, moving: 1 };
  let followWait = 0;

  // ---------- route / tour state ----------
  const run = { path: null, s: 0, speed: 0, lane: 1.7, wp: 0, replanAt: 0, tour: null };

  // ---------- panel ----------
  const ui = buildPanel();
  const stats = { cpuSim: 0, cpuSubmit: 0, gpuWait: 0, worstSim: 0, ft: [], last: 0, frames: 0, fps: 0, p95: 0, calls: 0, tris: 0, geos: 0, tex: 0, progs: 0, lastSec: 0, gpu: gpuName(renderer) };
  const bench = { acc: { sim: 0, sub: 0, gpu: 0, n: 0, mx: 0 }, on: false, t0: 0, samples: [], secFrames: 0, secT0: 0, secFt: [], dist0: 0, dist: 0, reached: [], result: null };

  // ---------- render wrapper ----------
  const origRender = renderer.render.bind(renderer);
  let lastT = performance.now();
  renderer.render = (sc, cam) => {
    const t0 = performance.now();
    const dt = Math.min(0.25, (t0 - lastT) / 1000);
    lastT = t0;
    if (!state.active || !S.valid) {
      origRender(sc, cam);
      return;
    }
    stats.simT = (stats.simT || 0) + dt;
    stepVehicle(dt);
    drawWorld(dt);
    const t1 = performance.now();
    origRender(sc, rcam);
    const t2 = performance.now();
    if (bench.on || qs.get("sync")) syncGpu(); // include GPU time in the frame
    const t3 = performance.now();
    stats.cpuSim = t1 - t0; stats.cpuSubmit = t2 - t1; stats.gpuWait = t3 - t2;
    if (t3 - t0 > stats.worstSim) stats.worstSim = t3 - t0;
    if (bench.on) { const a = bench.acc; a.sim += stats.cpuSim; a.sub += stats.cpuSubmit; a.gpu += stats.gpuWait; a.n++; a.mx = Math.max(a.mx, t3 - t0); }
    measure(t0, dt);
  };

  // ---------- activate / deactivate ----------
  function enter(vehicle) {
    if (!state.active) {
      state.saved = { zoom: view.zoom, pitch: view.pitch, azimuth: view.azimuth };
      state.active = true;
      view.zoom = Math.max(view.zoom, RIDE_ZOOM) > 17 ? view.zoom : RIDE_ZOOM;
      view.pitch = 1.0;
      document.body.classList.add("ride-on");
      cars.visible = true;
      sm.init = false;
    }
    state.vehicle = vehicle;
    syncUi();
  }
  function leave() {
    if (!state.active) return;
    state.active = false;
    state.vehicle = "idle";
    cars.visible = false;
    document.body.classList.remove("ride-on");
    restoreCrowd();
    if (state.saved) Object.assign(view, state.saved);
    if (bench.on) endBench(true);
    syncUi();
  }

  // ---------- vehicles ----------
  function nearestView() {
    return { tx: lonToTileX(view.lon, 14), ty: latToTileY(view.lat, 14) };
  }

  function startFollow(skip) {
    const c = nearestView();
    const list = net.carsAround(c.tx, c.ty, 300, S.K, clock.now());
    const ms = clock.now();
    let best = null, bestD = Infinity;
    for (const o of list) {
      if (skip && skip.id === o.id) continue;
      net.carPose(o, ms, pose);
      if (!pose.moving || pose.state === 2 || pose.state === 6) continue;
      if (o.it.vehicle && o.it.vehicle !== "car" && o.it.vehicle !== "van") continue;
      const d = Math.hypot(pose.tx - c.tx, pose.ty - c.ty);
      if (d < bestD) { bestD = d; best = o; }
    }
    if (!best) { toast("No moving crowd car near the view yet (chunks loading?). Try again."); return false; }
    followed = best;
    followWait = 0;
    if (state.vehicle !== "follow" || !state.active) enter("follow");
    syncUi();
    return true;
  }

  function startRoute(a, b) {
    const pts = net.route2({ x: lonToTileX(a.lon, 14), y: latToTileY(a.lat, 14) }, { x: lonToTileX(b.lon, 14), y: latToTileY(b.lat, 14) }, S.K);
    if (!pts || pts.length < 2) { toast("No road route between those points on the loaded chunks."); return false; }
    setPath(pts, 0);
    run.speed = 0; run.tour = null;
    enter("route");
    return true;
  }
  function setPath(tiles, startM) {
    run.path = makePath(tiles, S.K);
    run.s = startM;
  }

  function startDrive() {
    // put the car on the nearest road to the view centre, heading along it
    const c = nearestView();
    const near = net.nearestRoad(c.tx, c.ty, S.K, null, 3);
    if (!near) { toast("No road near the view centre yet. Wait for the chunks and retry."); return false; }
    car.tx = near.px; car.ty = near.py; car.y = near.y; car.level = near.y;
    car.h = Math.atan2(near.s.by - near.s.ay, near.s.bx - near.s.ax);
    car.v = 0; car.steer = 0; car.pitch = 0;
    enter("drive");
    return true;
  }

  function startTour(name = "andrassy") {
    const T = TOURS[name] || TOURS.andrassy;
    WAYPOINTS = T.wps;
    TOUR_MS = (Number(qs.get("dur")) || T.dur) * 1000;
    // autopilot through the Budapest waypoints, for the 2 minute measurement
    const w = WAYPOINTS[0];
    view.lon = w[1]; view.lat = w[2];
    toast("Tour: loading Hosok tere...");
    let tries = 0;
    const wait = setInterval(() => {
      tries++;
      const tx = lonToTileX(w[1], 14), ty = latToTileY(w[2], 14);
      const near = net.nearestRoad(tx, ty, S.K, null, 3);
      if (near || tries > 60) {
        clearInterval(wait);
        if (!near) return toast("Tour: roads did not load");
        car.tx = near.px; car.ty = near.py; car.y = near.y; car.level = near.y; car.v = 0;
        car.h = Math.atan2(near.s.by - near.s.ay, near.s.bx - near.s.ax);
        run.tour = { wp: 1, cruise: 22, stuck: 0, tabu: [] };
        run.path = null; run.speed = 0;
        enter("tour");
        beginBench();
      }
    }, 500);
  }

  function planToward(wp) {
    // next leg: the loaded road point closest to the waypoint, at least 120 m away, routed over the net
    const tx = car.tx, ty = car.ty;
    const goal = { tx: lonToTileX(wp[1], 14), ty: latToTileY(wp[2], 14) };
    const dGoal = Math.hypot(goal.tx - tx, goal.ty - ty) * S.K;
    if (dGoal < 70) return "arrived";
    const cand = [];
    // sample candidate nodes along a ring toward the goal
    for (let a = -1.4; a <= 1.4; a += 0.2) {
      for (const r of [160, 300, 480, 650]) {
        const base = Math.atan2(goal.ty - ty, goal.tx - tx) + a;
        const ctx = tx + (Math.cos(base) * r) / S.K;
        const cty = ty + (Math.sin(base) * r) / S.K;
        const nr = net.nearestRoad(ctx, cty, S.K, null, 2);
        if (!nr || nr.d > 40) continue;
        const dg = Math.hypot(goal.tx - nr.px, goal.ty - nr.py) * S.K;
        if (run.tour.tabu.some((t) => Math.hypot(t.x - nr.px, t.y - nr.py) * S.K < 60)) continue;
        cand.push({ nr, dg });
      }
    }
    cand.sort((p, q) => p.dg - q.dg);
    for (let i = 0; i < Math.min(8, cand.length); i++) {
      const c = cand[i];
      if (c.dg > dGoal - 20) continue;
      const pts = net.route2({ x: tx, y: ty }, { x: c.nr.px, y: c.nr.py }, S.K);
      if (pts && pts.length >= 2) {
        pts.unshift({ x: tx, y: ty });
        setPath(pts, 0);
        run.tour.tabu.push({ x: tx, y: ty });
        if (run.tour.tabu.length > 12) run.tour.tabu.shift();
        return "ok";
      }
    }
    return "stuck";
  }

  function stepVehicle(dt) {
    const K = S.K;
    if (state.vehicle === "follow") {
      if (!followed) return;
      const ms = clock.now();
      const before = { tx: car.tx, ty: car.ty };
      net.carPose(followed, ms, pose);
      if (pose.state === 2 || pose.state === 6) followWait += dt;
      else followWait = 0;
      car.tx = pose.tx; car.ty = pose.ty; car.y = pose.y; car.h = pose.h; car.pitch = Math.max(-0.3, Math.min(0.3, Math.atan(pose.slope || 0)));
      const dms = ms - (run.lastMs || ms);
      run.lastMs = ms;
      if (dms >= 8) {
        const v = (Math.hypot(car.tx - before.tx, car.ty - before.ty) * K) / (dms / 1000);
        car.v += (Math.min(v, 40) - car.v) * Math.min(1, dt * 3 + 0.02);
      }
      if (followWait > 1.5 || !net.chunkAt(car.tx, car.ty)) {
        startFollow(followed); // parked or chunk gone: next car
      }
    } else if (state.vehicle === "route" || state.vehicle === "tour") {
      if (run.tour && (!run.path || run.s >= run.path.len - 6)) {
        const wp = WAYPOINTS[Math.min(run.tour.wp, WAYPOINTS.length - 1)];
        const r = planToward(wp);
        if (r === "arrived") {
          bench.reached.push({ name: wp[0], at: Math.round((performance.now() - bench.t0) / 1000) });
          if (run.tour.wp < WAYPOINTS.length - 1) run.tour.wp++;
          else run.tour.wp = 1;
        } else if (r === "stuck") {
          run.tour.stuck++;
          run.path = null;
          car.v *= 0.9;
        }
      }
      if (run.path) {
        const vmax = run.tour ? run.tour.cruise : 12;
        const curv = curvatureAhead(run.path, run.s, 20);
        const vt = vmax * (1 - 0.75 * curv);
        const endGap = run.path.len - run.s;
        const vEnd = run.tour ? vmax : Math.sqrt(Math.max(0, 2 * 3 * endGap));
        const want = Math.min(vt, vEnd);
        run.speed += Math.max(-6 * dt, Math.min(3 * dt, want - run.speed));
        run.s += run.speed * dt;
        const o = { tx: 0, ty: 0, h: 0 };
        pathAt(run.path, run.s, o, K, run.lane);
        let dh = o.h - car.h;
        while (dh > Math.PI) dh -= 2 * Math.PI;
        while (dh < -Math.PI) dh += 2 * Math.PI;
        car.h += dh * Math.min(1, dt * 6);
        car.tx = o.tx; car.ty = o.ty;
        car.v = run.speed;
        const r = net.nearestRoad(car.tx, car.ty, K, car.level, 1);
        let y = r && r.over < 3 ? r.y : net.groundM(car.tx, car.ty);
        if (y == null) y = car.y;
        car.level = r && r.over < 3 ? r.y : y;
        const dy = y - car.y;
        car.y = y;
        car.pitch += (Math.max(-0.3, Math.min(0.3, Math.atan2(dy, Math.max(0.05, run.speed * dt)))) - car.pitch) * Math.min(1, dt * 8);
        if (!run.tour && run.s >= run.path.len - 0.5) { run.path = null; run.speed = 0; toast("Route finished"); }
      }
    } else if (state.vehicle === "drive") {
      const inp = {
        thr: keys.has("KeyW") || keys.has("ArrowUp"),
        brake: keys.has("KeyS") || keys.has("ArrowDown"),
        steer: (keys.has("KeyD") || keys.has("ArrowRight") ? 1 : 0) - (keys.has("KeyA") || keys.has("ArrowLeft") ? 1 : 0),
        boost: keys.has("ShiftLeft") || keys.has("ShiftRight"),
        hand: keys.has("Space"),
      };
      driveStep(car, inp, dt, net, K);
    }
    // the engine's view follows us so chunks and shadows stream around the car
    const lon = lonOf(car.tx), lat = latOf(car.ty);
    if (Number.isFinite(lon) && Number.isFinite(lat)) {
      view.lon = lon + (state.wob = !state.wob) * 1e-9; // tiny wobble: forces a render when parked
      view.lat = lat;
    }
  }

  // ---------- drawing ----------
  const toScene = (tx, ty, ym, out) => out.set(S.s * (tx - S.cx), ym * S.vs9, S.s * (ty - S.cy));

  function writeCar(i, tx, ty, ym, h, pitch, shape, colorIdx, hide) {
    toScene(tx, ty, ym, _p);
    _e.set(-Math.atan(Math.tan(pitch) * (S.vs9 / S.m2u)), Math.PI / 2 - h, 0, "YXZ");
    _q.setFromEuler(_e);
    const sc = hide ? 0 : S.m2u;
    _s.set(sc * shape[0], sc * shape[1], sc * shape[2]);
    _m.compose(_p, _q, _s);
    cars.setMatrixAt(i, _m);
    if (colorIdx >= 0) cars.setColorAt(i, _col.setHex(PAL[colorIdx % PAL.length]));
  }

  function refreshAround(now) {
    const d = Math.hypot(car.tx - aroundTx, car.ty - aroundTy) * S.K;
    if (now - aroundAt < 2500 && d < 60) return;
    aroundAt = now; aroundTx = car.tx; aroundTy = car.ty;
    around = net.carsAround(car.tx, car.ty, 380, S.K, clock.now()).slice(0, MAXC - 1);
    cars.userData.colorsDirty = true;
  }

  function drawWorld(dt) {
    const now = performance.now();
    refreshAround(now);
    // instance 0 is the player's/followed car
    const veh = followed && state.vehicle === "follow" ? VEHICLES[followed.it.vehicle]?.shape || [1, 1, 1] : [1, 1, 1];
    writeCar(0, car.tx, car.ty, car.y, car.h, car.pitch, veh, followed && state.vehicle === "follow" ? Math.floor(followed.it.hue * PAL.length) : 6, state.mode === "hood");
    let n = 1;
    const ms = clock.now();
    for (let i = 0; i < around.length; i++) {
      const o = around[i];
      if (state.vehicle === "follow" && followed && o.id === followed.id) continue;
      net.carPose(o, ms, pose);
      if (pose.state === 2 || pose.state === 6) continue; // parked: skip (they stay off the road anyway)
      const shape = VEHICLES[o.it.vehicle]?.shape || [1, 1, 1];
      writeCar(n, pose.tx, pose.ty, pose.y, pose.h, 0, shape, Math.floor(o.it.hue * PAL.length), false);
      n++;
    }
    cars.count = n;
    cars.instanceMatrix.needsUpdate = true;
    if (cars.instanceColor) cars.instanceColor.needsUpdate = true;

    camera(dt);
    // fog in scene units
    if (scene.fog) {
      scene.fog.near = fogCfg[0] * S.m2u;
      scene.fog.far = fogCfg[1] * S.m2u;
    }
    rcam.near = 0.25 * S.m2u;
    rcam.far = 3500 * S.m2u;
    rcam.aspect = renderer.domElement.clientWidth / Math.max(1, renderer.domElement.clientHeight);
    rcam.fov = state.mode === "hood" ? 74 : 62;
    rcam.updateProjectionMatrix();
    fixScene();
  }

  function groundScene(tx, ty) {
    const g = net.groundM(tx, ty);
    return g == null ? null : g * S.vs9;
  }

  function camera(dt) {
    const m = S.m2u;
    const fwd = { x: Math.cos(car.h), z: Math.sin(car.h) };
    const kH = 1 - Math.exp(-dt * (state.mode === "hood" ? 12 : 3.2));
    if (!sm.init) { sm.h = car.h; sm.init = true; sm.pitch = car.pitch; }
    let dh = car.h - sm.h;
    while (dh > Math.PI) dh -= 2 * Math.PI;
    while (dh < -Math.PI) dh += 2 * Math.PI;
    sm.h += dh * kH;
    sm.pitch += (car.pitch - sm.pitch) * Math.min(1, dt * 4);
    const carS = toScene(car.tx, car.ty, car.y, new THREE.Vector3());
    const sf = { x: Math.cos(sm.h), z: Math.sin(sm.h) };
    let target; // desired camera position
    const look = new THREE.Vector3();
    if (state.mode === "hood") {
      target = new THREE.Vector3(carS.x + fwd.x * 0.5 * m, carS.y + 1.3 * m, carS.z + fwd.z * 0.5 * m);
      look.set(target.x + sf.x * 30 * m, target.y + Math.tan(sm.pitch) * 30 * S.vs9 - 0.3 * m, target.z + sf.z * 30 * m);
    } else if (state.mode === "orbit") {
      const yaw = sm.h + Math.PI + orbit.yaw;
      const horiz = Math.cos(orbit.pitch) * orbit.dist;
      target = new THREE.Vector3(carS.x + Math.cos(yaw) * horiz * m, carS.y + (1.2 + Math.sin(orbit.pitch) * orbit.dist) * m, carS.z + Math.sin(yaw) * horiz * m);
      look.set(carS.x, carS.y + 1.2 * m, carS.z);
    } else {
      target = new THREE.Vector3(carS.x - sf.x * 8 * m, carS.y + 3 * m, carS.z - sf.z * 8 * m);
      look.set(carS.x + fwd.x * 4 * m, carS.y + 1.1 * m, carS.z + fwd.z * 4 * m);
    }
    // never below the ground behind the car on a hill
    if (state.mode !== "hood") {
      const gx = S.cx + target.x / S.s, gy = S.cy + target.z / S.s;
      const g = groundScene(gx, gy);
      if (g != null) target.y = Math.max(target.y, g + 1.0 * m);
    }
    // position smoothing in chase/orbit (heading already smoothed above)
    if (state.mode === "hood") sm.pos.copy(target);
    else sm.pos.lerp(target, 1 - Math.exp(-dt * 14));
    sm.look.lerp(look, 1 - Math.exp(-dt * 14));
    rcam.position.copy(sm.pos);
    rcam.up.set(0, 1, 0);
    rcam.lookAt(sm.look);
    rcam.updateMatrixWorld();
  }

  // Per-frame fix-ups on the engine's scene (after city.update, before our render).
  const isCarMat = (m) => m.fragmentShader.includes("front * dotMask");
  function eachCrowdMesh(fn) {
    for (const g of groups.values()) {
      for (const root of g.children) {
        if (root.name !== "crowd") continue;
        for (const o of root.children) {
          const mat = o.material;
          if (o.isMesh && mat && mat.isShaderMaterial && mat.uniforms?.uExag) fn(o, mat);
        }
      }
    }
  }
  let sunLight = null;
  function fixScene() {
    if (!sunLight) sunLight = scene.children.find((c) => c.isDirectionalLight);
    if (sunLight && !state.shadows) sunLight.castShadow = false;
    eachCrowdMesh((o, mat) => {
      if (!state.bigCrowd) mat.uniforms.uExag.value = 1;
      // our own cars replace the crowd's cars (true size); pedestrians and trains stay
      if (isCarMat(mat)) o.visible = state.bigCrowd;
    });
    for (const c of scene.children) {
      if (c.isGroup && c.children.some((x) => x.isSprite)) c.visible = state.labels;
    }
    // admin-border ribbons are constant-pixel-width screen-space lines: they float over the view
    for (const g of groups.values()) {
      for (const o of g.children) {
        if (o.userData.rideBorder === undefined) o.userData.rideBorder = !!(o.material?.uniforms?.uMode && o.material.uniforms.uMode.value > 0.5);
        if (o.userData.rideBorder) o.visible = state.borders;
      }
    }
  }
  function restoreCrowd() {
    eachCrowdMesh((o, mat) => { if (isCarMat(mat)) o.visible = true; });
    for (const c of scene.children) if (c.isGroup && c.children.some((x) => x.isSprite)) c.visible = true;
    for (const g of groups.values()) for (const o of g.children) if (o.userData.rideBorder) o.visible = true;
  }

  // ---------- measurement ----------
  function measure(t0, dt) {
    const t1 = performance.now();
    const ft = t1 - stats.last;
    stats.last = t1;
    if (ft > 0 && ft < 1000) {
      stats.ft.push(ft);
      if (stats.ft.length > 240) stats.ft.shift();
    }
    const inf = renderer.info;
    stats.calls = inf.render.calls; stats.tris = inf.render.triangles;
    stats.geos = inf.memory.geometries; stats.tex = inf.memory.textures; stats.progs = inf.programs?.length || 0;
    if (t1 - stats.lastSec >= 500) {
      stats.lastSec = t1;
      const a = stats.ft.slice().sort((x, y) => x - y);
      const mean = a.reduce((s, v) => s + v, 0) / (a.length || 1);
      stats.fps = a.length ? 1000 / mean : 0;
      stats.p95 = a.length ? a[Math.floor(a.length * 0.95)] : 0;
      renderUi();
    }
    if (bench.on) benchSample(t1, ft);
  }

  function beginBench() {
    Object.assign(bench, { on: true, t0: performance.now(), samples: [], reached: [], result: null, secT0: performance.now(), secFt: [], dist: 0, last: null });
    bench.lastPos = { tx: car.tx, ty: car.ty };
  }
  function benchSample(t1, ft) {
    if (ft < 1000) bench.secFt.push(ft);
    bench.dist += Math.hypot(car.tx - bench.lastPos.tx, car.ty - bench.lastPos.ty) * S.K;
    bench.lastPos = { tx: car.tx, ty: car.ty };
    if (t1 - bench.secT0 >= 1000) {
      const a = bench.secFt.slice().sort((x, y) => x - y);
      const mean = a.reduce((s, v) => s + v, 0) / (a.length || 1);
      const st = city.stats();
      bench.samples.push({
        t: Math.round((t1 - bench.t0) / 1000), fps: +(1000 / mean).toFixed(1), p95: +a[Math.floor(a.length * 0.95)].toFixed(1), max: +a[a.length - 1].toFixed(1),
        sim: +(bench.acc.sim / (bench.acc.n || 1)).toFixed(1), sub: +(bench.acc.sub / (bench.acc.n || 1)).toFixed(1), gpu: +(bench.acc.gpu / (bench.acc.n || 1)).toFixed(1),
        calls: stats.calls, tris: stats.tris, geos: stats.geos, chunks: st.chunks, loading: st.loading, kmh: Math.round(car.v * 3.6), dist: Math.round(bench.dist),
        lon: +lonOf(car.tx).toFixed(5), lat: +latOf(car.ty).toFixed(5),
      });
      bench.secT0 = t1; bench.secFt = []; bench.acc = { sim: 0, sub: 0, gpu: 0, n: 0, mx: 0 };
    }
    if (t1 - bench.t0 >= TOUR_MS) endBench(false);
  }
  function endBench(aborted) {
    bench.on = false;
    const s = bench.samples;
    const f = s.map((x) => x.fps).sort((a, b) => a - b);
    const p = s.map((x) => x.p95).sort((a, b) => a - b);
    const pct = (arr, q) => arr[Math.min(arr.length - 1, Math.floor(arr.length * q))];
    bench.result = {
      aborted, seconds: s.length, distM: Math.round(bench.dist), reached: bench.reached,
      fps: { min: f[0], p5: pct(f, 0.05), median: pct(f, 0.5), max: f[f.length - 1], mean: +(f.reduce((a, b) => a + b, 0) / (f.length || 1)).toFixed(1) },
      p95ms: { median: pct(p, 0.5), worst: p[p.length - 1] },
      calls: { min: Math.min(...s.map((x) => x.calls)), max: Math.max(...s.map((x) => x.calls)) },
      tris: { min: Math.min(...s.map((x) => x.tris)), max: Math.max(...s.map((x) => x.tris)) },
      chunks: { min: Math.min(...s.map((x) => x.chunks)), max: Math.max(...s.map((x) => x.chunks)) },
      gpu: stats.gpu, dpr: renderer.getPixelRatio(), size: [renderer.domElement.width, renderer.domElement.height],
    };
    window.rideBench = { result: bench.result, samples: s };
    console.log("rideBench", JSON.stringify(bench.result));
    toast(aborted ? "Tour aborted" : "Tour done: " + Math.round(bench.dist) + " m, median " + bench.result.fps.median + " fps");
  }

  // ---------- input ----------
  const stop = (e) => { e.stopImmediatePropagation(); e.stopPropagation(); };
  const GAME_KEYS = new Set(["KeyW", "KeyA", "KeyS", "KeyD", "ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight", "Space", "ShiftLeft", "ShiftRight", "PageUp", "PageDown", "Home", "Digit0"]);
  window.addEventListener("keydown", (e) => {
    if (e.target instanceof HTMLInputElement || e.target instanceof HTMLSelectElement) return;
    if (e.code === "KeyL" && state.active) { state.labels = !state.labels; syncUi(); stop(e); return; }
    if (!state.active) return;
    if (GAME_KEYS.has(e.code)) { keys.add(e.code); e.preventDefault(); stop(e); return; }
    let handled = true;
    switch (e.code) {
      case "Digit1": state.mode = "chase"; break;
      case "Digit2": state.mode = "hood"; break;
      case "Digit3": state.mode = "orbit"; break;
      case "KeyC": state.mode = state.mode === "chase" ? "hood" : state.mode === "hood" ? "orbit" : "chase"; break;
      case "KeyF": startFollow(); break;
      case "KeyN": startFollow(followed); break;
      case "KeyE": startDrive(); break;
      case "KeyT": startTour(); break;
      case "KeyX": state.bigCrowd = !state.bigCrowd; break;
      case "KeyH": state.shadows = !state.shadows; break;
      case "KeyB": state.borders = !state.borders; break;
      case "Escape": leave(); break;
      default: handled = false;
    }
    if (handled) { syncUi(); stop(e); }
  }, true);
  window.addEventListener("keyup", (e) => { keys.delete(e.code); if (state.active && GAME_KEYS.has(e.code)) stop(e); }, true);

  let drag = null;
  window.addEventListener("pointerdown", (e) => {
    if (e.target !== renderer.domElement) return;
    drag = { x: e.clientX, y: e.clientY, moved: 0 };
    if (state.active) stop(e);
  }, true);
  window.addEventListener("pointermove", (e) => {
    if (!drag) return;
    const dx = e.clientX - drag.x, dy = e.clientY - drag.y;
    drag.x = e.clientX; drag.y = e.clientY; drag.moved += Math.abs(dx) + Math.abs(dy);
    if (state.active) {
      orbit.yaw -= dx * 0.006;
      orbit.pitch = Math.max(0.03, Math.min(1.35, orbit.pitch + dy * 0.005));
      if (state.mode !== "orbit") { state.mode = "orbit"; syncUi(); }
      stop(e);
    } else if (state.picking) stop(e);
  }, true);
  window.addEventListener("pointerup", (e) => {
    if (!drag) return;
    const moved = drag.moved;
    drag = null;
    if (state.active) { stop(e); return; }
    if (state.picking && moved < 6) { stop(e); pickAt(e.clientX, e.clientY); }
  }, true);
  window.addEventListener("wheel", (e) => {
    if (!state.active) return;
    orbit.dist = Math.max(3, Math.min(60, orbit.dist * Math.exp(e.deltaY * 0.001)));
    if (state.mode !== "orbit") { state.mode = "orbit"; syncUi(); }
    e.preventDefault(); stop(e);
  }, { capture: true, passive: false });
  window.addEventListener("blur", () => keys.clear());

  function pickAt(cx, cy) {
    const cam = P.camera;
    const rect = renderer.domElement.getBoundingClientRect();
    const ndc = new THREE.Vector2(((cx - rect.left) / rect.width) * 2 - 1, -((cy - rect.top) / rect.height) * 2 + 1);
    const ray = new THREE.Raycaster();
    ray.setFromCamera(ndc, cam);
    const gy = cam.position.y - 120 * Math.sin(view.pitch);
    const hit = new THREE.Vector3();
    if (!ray.ray.intersectPlane(new THREE.Plane(new THREE.Vector3(0, 1, 0), -gy), hit)) return;
    const tx = S.cx + hit.x / S.s, ty = S.cy + hit.z / S.s;
    const near = net.nearestRoad(tx, ty, S.K, null, 4);
    if (!near || near.d > 60) { toast("No road near that point."); return; }
    state.pickPts.push({ lon: lonOf(near.px), lat: latOf(near.py) });
    if (state.pickPts.length === 1) toast("Start set. Click the destination.");
    else {
      const [a, b] = state.pickPts;
      state.picking = 0; state.pickPts = [];
      startRoute(a, b);
    }
    syncUi();
  }

  // ---------- UI ----------
  function buildPanel() {
    const css = document.createElement("style");
    css.textContent = `
#ride-panel{position:fixed;left:10px;bottom:10px;z-index:99999;font:12px/1.35 system-ui,sans-serif;color:#fff;background:rgba(14,22,40,.82);border-radius:10px;padding:8px 10px;max-width:330px;backdrop-filter:blur(4px)}
#ride-panel h4{margin:0 0 4px;font-size:12px;letter-spacing:.04em}
#ride-panel button{font:inherit;color:#fff;background:#2b4a86;border:0;border-radius:6px;padding:3px 7px;margin:1px;cursor:pointer}
#ride-panel button.on{background:#e08a1e}
#ride-panel .row{display:flex;flex-wrap:wrap;align-items:center;gap:2px;margin:3px 0}
#ride-panel .speed{font-size:26px;font-weight:700;font-variant-numeric:tabular-nums}
#ride-panel pre{margin:3px 0 0;font:11px/1.3 ui-monospace,monospace;white-space:pre-wrap}
#ride-toast{position:fixed;left:50%;top:14px;transform:translateX(-50%);z-index:99999;background:rgba(14,22,40,.9);color:#fff;font:13px system-ui;padding:6px 12px;border-radius:8px;display:none}
body.ride-on #hud{display:none!important}`;
    document.head.append(css);
    const el = document.createElement("div");
    el.id = "ride-panel";
    el.innerHTML = `<h4>RIDE EXPERIMENT</h4>
<div class="row" id="rp-start"><button data-a="follow">Follow crowd car (F)</button><button data-a="pick">Route A to B</button><button data-a="drive">Drive (E)</button><button data-a="tour">2 min tour (T)</button><button data-a="tour" data-t="chain">tour: bridge</button><button data-a="tour" data-t="hills">tour: hills</button></div>
<div class="row" id="rp-go">go to: <button data-p="andrassy">Andrassy</button><button data-p="chain">Chain Bridge</button><button data-p="hills">Buda hills</button></div>
<div class="row" id="rp-mode">camera: <button data-m="chase">Chase (1)</button><button data-m="hood">Hood (2)</button><button data-m="orbit">Orbit (3)</button></div>
<div class="row" id="rp-opt"><button data-a="labels">Labels (L)</button><button data-a="big">Crowd x-size (X)</button><button data-a="shadows">Shadows (H)</button><button data-a="exit">Exit (Esc)</button></div>
<div class="speed" id="rp-speed"></div><pre id="rp-stats"></pre><pre id="rp-help"></pre>`;
    document.body.append(el);
    const toastEl = document.createElement("div");
    toastEl.id = "ride-toast";
    document.body.append(toastEl);
    el.addEventListener("click", (e) => {
      const b = e.target.closest("button");
      if (!b) return;
      if (b.dataset.a === "follow") startFollow();
      else if (b.dataset.a === "pick") { state.picking = 1; state.pickPts = []; if (state.active) leave(); toast("Click the START on the map (on or near a road)."); }
      else if (b.dataset.a === "drive") startDrive();
      else if (b.dataset.a === "tour") startTour(b.dataset.t);
      else if (b.dataset.a === "labels") state.labels = !state.labels;
      else if (b.dataset.a === "big") state.bigCrowd = !state.bigCrowd;
      else if (b.dataset.a === "shadows") state.shadows = !state.shadows;
      else if (b.dataset.a === "exit") leave();
      else if (b.dataset.m) state.mode = b.dataset.m;
      else if (b.dataset.p) {
        const p = PLACES[b.dataset.p];
        if (state.active) leave();
        view.lon = p[0]; view.lat = p[1]; view.zoom = RIDE_ZOOM;
        toast("Moved to " + p[2] + ". Wait for the chunks, then press a ride button.");
      }
      syncUi();
      b.blur();
    });
    return { el, toastEl };
  }
  let toastT = 0;
  function toast(msg) {
    ui.toastEl.textContent = msg;
    ui.toastEl.style.display = "block";
    clearTimeout(toastT);
    toastT = setTimeout(() => (ui.toastEl.style.display = "none"), 3500);
  }
  function syncUi() {
    for (const b of ui.el.querySelectorAll("[data-m]")) b.classList.toggle("on", state.active && b.dataset.m === state.mode);
    const set = (a, on) => ui.el.querySelector(`[data-a="${a}"]`)?.classList.toggle("on", on);
    set("labels", state.labels); set("big", state.bigCrowd); set("shadows", state.shadows); set("pick", !!state.picking);
    set("follow", state.vehicle === "follow"); set("drive", state.vehicle === "drive"); set("tour", state.vehicle === "tour");
    const help = ui.el.querySelector("#rp-help");
    help.textContent = state.vehicle === "drive"
      ? "W/Up gas, S/Down brake+reverse, A/D steer, Space handbrake, Shift boost. Drag = orbit, wheel = zoom."
      : state.active ? "F/N next crowd car, E drive, T tour, 1/2/3 camera, drag = orbit." : "Press a button above, then ride. Esc exits.";
  }
  function renderUi() {
    ui.el.querySelector("#rp-speed").textContent = state.active ? Math.round(Math.abs(car.v) * 3.6) + " km/h" + (car.hit > 0.3 ? "  (wall)" : "") : "";
    const st = city.stats();
    const lines = [
      `fps ${stats.fps.toFixed(1)}  p95 ${stats.p95.toFixed(1)} ms  (js ${(stats.cpuSim + stats.cpuSubmit).toFixed(1)} + gpu wait ${stats.gpuWait.toFixed(1)})`,
      `calls ${stats.calls}  tris ${(stats.tris / 1000).toFixed(0)}k  geos ${stats.geos}  tex ${stats.tex}`,
      `chunks ${st.chunks} (+${st.loading} loading)  net ${net.chunkCount}  cars ${cars.count}`,
    ];
    if (bench.on) lines.push(`TOUR ${Math.round((performance.now() - bench.t0) / 1000)} s / ${TOUR_MS / 1000}  ${Math.round(bench.dist)} m  wp ${WAYPOINTS[run.tour?.wp]?.[0] ?? "-"}`);
    else if (bench.result) lines.push(`tour: median ${bench.result.fps.median} fps, p5 ${bench.result.fps.p5}, ${bench.result.distM} m`);
    ui.el.querySelector("#rp-stats").textContent = lines.join("\n");
  }
  syncUi();

  // debugging handles
  window.ride = { rcam, sm, state, car, net, S, stats, bench, enter, leave, startFollow, startDrive, startTour, startRoute, keys, orbit, run, cars, toast };
  console.log("ride experiment ready: GPU", stats.gpu);
}

const _px = new Uint8Array(4);
let _gl = null;
// gl.finish() does not block in Chrome; a 1-pixel readPixels does, so the frame time includes the GPU.
function syncGpu() {
  _gl = _gl || document.querySelector("#view").getContext("webgl2") || document.querySelector("#view").getContext("webgl");
  _gl.readPixels(0, 0, 1, 1, _gl.RGBA, _gl.UNSIGNED_BYTE, _px);
}

function gpuName(renderer) {
  try {
    const gl = renderer.getContext();
    const ext = gl.getExtension("WEBGL_debug_renderer_info");
    return ext ? gl.getParameter(ext.UNMASKED_RENDERER_WEBGL) : gl.getParameter(gl.RENDERER);
  } catch {
    return "?";
  }
}

// A box car, 1.8 x 1.4 x 4.2 m, z forward. Vertex colours: white body (tinted per instance), dark glass/wheels.
function buildCarGeometry() {
  const parts = [];
  const box = (w, h, l, x, y, z, c) => {
    const g = new THREE.BoxGeometry(w, h, l).toNonIndexed();
    g.translate(x, y, z);
    parts.push([g, c]);
  };
  box(1.8, 0.62, 4.2, 0, 0.62, 0, [1, 1, 1]); // body
  box(1.56, 0.5, 2.1, 0, 1.18, -0.2, [0.16, 0.2, 0.26]); // glass band
  box(1.6, 0.06, 2.0, 0, 1.46, -0.2, [0.92, 0.92, 0.92]); // roof
  for (const sx of [-1, 1]) for (const z of [-1.3, 1.3]) box(0.22, 0.6, 0.6, sx * 0.88, 0.3, z, [0.08, 0.08, 0.09]); // wheels
  box(1.7, 0.18, 0.1, 0, 0.7, 2.1, [1, 0.96, 0.7]); // headlights
  box(1.7, 0.18, 0.1, 0, 0.7, -2.1, [0.9, 0.1, 0.1]); // tail lights
  let n = 0;
  for (const [g] of parts) n += g.attributes.position.count;
  const pos = new Float32Array(n * 3), nor = new Float32Array(n * 3), col = new Float32Array(n * 3);
  let o = 0;
  for (const [g, c] of parts) {
    const p = g.attributes.position, nn = g.attributes.normal;
    for (let i = 0; i < p.count; i++, o++) {
      pos.set([p.getX(i), p.getY(i), p.getZ(i)], o * 3);
      nor.set([nn.getX(i), nn.getY(i), nn.getZ(i)], o * 3);
      col.set(c, o * 3);
    }
  }
  const geo = new THREE.BufferGeometry();
  geo.setAttribute("position", new THREE.BufferAttribute(pos, 3));
  geo.setAttribute("normal", new THREE.BufferAttribute(nor, 3));
  geo.setAttribute("color", new THREE.BufferAttribute(col, 3));
  return geo;
}
