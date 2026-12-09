// Minimal dependency-free Mapbox Vector Tile (v2) decoder.
//
//   decodeTile(bytes: Uint8Array) -> { [layerName]: Layer }
//   Layer   = { name, extent, features: Feature[] }
//   Feature = { type: 1|2|3, props, geom }
//
// Coordinates are Float32 pairs (x, y) normalised by the layer extent, so the
// tile square is [0,1]². y grows southwards, like the tile grid. Geometry is
// not clipped, so values slightly outside [0,1] occur (tile buffer).
//   type 1 (point):   geom = [Float32Array xy…]   (one array with all points)
//   type 2 (line):    geom = [Float32Array xy…, …] (one array per line)
//   type 3 (polygon): geom = [[outer, hole…], …]   (one entry per polygon;
//                     rings are open: the closing vertex is not repeated)

class Reader {
  constructor(buf) {
    this.buf = buf;
    this.pos = 0;
  }

  varint() {
    // Up to 53 bits are exact; MVT values larger than that do not occur.
    let b = this.buf[this.pos++];
    let v = b & 0x7f;
    if (b < 0x80) return v;
    let mul = 128;
    for (let i = 0; i < 9; i++) {
      b = this.buf[this.pos++];
      v += (b & 0x7f) * mul;
      if (b < 0x80) return v;
      mul *= 128;
    }
    return v;
  }

  skip(wire) {
    if (wire === 0) this.varint();
    else if (wire === 1) this.pos += 8;
    else if (wire === 2) this.pos += this.varint();
    else if (wire === 5) this.pos += 4;
    else throw new Error("bad wire type " + wire);
  }
}

const utf8 = new TextDecoder();

function readValue(r, end) {
  let out = null;
  while (r.pos < end) {
    const tag = r.varint();
    const field = tag >>> 3;
    const wire = tag & 7;
    if (field === 1 && wire === 2) {
      const len = r.varint();
      out = utf8.decode(r.buf.subarray(r.pos, r.pos + len));
      r.pos += len;
    } else if (field === 2 && wire === 5) {
      out = new DataView(r.buf.buffer, r.buf.byteOffset + r.pos, 4).getFloat32(0, true);
      r.pos += 4;
    } else if (field === 3 && wire === 1) {
      out = new DataView(r.buf.buffer, r.buf.byteOffset + r.pos, 8).getFloat64(0, true);
      r.pos += 8;
    } else if (field === 4 && wire === 0) {
      out = r.varint(); // int64, treated as unsigned (negatives do not occur in OSM tags)
    } else if (field === 5 && wire === 0) {
      out = r.varint();
    } else if (field === 6 && wire === 0) {
      const z = r.varint();
      out = z % 2 === 0 ? z / 2 : -(z + 1) / 2;
    } else if (field === 7 && wire === 0) {
      out = r.varint() !== 0;
    } else {
      r.skip(wire);
    }
  }
  return out;
}

function ringArea2(pts, n) {
  // Twice the signed shoelace area, y down (screen coordinates).
  let a = 0;
  for (let i = 0, j = n - 1; i < n; j = i++) {
    a += pts[j * 2] * pts[i * 2 + 1] - pts[i * 2] * pts[j * 2 + 1];
  }
  return a;
}

function decodeGeometry(buf, start, end, type, scale) {
  // Walk the command stream. `rings` collects point arrays for lines/polygons.
  const r = new Reader(buf);
  r.pos = start;
  let x = 0;
  let y = 0;
  let cur = null; // number[]
  const parts = [];
  const flush = () => {
    if (cur && cur.length) parts.push(cur);
    cur = null;
  };
  while (r.pos < end) {
    const head = r.varint();
    const cmd = head & 7;
    let count = head >>> 3;
    if (cmd === 7) {
      // ClosePath: ring end. The ring stays open (no repeated vertex).
      flush();
      continue;
    }
    while (count-- > 0) {
      const dx = r.varint();
      const dy = r.varint();
      x += dx % 2 === 0 ? dx / 2 : -(dx + 1) / 2;
      y += dy % 2 === 0 ? dy / 2 : -(dy + 1) / 2;
      if (cmd === 1) {
        if (type !== 1) flush();
        if (!cur) cur = [];
      }
      if (!cur) cur = [];
      cur.push(x * scale, y * scale);
    }
  }
  flush();

  if (type === 1) {
    const all = [];
    for (const p of parts) for (const v of p) all.push(v);
    return [Float32Array.from(all)];
  }
  if (type === 2) return parts.map((p) => Float32Array.from(p));

  // Polygons: the sign of the area separates outer rings from holes. In MVT
  // (y down) exterior rings have positive area.
  const polys = [];
  for (const p of parts) {
    const ring = Float32Array.from(p);
    const n = ring.length / 2;
    if (n < 3) continue;
    const area = ringArea2(ring, n);
    if (area === 0) continue;
    if (area > 0 || polys.length === 0) polys.push([ring]);
    else polys[polys.length - 1].push(ring);
  }
  return polys;
}

function readLayer(buf, start, end) {
  const r = new Reader(buf);
  r.pos = start;
  let name = "";
  let extent = 4096;
  const keys = [];
  const values = [];
  const featureRanges = [];
  while (r.pos < end) {
    const tag = r.varint();
    const field = tag >>> 3;
    const wire = tag & 7;
    if (wire !== 2 && !(wire === 0)) {
      r.skip(wire);
      continue;
    }
    if (field === 1 && wire === 2) {
      const len = r.varint();
      name = utf8.decode(buf.subarray(r.pos, r.pos + len));
      r.pos += len;
    } else if (field === 2 && wire === 2) {
      const len = r.varint();
      featureRanges.push([r.pos, r.pos + len]);
      r.pos += len;
    } else if (field === 3 && wire === 2) {
      const len = r.varint();
      keys.push(utf8.decode(buf.subarray(r.pos, r.pos + len)));
      r.pos += len;
    } else if (field === 4 && wire === 2) {
      const len = r.varint();
      values.push(readValue(r, r.pos + len));
    } else if (field === 5 && wire === 0) {
      extent = r.varint();
    } else {
      r.skip(wire);
    }
  }

  const scale = 1 / extent;
  const features = [];
  for (const [fs, fe] of featureRanges) {
    const fr = new Reader(buf);
    fr.pos = fs;
    let type = 0;
    let geomStart = -1;
    let geomEnd = -1;
    let tagStart = -1;
    let tagEnd = -1;
    while (fr.pos < fe) {
      const tag = fr.varint();
      const field = tag >>> 3;
      const wire = tag & 7;
      if (field === 2 && wire === 2) {
        const len = fr.varint();
        tagStart = fr.pos;
        tagEnd = fr.pos + len;
        fr.pos += len;
      } else if (field === 3 && wire === 0) {
        type = fr.varint();
      } else if (field === 4 && wire === 2) {
        const len = fr.varint();
        geomStart = fr.pos;
        geomEnd = fr.pos + len;
        fr.pos += len;
      } else {
        fr.skip(wire);
      }
    }
    if (type < 1 || type > 3 || geomStart < 0) continue;
    const props = {};
    if (tagStart >= 0) {
      const tr = new Reader(buf);
      tr.pos = tagStart;
      while (tr.pos < tagEnd) {
        const k = keys[tr.varint()];
        const v = values[tr.varint()];
        if (k !== undefined) props[k] = v;
      }
    }
    const geom = decodeGeometry(buf, geomStart, geomEnd, type, scale);
    if (!geom.length) continue;
    features.push({ type, props, geom });
  }
  return { name, extent, features };
}

// `only`: optional Set of layer names; other layers are skipped undecoded.
export function decodeTile(bytes, only) {
  const buf = bytes instanceof Uint8Array ? bytes : new Uint8Array(bytes);
  const r = new Reader(buf);
  const layers = {};
  while (r.pos < buf.length) {
    const tag = r.varint();
    const field = tag >>> 3;
    const wire = tag & 7;
    if (field === 3 && wire === 2) {
      const len = r.varint();
      if (only) {
        // the layer name is field 1 of the layer message, normally first
        const q = new Reader(buf);
        q.pos = r.pos;
        let nm = "";
        if (q.varint() === 10) {
          const l = q.varint();
          nm = utf8.decode(buf.subarray(q.pos, q.pos + l));
        }
        if (nm && !only.has(nm)) {
          r.pos += len;
          continue;
        }
      }
      const layer = readLayer(buf, r.pos, r.pos + len);
      layers[layer.name] = layer;
      r.pos += len;
    } else {
      r.skip(wire);
    }
  }
  return layers;
}
