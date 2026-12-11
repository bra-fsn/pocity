//! Trusted-proxy handling: who the real client of a request is.
//!
//! A forwarded header is believed only when the TCP peer is itself a trusted
//! proxy. `X-Forwarded-For` is read from the right: each trusted proxy appends
//! the address it accepted the connection from, so the first hop (from the
//! right) that is not a trusted proxy is the client. Anything to its left was
//! supplied by the client and is ignored.
//!
//! An empty [`TrustedProxies`] trusts no one: the peer address is always used.

use std::fmt;
use std::net::IpAddr;

use ipnet::IpNet;
use thiserror::Error;

/// A bad token in a trusted-proxy list.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("invalid trusted proxy entry {0:?}")]
pub struct TrustedProxyError(pub String);

/// Parsed CIDR list of proxies whose forwarded headers are believed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TrustedProxies {
    nets: Vec<IpNet>,
}

impl TrustedProxies {
    /// Trusts no proxy.
    #[must_use]
    pub fn none() -> Self {
        Self::default()
    }

    /// Parses a comma-separated list of CIDRs or bare addresses. Blank input
    /// trusts no proxy.
    ///
    /// # Errors
    ///
    /// [`TrustedProxyError`] when a token is neither a CIDR nor an address.
    pub fn parse(raw: &str) -> Result<Self, TrustedProxyError> {
        let mut nets = Vec::new();
        for part in raw.split(',').map(str::trim).filter(|p| !p.is_empty()) {
            if let Ok(net) = part.parse::<IpNet>() {
                nets.push(net);
            } else if let Ok(ip) = part.parse::<IpAddr>() {
                nets.push(IpNet::from(ip));
            } else {
                return Err(TrustedProxyError(part.to_owned()));
            }
        }
        Ok(Self { nets })
    }

    /// Reads the list from the environment variable `name`. An unset or blank
    /// variable trusts no proxy.
    ///
    /// # Errors
    ///
    /// [`TrustedProxyError`] when the value does not parse.
    pub fn from_env(name: &str) -> Result<Self, TrustedProxyError> {
        Self::parse(&std::env::var(name).unwrap_or_default())
    }

    /// `true` when `ip` is inside a trusted network.
    #[must_use]
    pub fn trusts(&self, ip: IpAddr) -> bool {
        self.nets.iter().any(|net| net.contains(&ip))
    }

    /// `true` when no proxy is trusted.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.nets.is_empty()
    }
}

impl fmt::Display for TrustedProxies {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.nets.is_empty() {
            return f.write_str("none");
        }
        for (i, net) in self.nets.iter().enumerate() {
            if i > 0 {
                f.write_str(",")?;
            }
            write!(f, "{net}")?;
        }
        Ok(())
    }
}

/// The client address of a request.
///
/// - `peer` is the TCP peer. An untrusted peer is the client; headers are
///   ignored.
/// - `x_forwarded_for` is the header value; join repeated headers with `,`.
///   The rightmost hop that is not trusted wins. An unparseable hop stops the
///   walk and yields `peer`, so garbage never selects an address.
/// - When every hop is trusted (or the header is absent), `x_real_ip` is used
///   if it parses, else the leftmost hop, else `peer`.
#[must_use]
pub fn client_ip(
    peer: IpAddr,
    trusted: &TrustedProxies,
    x_forwarded_for: Option<&str>,
    x_real_ip: Option<&str>,
) -> IpAddr {
    if !trusted.trusts(peer) {
        return peer;
    }
    let mut leftmost = None;
    if let Some(chain) = x_forwarded_for {
        for hop in chain.rsplit(',') {
            let Ok(ip) = hop.trim().parse::<IpAddr>() else {
                return peer;
            };
            if !trusted.trusts(ip) {
                return ip;
            }
            leftmost = Some(ip);
        }
    }
    if let Some(ip) = x_real_ip.and_then(|text| text.trim().parse().ok()) {
        return ip;
    }
    leftmost.unwrap_or(peer)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    fn edge() -> TrustedProxies {
        TrustedProxies::parse("172.18.0.0/16, 10.0.0.5").unwrap()
    }

    #[test]
    fn parses_cidrs_and_bare_addresses() {
        let list = edge();
        assert!(list.trusts(ip("172.18.4.2")));
        assert!(list.trusts(ip("10.0.0.5")));
        assert!(!list.trusts(ip("10.0.0.6")));
        assert_eq!(list.to_string(), "172.18.0.0/16,10.0.0.5/32");
        assert!(TrustedProxies::parse("  ").unwrap().is_empty());
        assert_eq!(TrustedProxies::none().to_string(), "none");
        assert!(TrustedProxies::parse("nope").is_err());
    }

    #[test]
    fn empty_list_ignores_every_header() {
        let got = client_ip(
            ip("172.18.0.2"),
            &TrustedProxies::none(),
            Some("1.2.3.4"),
            Some("5.6.7.8"),
        );
        assert_eq!(got, ip("172.18.0.2"));
    }

    #[test]
    fn untrusted_peer_cannot_set_headers() {
        let got = client_ip(ip("203.0.113.9"), &edge(), Some("1.2.3.4"), Some("5.6.7.8"));
        assert_eq!(got, ip("203.0.113.9"));
    }

    #[test]
    fn rightmost_untrusted_hop_wins() {
        let got = client_ip(
            ip("172.18.0.2"),
            &edge(),
            Some("9.9.9.9, 198.51.100.7"),
            None,
        );
        assert_eq!(got, ip("198.51.100.7"));
    }

    #[test]
    fn trusted_hops_on_the_right_are_skipped() {
        let got = client_ip(
            ip("172.18.0.2"),
            &edge(),
            Some("9.9.9.9, 198.51.100.7, 10.0.0.5, 172.18.0.9"),
            None,
        );
        assert_eq!(got, ip("198.51.100.7"));
    }

    #[test]
    fn spoofed_leftmost_hop_is_ignored() {
        let got = client_ip(ip("172.18.0.2"), &edge(), Some("1.1.1.1, 2.2.2.2"), None);
        assert_eq!(got, ip("2.2.2.2"));
    }

    #[test]
    fn real_ip_is_used_without_a_usable_chain() {
        let got = client_ip(ip("172.18.0.2"), &edge(), None, Some(" 198.51.100.7 "));
        assert_eq!(got, ip("198.51.100.7"));
        let got = client_ip(
            ip("172.18.0.2"),
            &edge(),
            Some("10.0.0.5"),
            Some("198.51.100.7"),
        );
        assert_eq!(got, ip("198.51.100.7"));
    }

    #[test]
    fn all_trusted_chain_falls_back_to_leftmost_then_peer() {
        let got = client_ip(
            ip("172.18.0.2"),
            &edge(),
            Some("10.0.0.5, 172.18.0.9"),
            None,
        );
        assert_eq!(got, ip("10.0.0.5"));
        assert_eq!(
            client_ip(ip("172.18.0.2"), &edge(), None, None),
            ip("172.18.0.2")
        );
    }

    #[test]
    fn garbage_hop_yields_the_peer() {
        let got = client_ip(
            ip("172.18.0.2"),
            &edge(),
            Some("1.1.1.1, unknown"),
            Some("2.2.2.2"),
        );
        assert_eq!(got, ip("172.18.0.2"));
    }

    #[test]
    fn ipv6_is_handled() {
        let trusted = TrustedProxies::parse("fd00::/8").unwrap();
        let got = client_ip(ip("fd00::2"), &trusted, Some("2001:db8::1"), None);
        assert_eq!(got, ip("2001:db8::1"));
    }
}
