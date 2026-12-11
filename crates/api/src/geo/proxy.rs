//! Address classes a geolocation database can know. Trusted-proxy handling
//! lives in [`terra_core::net`].

use std::net::IpAddr;

pub use terra_core::net::{TrustedProxies, client_ip};

/// Loopback and the private ranges compose networks come from.
const PRIVATE_DEFAULTS: &str =
    "127.0.0.0/8,::1/128,10.0.0.0/8,172.16.0.0/12,192.168.0.0/16,fc00::/7";

/// Trusted proxies for the API: `API_TRUSTED_PROXIES` when set, else the
/// private ranges.
///
/// # Errors
///
/// [`terra_core::net::TrustedProxyError`] for a malformed value.
pub fn trusted_from_env() -> Result<TrustedProxies, terra_core::net::TrustedProxyError> {
    match std::env::var("API_TRUSTED_PROXIES") {
        Ok(raw) => TrustedProxies::parse(&raw),
        Err(_) => Ok(private_defaults()),
    }
}

/// Loopback and the private ranges.
#[must_use]
pub fn private_defaults() -> TrustedProxies {
    TrustedProxies::parse(PRIVATE_DEFAULTS).unwrap_or_default()
}

/// `true` for an address a geolocation database can know: not loopback,
/// private, link-local, unspecified, multicast or documentation space.
#[must_use]
pub fn is_public(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(v4) => {
            let octets = v4.octets();
            let cgnat = octets[0] == 100 && (octets[1] & 0xc0) == 64;
            !(v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_multicast()
                || v4.is_documentation()
                || cgnat)
        }
        IpAddr::V6(v6) => {
            !(v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || v6.is_unique_local()
                || v6.is_unicast_link_local())
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn private_defaults_trust_the_compose_ranges_only() {
        let trusted = private_defaults();
        assert!(trusted.trusts("172.20.0.2".parse().unwrap()));
        assert!(!trusted.trusts("203.0.113.9".parse().unwrap()));
        assert!(TrustedProxies::parse("nonsense").is_err());
    }

    #[test]
    fn private_and_special_ranges_are_not_public() {
        for ip in [
            "127.0.0.1",
            "10.0.0.5",
            "172.17.0.2",
            "192.168.1.1",
            "169.254.1.1",
            "100.64.0.1",
            "0.0.0.0",
            "::1",
            "fd00::1",
            "fe80::1",
            "::ffff:10.0.0.1",
        ] {
            assert!(!is_public(ip.parse().unwrap()), "{ip}");
        }
        assert!(is_public("8.8.8.8".parse().unwrap()));
        assert!(is_public("2001:4860:4860::8888".parse().unwrap()));
    }
}
