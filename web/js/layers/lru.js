// Small least-recently-used map. Pure, so node can test it.
// Keys that carry display names, prices or the language would otherwise grow
// a cache without bound.

export function createLru(cap, onEvict = () => {}) {
  const map = new Map();
  return {
    get size() { return map.size; },
    get(key) {
      if (!map.has(key)) return undefined;
      const v = map.get(key);
      map.delete(key);
      map.set(key, v); // most recently used goes last
      return v;
    },
    set(key, value) {
      if (map.has(key)) map.delete(key);
      map.set(key, value);
      while (map.size > cap) {
        const [oldKey, old] = map.entries().next().value;
        map.delete(oldKey);
        onEvict(old, oldKey);
      }
    },
    has: (key) => map.has(key),
    clear() {
      for (const [k, v] of map) onEvict(v, k);
      map.clear();
    },
  };
}
