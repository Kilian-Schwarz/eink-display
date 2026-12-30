//! `GET /api/neighbours`: andere Rahmen im Heimnetz, auch vor der Anmeldung.
//!
//! Öffentlich, aber nur im eigenen Netz: nie über die Leitung zum Server, nie
//! über das VPN und nie im Hotspot. Die Antwort kommt aus dem Zwischenspeicher.

use std::net::IpAddr;

use axum::extract::{ConnectInfo, Extension, State};
use axum::http::{HeaderMap, StatusCode};

use super::Ctx;
use crate::guard::{host_of, over_vpn, same_origin, Remote};
use crate::http::{blocking, ok, ApiError, ApiResult};
use crate::server::Peer;

/// Nur, was ein Heimnetz vergibt. Anders als beim Koppeln zählt das VPN nicht.
fn at_home(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(v4) => v4.is_private() || v4.is_link_local() || v4.is_loopback(),
        IpAddr::V6(v6) => v6.is_unique_local() || v6.is_unicast_link_local() || v6.is_loopback(),
    }
}

/// Wer im Heimnetz sitzt und von selbst fragt, darf die anderen Rahmen kennen.
pub(crate) fn home(ctx: &Ctx, from: IpAddr, peer: Option<&Peer>, headers: &HeaderMap) -> bool {
    !ctx.app.config.cloud
        && at_home(from)
        && !over_vpn(ctx, peer)
        && !ctx.app.device.hotspot_active()
        // Keine fremde Webseite soll hier Suchen anstoßen.
        && same_origin(headers, host_of(headers), &[])
}

pub async fn get(
    State(ctx): State<Ctx>,
    Extension(from): Extension<Remote>,
    peer: Option<Extension<ConnectInfo<Peer>>>,
    headers: HeaderMap,
) -> ApiResult {
    let peer = peer.as_ref().map(|p| &p.0 .0);
    if from.away || !home(&ctx, from.ip, peer, &headers) {
        return Err(ApiError::old(StatusCode::NOT_FOUND, "not found"));
    }
    let peers = ctx.app.peers.clone();
    ok(&blocking(move || peers.neighbours()).await?)
}

#[cfg(test)]
mod tests {
    use super::at_home;

    #[test]
    fn only_the_home_network_may_ask() {
        for (ip, home) in [
            ("192.168.1.9", true), ("10.1.2.3", true), ("::ffff:172.16.0.4", true), ("fe80::1", true),
            ("100.64.0.7", false), ("8.8.8.8", false), ("0.0.0.0", false), ("2a00:1450::1", false), ("::ffff:9.9.9.9", false),
        ] {
            assert_eq!(at_home(ip.parse().unwrap()), home, "{ip}");
        }
    }
}
