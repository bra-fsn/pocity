//! A tiny IPv4 mmdb writer for tests. Records mimic the DB-IP City Lite

#![allow(clippy::unwrap_used)]
//! layout: `city.names.en`, `country.iso_code`, `location.{latitude,longitude}`.

/// Entry: network address, prefix length, city, country, latitude, longitude.
pub(crate) type Entry<'a> = (&'a str, u8, &'a str, &'a str, f64, f64);

const EMPTY: u32 = u32::MAX;

fn text(out: &mut Vec<u8>, value: &str) {
    assert!(value.len() < 29);
    out.push(0x40 | u8::try_from(value.len()).unwrap_or(0));
    out.extend_from_slice(value.as_bytes());
}

fn map_header(out: &mut Vec<u8>, entries: u8) {
    out.push(0xE0 | entries);
}

fn double(out: &mut Vec<u8>, value: f64) {
    out.push(0x68);
    out.extend_from_slice(&value.to_be_bytes());
}

fn uint(out: &mut Vec<u8>, kind: u8, value: u64) {
    let bytes = value.to_be_bytes();
    let skip = bytes.iter().take_while(|byte| **byte == 0).count();
    let used = &bytes[skip..];
    let size = u8::try_from(used.len()).unwrap_or(0);
    if kind == 9 {
        out.push(size);
        out.push(2);
    } else {
        out.push((kind << 5) | size);
    }
    out.extend_from_slice(used);
}

fn record(entry: &Entry<'_>) -> Vec<u8> {
    let (_, _, city, country, lat, lon) = *entry;
    let mut out = Vec::new();
    map_header(&mut out, 3);
    text(&mut out, "city");
    map_header(&mut out, 1);
    text(&mut out, "names");
    map_header(&mut out, 1);
    text(&mut out, "en");
    text(&mut out, city);
    text(&mut out, "country");
    map_header(&mut out, 1);
    text(&mut out, "iso_code");
    text(&mut out, country);
    text(&mut out, "location");
    map_header(&mut out, 2);
    text(&mut out, "latitude");
    double(&mut out, lat);
    text(&mut out, "longitude");
    double(&mut out, lon);
    out
}

/// Builds a 24-bit-record, IPv4-only database holding `entries`.
pub(crate) fn build(entries: &[Entry<'_>]) -> Vec<u8> {
    // Child values: a node index, EMPTY, or `DATA_BASE + offset`.
    const DATA_BASE: u32 = 0x8000_0000;
    let mut nodes: Vec<[u32; 2]> = vec![[EMPTY, EMPTY]];
    let mut data = Vec::new();
    for entry in entries {
        let octets: std::net::Ipv4Addr = entry.0.parse().unwrap();
        let bits = u32::from(octets);
        let offset = u32::try_from(data.len()).unwrap();
        data.extend_from_slice(&record(entry));
        let mut at = 0_usize;
        for i in 0..entry.1 {
            let side = usize::from(((bits >> (31 - u32::from(i))) & 1) as u8);
            if i + 1 == entry.1 {
                nodes[at][side] = DATA_BASE + offset;
            } else if nodes[at][side] == EMPTY {
                nodes.push([EMPTY, EMPTY]);
                nodes[at][side] = u32::try_from(nodes.len() - 1).unwrap();
                at = nodes.len() - 1;
            } else {
                at = nodes[at][side] as usize;
            }
        }
    }
    let count = u32::try_from(nodes.len()).unwrap();
    let encode = |value: u32| -> u32 {
        if value == EMPTY {
            count
        } else if value >= DATA_BASE {
            count + 16 + (value - DATA_BASE)
        } else {
            value
        }
    };
    let mut out = Vec::new();
    for node in &nodes {
        for value in node {
            out.extend_from_slice(&encode(*value).to_be_bytes()[1..]);
        }
    }
    out.extend_from_slice(&[0_u8; 16]);
    out.extend_from_slice(&data);
    out.extend_from_slice(b"\xAB\xCD\xEFMaxMind.com");
    map_header(&mut out, 9);
    text(&mut out, "node_count");
    uint(&mut out, 6, u64::from(count));
    text(&mut out, "record_size");
    uint(&mut out, 5, 24);
    text(&mut out, "ip_version");
    uint(&mut out, 5, 4);
    text(&mut out, "database_type");
    text(&mut out, "DBIP-City-Lite");
    text(&mut out, "binary_format_major_version");
    uint(&mut out, 5, 2);
    text(&mut out, "binary_format_minor_version");
    uint(&mut out, 5, 0);
    text(&mut out, "build_epoch");
    uint(&mut out, 9, 1_765_000_000);
    text(&mut out, "languages");
    out.extend_from_slice(&[0x01, 0x04]);
    text(&mut out, "en");
    text(&mut out, "description");
    map_header(&mut out, 1);
    text(&mut out, "en");
    text(&mut out, "test fixture");
    out
}
