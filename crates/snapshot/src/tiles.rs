//! Web-mercator z14 tile indexes.
//!
//! The formulas match `web/js/coords.js`: `lonToTileX`, `latToTileY`,
//! `mercatorY`, and `tileXToLon`. A point belongs to the tile
//! `floor` of those coordinates.

/// Zoom of the snapshot tiles.
pub const ZOOM: u32 = 14;

/// Number of tiles along one axis at [`ZOOM`].
pub const TILE_COUNT: u32 = 16_384;

/// Latitude clamp used by the client (`MAX_LAT`).
pub const MAX_LAT: f64 = 85.051_128_78;

/// One z14 tile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Tile {
    /// Column, in `0..TILE_COUNT`.
    pub x: u32,
    /// Row, in `0..TILE_COUNT`. North is 0.
    pub y: u32,
}

/// Geographic edges of a tile, in degrees. The north edge is greater than the south edge.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bounds {
    /// Western edge, inclusive in the client's floor rule.
    pub west: f64,
    /// Southern edge.
    pub south: f64,
    /// Eastern edge.
    pub east: f64,
    /// Northern edge.
    pub north: f64,
}

/// Mercator Y in `0..=1`, matching `mercatorY` in `coords.js`.
#[must_use]
pub fn mercator_y(lat_deg: f64) -> f64 {
    let lat = lat_deg.clamp(-MAX_LAT, MAX_LAT).to_radians();
    let sine = lat.sin();
    (1.0 - ((1.0 + sine) / (1.0 - sine)).ln() / (2.0 * std::f64::consts::PI)) / 2.0
}

/// Inverse of [`mercator_y`], matching `latFromMercatorY`.
#[must_use]
pub fn lat_from_mercator_y(y: f64) -> f64 {
    let n = std::f64::consts::PI - 2.0 * std::f64::consts::PI * y;
    n.sinh().atan().to_degrees()
}

/// Continuous tile X, matching `lonToTileX`.
#[must_use]
pub fn lon_to_tile_x(lon: f64) -> f64 {
    ((lon + 180.0) / 360.0) * f64::from(TILE_COUNT)
}

/// Continuous tile Y, matching `latToTileY`.
#[must_use]
pub fn lat_to_tile_y(lat: f64) -> f64 {
    mercator_y(lat) * f64::from(TILE_COUNT)
}

/// Western edge of column `x`, matching `tileXToLon`.
#[must_use]
pub fn tile_x_to_lon(x: u32) -> f64 {
    (f64::from(x) / f64::from(TILE_COUNT)) * 360.0 - 180.0
}

/// Tile containing `(lon, lat)`, if it falls on the world.
#[must_use]
pub fn tile_of(lon: f64, lat: f64) -> Option<Tile> {
    if !lon.is_finite() || !lat.is_finite() {
        return None;
    }
    let x = floor_index(lon_to_tile_x(lon))?;
    let y = floor_index(lat_to_tile_y(lat))?;
    Some(Tile { x, y })
}

/// Edges of `tile`.
#[must_use]
pub fn tile_bounds(tile: Tile) -> Bounds {
    let north = lat_from_mercator_y(f64::from(tile.y) / f64::from(TILE_COUNT));
    let south = lat_from_mercator_y(f64::from(tile.y.saturating_add(1)) / f64::from(TILE_COUNT));
    Bounds {
        west: tile_x_to_lon(tile.x),
        south,
        east: tile_x_to_lon(tile.x.saturating_add(1)),
        north,
    }
}

/// `true` when `(lon, lat)` lands in `tile` under the client's floor rule.
#[must_use]
pub fn contains(tile: Tile, lon: f64, lat: f64) -> bool {
    tile_of(lon, lat) == Some(tile)
}

/// Greatest integer `i` in `0..TILE_COUNT` with `f64(i) <= value`.
///
/// Every integer in that range is exact in `f64`, so this matches `Math.floor`
/// without a narrowing cast.
fn floor_index(value: f64) -> Option<u32> {
    if !value.is_finite() || value < 0.0 || value >= f64::from(TILE_COUNT) {
        return None;
    }
    let mut lo = 0_u32;
    let mut hi = TILE_COUNT;
    while lo + 1 < hi {
        let mid = lo.midpoint(hi);
        if f64::from(mid) <= value {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    Some(lo)
}

/// Keep at most `max_points` vertices. A closed ring stays closed.
#[must_use]
pub fn cap_ring(points: Vec<[f64; 2]>, max_points: usize) -> Vec<[f64; 2]> {
    if max_points < 4 || points.len() <= max_points {
        return points;
    }
    let closed = points.first() == points.last();
    let body_len = if closed {
        points.len().saturating_sub(1)
    } else {
        points.len()
    };
    if body_len < 2 {
        return points;
    }
    let want = if closed {
        max_points.saturating_sub(1).max(2)
    } else {
        max_points.max(2)
    };
    let last = body_len - 1;
    let mut out = Vec::with_capacity(want + usize::from(closed));
    for i in 0..want {
        let idx = i.saturating_mul(last) / (want - 1);
        if let Some(point) = points.get(idx).copied() {
            out.push(point);
        }
    }
    if closed && let Some(first) = out.first().copied() {
        out.push(first);
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn matches_coords_js_golden_points() {
        let cases = [
            (19.040_236, 47.497_912, 9058_u32, 5729_u32),
            (19.05, 47.5, 9058, 5729),
            (-0.1276, 51.5072, 8186, 5448),
            (139.6917, 35.6895, 14_549, 6451),
            (-180.0, 0.0, 0, 8192),
            (179.999, 0.0, 16_383, 8192),
            (0.0, 0.0, 8192, 8192),
        ];
        for (lon, lat, x, y) in cases {
            assert_eq!(tile_of(lon, lat), Some(Tile { x, y }), "{lon},{lat}");
        }
    }

    #[test]
    fn midpoint_of_bounds_stays_in_the_tile() {
        let tile = Tile { x: 9058, y: 5729 };
        let bounds = tile_bounds(tile);
        let lon = f64::midpoint(bounds.west, bounds.east);
        let lat = f64::midpoint(bounds.south, bounds.north);
        assert_eq!(tile_of(lon, lat), Some(tile));
        assert!(bounds.north > bounds.south);
        assert!(bounds.east > bounds.west);
    }

    #[test]
    fn rejects_non_finite_coordinates() {
        assert_eq!(tile_of(f64::NAN, 0.0), None);
        assert_eq!(tile_of(0.0, f64::INFINITY), None);
    }

    #[test]
    fn cap_ring_keeps_a_closed_outline_under_64_points() {
        let mut points = Vec::new();
        for i in 0..80 {
            points.push([f64::from(i), 0.0]);
        }
        points.push(points[0]);
        let capped = cap_ring(points.clone(), 64);
        assert!(capped.len() <= 64);
        assert_eq!(capped.first(), capped.last());
        assert_eq!(capped.first(), points.first());
    }
}
