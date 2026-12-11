//! `GET /geo`: the visitor's approximate location, from the IP database.
//!
//! The address is read from the TCP peer, or from `X-Real-IP` when the peer
//! is a trusted proxy. It is never logged, stored or sent anywhere.

use std::net::{IpAddr, SocketAddr};

use axum::Json;
use axum::extract::{ConnectInfo, Extension, State};
use axum::http::{HeaderMap, HeaderValue, header};
use axum::response::IntoResponse;
use serde::Serialize;

use crate::geo::{Place, client_ip, is_public};
use crate::state::AppState;

pub(crate) fn router() -> axum::Router<AppState> {
    axum::Router::new().route("/geo", axum::routing::get(geo))
}

/// All values of a header, joined with `,`.
fn header_text(headers: &HeaderMap, name: &str) -> Option<String> {
    let values: Vec<&str> = headers
        .get_all(name)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .collect();
    if values.is_empty() {
        None
    } else {
        Some(values.join(","))
    }
}

#[derive(Debug, Serialize)]
struct GeoBody {
    lon: f64,
    lat: f64,
    city: String,
    country: String,
    source: &'static str,
}

async fn geo(
    State(state): State<AppState>,
    headers: HeaderMap,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
) -> impl IntoResponse {
    state.geo.db.refresh().await;
    let peer_ip = peer.map(|Extension(ConnectInfo(addr))| addr.ip());
    let found = peer_ip
        .map(|peer| {
            let forwarded = header_text(&headers, "x-forwarded-for");
            let real = header_text(&headers, "x-real-ip");
            client_ip(
                peer,
                &state.geo.trusted,
                forwarded.as_deref(),
                real.as_deref(),
            )
        })
        .filter(|ip: &IpAddr| is_public(*ip))
        .and_then(|ip| state.geo.db.lookup(ip));
    let (place, source) = match found {
        Some(place) => (place, "ip"),
        None => (
            Place::featured(&state.config.current().bundle().features.featured_city),
            "featured",
        ),
    };
    ::metrics::counter!("terra_geo_requests_total", "source" => source).increment(1);
    (
        [(
            header::CACHE_CONTROL,
            HeaderValue::from_static("private, max-age=3600"),
        )],
        Json(GeoBody {
            lon: place.lon,
            lat: place.lat,
            city: place.city,
            country: place.country,
            source,
        }),
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use axum::body::Body;
    use axum::http::{Request, StatusCode, header};
    use serde_json::Value;

    use crate::geo::{Geo, GeoDb, testdb};
    use crate::state::{AppState, MailCapture};

    async fn app_with_db() -> (AppState, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("city.mmdb");
        std::fs::write(
            &path,
            testdb::build(&[("81.2.69.0", 24, "London", "GB", 51.5142, -0.0931)]),
        )
        .unwrap();
        let mut state =
            AppState::for_tests("postgres://x:x@127.0.0.1:1/x", MailCapture::default()).unwrap();
        state.geo = Geo {
            db: GeoDb::open(&path).await,
            trusted: crate::geo::private_defaults(),
        };
        (state, dir)
    }

    fn request(real_ip: Option<&str>, peer: &str) -> Request<Body> {
        let mut builder = Request::builder().uri("/api/v1/geo");
        if let Some(ip) = real_ip {
            builder = builder.header("x-real-ip", ip);
        }
        let mut req = builder.body(Body::empty()).unwrap();
        let addr: std::net::SocketAddr = format!("{peer}:4000").parse().unwrap();
        req.extensions_mut()
            .insert(axum::extract::ConnectInfo(addr));
        req
    }

    async fn get(state: &AppState, req: Request<Body>) -> (Value, String) {
        let response = tower::ServiceExt::oneshot(crate::app(state.clone()), req)
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let cache = response
            .headers()
            .get(header::CACHE_CONTROL)
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        let bytes = http_body_util::BodyExt::collect(response.into_body())
            .await
            .unwrap()
            .to_bytes();
        (serde_json::from_slice(&bytes).unwrap(), cache)
    }

    #[tokio::test]
    async fn fixture_ip_returns_its_city_rounded() {
        let (state, _dir) = app_with_db().await;
        let (body, cache) = get(&state, request(Some("81.2.69.160"), "172.20.0.2")).await;
        assert_eq!(cache, "private, max-age=3600");
        assert_eq!(body["source"], "ip");
        assert_eq!(body["city"], "London");
        assert_eq!(body["country"], "GB");
        assert_eq!(body["lat"], 51.51);
        assert_eq!(body["lon"], -0.09);
    }

    #[tokio::test]
    async fn no_database_returns_the_featured_city() {
        let state =
            AppState::for_tests("postgres://x:x@127.0.0.1:1/x", MailCapture::default()).unwrap();
        let (body, cache) = get(&state, request(Some("81.2.69.160"), "172.20.0.2")).await;
        assert_eq!(cache, "private, max-age=3600");
        assert_eq!(body["source"], "featured");
        assert_eq!(body["city"], "Budapest");
        assert_eq!(body["country"], "HU");
        assert_eq!(body["lat"], 47.5);
        assert_eq!(body["lon"], 19.04);
    }

    #[tokio::test]
    async fn private_and_missing_peers_return_featured() {
        let (state, _dir) = app_with_db().await;
        for (real, peer) in [
            (Some("10.1.2.3"), "172.20.0.2"),
            (Some("127.0.0.1"), "127.0.0.1"),
            (None, "192.168.1.5"),
            (Some("not an ip"), "172.20.0.2"),
            (Some("9.9.9.9"), "172.20.0.2"),
        ] {
            let (body, _) = get(&state, request(real, peer)).await;
            assert_eq!(body["source"], "featured", "{real:?} via {peer}");
        }
        let mut req = request(Some("81.2.69.160"), "172.20.0.2");
        req.extensions_mut().clear();
        let (body, _) = get(&state, req).await;
        assert_eq!(body["source"], "featured");
    }

    #[tokio::test]
    async fn header_from_an_untrusted_peer_is_ignored() {
        let (state, _dir) = app_with_db().await;
        // Peer is a public address that is not a proxy: its own IP is used,
        // and that is not in the fixture.
        let (body, _) = get(&state, request(Some("81.2.69.160"), "203.0.113.9")).await;
        assert_eq!(body["source"], "featured");
        // The same peer inside the fixture network is located by itself.
        let (body, _) = get(&state, request(Some("8.8.8.8"), "81.2.69.5")).await;
        assert_eq!(body["city"], "London");
    }
}
