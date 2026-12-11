//! Weather frames.
//!
//! Channel layout matches `web/js/weather/codec.js`. Image A is cloud,
//! precipitation, temperature, and visibility. Image B is wind, precipitation
//! type, and thunder. Precipitation and visibility use the log scales from
//! that file. [`WeatherFrame::sample`] decodes the four surrounding cells
//! and bilinearly interpolates the physical values. Precipitation type is
//! nearest-neighbour; a tie breaks toward the higher index.

use std::io::Cursor;

use super::error::EconomyError;
use super::inputs::WeatherSample;

/// Longitude of column 0, degrees.
const LON0: f64 = -180.0;
/// Latitude of row 0, degrees.
const LAT0: f64 = 90.0;
/// Grid step, degrees. 1,440 columns cover a full turn without a wrap column.
const RES: f64 = 0.25;

const PRECIP_REF: f64 = 0.1;
const PRECIP_MAX: f64 = 50.0;
const VIS_REF: f64 = 50.0;
const VIS_MAX: f64 = 25_000.0;

/// One decoded hour: both PNG frames, in 8-bit RGBA.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WeatherFrame {
    width: u32,
    height: u32,
    line: usize,
    /// Image A, RGBA.
    a: Vec<u8>,
    /// Image B, RGBA.
    b: Vec<u8>,
}

impl WeatherFrame {
    /// Decodes the two frames for one valid hour.
    ///
    /// Both images must be 8-bit RGBA and the same size.
    ///
    /// # Errors
    ///
    /// [`EconomyError::Invalid`] when a PNG is not that shape.
    pub fn decode(png_a: &[u8], png_b: &[u8]) -> Result<Self, EconomyError> {
        let a = decode_rgba(png_a)?;
        let b = decode_rgba(png_b)?;
        if a.width != b.width || a.height != b.height || a.line != b.line {
            return Err(EconomyError::Invalid(String::from(
                "weather frames differ in size",
            )));
        }
        if a.width == 0 || a.height == 0 {
            return Err(EconomyError::Invalid(String::from(
                "weather frame is empty",
            )));
        }
        Ok(Self {
            width: a.width,
            height: a.height,
            line: a.line,
            a: a.pixels,
            b: b.pixels,
        })
    }

    /// Bilinear sample at `lon`, `lat` in degrees.
    ///
    /// Longitude wraps. Latitude clamps to the grid. Continuous channels are
    /// decoded at the four corners, then interpolated. Precipitation type is
    /// the nearest cell.
    #[must_use]
    pub fn sample(&self, lon: f64, lat: f64) -> WeatherSample {
        let x = self.pixel_x(lon);
        let y = self.pixel_y(lat);
        let x0 = x.floor();
        let y0 = y.floor();
        let tx = (x - x0).clamp(0.0, 1.0);
        let ty = (y - y0).clamp(0.0, 1.0);
        let x0i = floor_coord(x0);
        let y0i = floor_coord(y0);
        let x1i = x0i.wrapping_add(1) % self.width.max(1);
        let y1i = y0i.saturating_add(1).min(self.height.saturating_sub(1));
        let a00 = self.texel(&self.a, x0i, y0i);
        let a10 = self.texel(&self.a, x1i, y0i);
        let a01 = self.texel(&self.a, x0i, y1i);
        let a11 = self.texel(&self.a, x1i, y1i);
        let b00 = self.texel(&self.b, x0i, y0i);
        let b10 = self.texel(&self.b, x1i, y0i);
        let b01 = self.texel(&self.b, x0i, y1i);
        let b11 = self.texel(&self.b, x1i, y1i);
        let cloud = mix4(decode_cloud, a00[0], a10[0], a01[0], a11[0], tx, ty);
        let precip = mix4(decode_precip, a00[1], a10[1], a01[1], a11[1], tx, ty);
        let temp = mix4(decode_temp, a00[2], a10[2], a01[2], a11[2], tx, ty);
        let vis = mix4(decode_vis, a00[3], a10[3], a01[3], a11[3], tx, ty);
        let wind_u = mix4(decode_wind, b00[0], b10[0], b01[0], b11[0], tx, ty);
        let wind_v = mix4(decode_wind, b00[1], b10[1], b01[1], b11[1], tx, ty);
        let nearest = if tx < 0.5 {
            if ty < 0.5 { b00 } else { b01 }
        } else if ty < 0.5 {
            b10
        } else {
            b11
        };
        let thunder = mix4(decode_thunder, b00[3], b10[3], b01[3], b11[3], tx, ty);
        WeatherSample {
            cloud,
            precip_mm_h: precip,
            precip_type: nearest[2],
            temp_c: temp,
            wind_u_ms: wind_u,
            wind_v_ms: wind_v,
            wind_ms: wind_u.hypot(wind_v),
            thunder,
            vis_m: vis,
        }
    }

    /// Linear blend from `a` toward `b`. `t` is clamped to `0..=1`.
    ///
    /// Precipitation type switches at `t >= 0.5`. Wind speed is the speed of
    /// the blended vector, not a blend of the speeds.
    #[must_use]
    pub fn lerp(a: &WeatherSample, b: &WeatherSample, t: f64) -> WeatherSample {
        let t = if t.is_finite() {
            t.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let mix = |left: f64, right: f64| left + (right - left) * t;
        let wind_u = mix(a.wind_u_ms, b.wind_u_ms);
        let wind_v = mix(a.wind_v_ms, b.wind_v_ms);
        WeatherSample {
            cloud: mix(a.cloud, b.cloud),
            precip_mm_h: mix(a.precip_mm_h, b.precip_mm_h),
            precip_type: if t < 0.5 {
                a.precip_type
            } else {
                b.precip_type
            },
            temp_c: mix(a.temp_c, b.temp_c),
            wind_u_ms: wind_u,
            wind_v_ms: wind_v,
            wind_ms: wind_u.hypot(wind_v),
            thunder: mix(a.thunder, b.thunder),
            vis_m: mix(a.vis_m, b.vis_m),
        }
    }

    fn pixel_x(&self, lon: f64) -> f64 {
        let width = f64::from(self.width.max(1));
        let lon = if lon.is_finite() { lon } else { 0.0 };
        ((lon - LON0) / RES).rem_euclid(width)
    }

    fn pixel_y(&self, lat: f64) -> f64 {
        let max = f64::from(self.height.saturating_sub(1));
        let lat = if lat.is_finite() { lat } else { 0.0 };
        ((LAT0 - lat) / RES).clamp(0.0, max)
    }

    fn texel(&self, buf: &[u8], x: u32, y: u32) -> [u8; 4] {
        let row = usize::try_from(y).unwrap_or(0).saturating_mul(self.line);
        let col = usize::try_from(x).unwrap_or(0).saturating_mul(4);
        let start = row.saturating_add(col);
        let mut out = [0_u8; 4];
        if let Some(bytes) = buf.get(start..start + 4) {
            out.copy_from_slice(bytes);
        }
        out
    }
}

/// Cloud cover `0..=1` from an encoded byte.
#[must_use]
pub fn decode_cloud(encoded: f64) -> f64 {
    encoded / 255.0
}

/// Precipitation in mm/h from the log-scaled byte.
#[must_use]
pub fn decode_precip(encoded: f64) -> f64 {
    if encoded <= 0.0 {
        return 0.0;
    }
    let log_max = (1.0 + PRECIP_MAX / PRECIP_REF).ln();
    PRECIP_REF * ((encoded / 255.0) * log_max).exp_m1()
}

/// Temperature in °C from a byte that maps -50..=50.
#[must_use]
pub fn decode_temp(encoded: f64) -> f64 {
    (encoded / 255.0) * 100.0 - 50.0
}

/// Visibility in metres from the log-scaled byte.
#[must_use]
pub fn decode_vis(encoded: f64) -> f64 {
    let log_max = (1.0 + VIS_MAX / VIS_REF).ln();
    VIS_REF * ((encoded / 255.0) * log_max).exp_m1()
}

/// One wind component in m/s, from a byte that maps -40..=40.
#[must_use]
pub fn decode_wind(encoded: f64) -> f64 {
    (encoded / 255.0) * 80.0 - 40.0
}

/// Thunder likelihood `0..=1`.
#[must_use]
pub fn decode_thunder(encoded: f64) -> f64 {
    encoded / 255.0
}

struct RgbaImage {
    width: u32,
    height: u32,
    line: usize,
    pixels: Vec<u8>,
}

fn decode_rgba(bytes: &[u8]) -> Result<RgbaImage, EconomyError> {
    let decoder = png::Decoder::new(Cursor::new(bytes));
    let mut reader = decoder
        .read_info()
        .map_err(|err| EconomyError::Invalid(format!("weather png: {err}")))?;
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| EconomyError::Invalid(String::from("weather png is too large")))?;
    let mut pixels = vec![0_u8; size];
    let info = reader
        .next_frame(&mut pixels)
        .map_err(|err| EconomyError::Invalid(format!("weather png: {err}")))?;
    if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
        return Err(EconomyError::Invalid(String::from(
            "weather png must be 8-bit rgba",
        )));
    }
    let used = info.buffer_size();
    pixels.truncate(used);
    Ok(RgbaImage {
        width: info.width,
        height: info.height,
        line: info.line_size,
        pixels,
    })
}

fn mix4(decode: fn(f64) -> f64, a: u8, b: u8, c: u8, d: u8, tx: f64, ty: f64) -> f64 {
    let a = decode(f64::from(a));
    let b = decode(f64::from(b));
    let c = decode(f64::from(c));
    let d = decode(f64::from(d));
    let top = a * (1.0 - tx) + b * tx;
    let bottom = c * (1.0 - tx) + d * tx;
    top * (1.0 - ty) + bottom * ty
}

fn floor_coord(value: f64) -> u32 {
    if value.is_finite() && value > 0.0 {
        let truncated = value.floor();
        if truncated > f64::from(u32::MAX) {
            return u32::MAX;
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        {
            truncated as u32
        }
    } else {
        0
    }
}
