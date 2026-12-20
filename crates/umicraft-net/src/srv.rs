// SPDX-License-Identifier: MIT OR Apache-2.0

//! The `_minecraft._tcp` SRV lookup of a server address, shared by the status
//! ping and the login connection.
//!
//! MCP `ServerAddress.func_78860_a` looks up `_minecraft._tcp.<host>` when the
//! port is 25565 (typed or default) and, when a record comes back, replaces the
//! host and the port with the record's target and port. `GuiConnecting` and
//! `OldServerPinger` then connect there and send that host and port in the
//! `Handshake`. Any failure (`getServerAddress` catches `Throwable`) keeps the
//! address as typed.

use std::net::IpAddr;
use std::time::Duration;

use hickory_resolver::proto::rr::rdata::SRV;
use hickory_resolver::proto::rr::RData;
use hickory_resolver::TokioResolver;

/// The port that triggers the lookup (MCP `ServerAddress`: `j == 25565`).
const DEFAULT_PORT: u16 = 25565;

/// How long the lookup may take before the typed address is used: a slow or
/// silent DNS server then behaves like a failed lookup, as in vanilla.
const LOOKUP_TIMEOUT: Duration = Duration::from_secs(2);

/// Where to connect for `host:port`: the target of its `_minecraft._tcp` SRV
/// record, or `None` when there is no lookup to make or it gave nothing.
///
/// IP literals are not looked up (vanilla's lookup of one always fails).
pub(crate) async fn minecraft_target(host: &str, port: u16) -> Option<(String, u16)> {
    let query = srv_query(host, port)?;
    let resolver = TokioResolver::builder_tokio().ok()?.build().ok()?;
    let lookup = tokio::time::timeout(LOOKUP_TIMEOUT, resolver.srv_lookup(query))
        .await
        .ok()?
        .ok()?;
    let records = lookup
        .answers()
        .iter()
        .filter_map(|record| match &record.data {
            RData::SRV(srv) => Some(srv),
            _ => None,
        });
    let target = srv_target(records);
    if let Some((target_host, target_port)) = &target {
        tracing::debug!(host, target_host, target_port, "SRV record");
    }
    target
}

/// The SRV name to look up for `host:port`, if any.
fn srv_query(host: &str, port: u16) -> Option<String> {
    if port != DEFAULT_PORT || host.parse::<IpAddr>().is_ok() {
        return None;
    }
    Some(format!("_minecraft._tcp.{host}"))
}

/// The target host and port of the first record, as vanilla reads the first
/// value of the `srv` attribute. The host is kept as the record names it,
/// trailing dot included (vanilla sends it so in the `Handshake`); a root
/// target (`.`, "no service") then fails as an unknown host, as in vanilla.
fn srv_target<'a>(mut records: impl Iterator<Item = &'a SRV>) -> Option<(String, u16)> {
    let record = records.next()?;
    Some((record.target.to_ascii(), record.port))
}

#[cfg(test)]
mod tests {
    use super::*;
    use hickory_resolver::proto::rr::Name;

    #[test]
    fn only_names_on_the_default_port_are_looked_up() {
        assert_eq!(
            srv_query("play.example.com", DEFAULT_PORT).as_deref(),
            Some("_minecraft._tcp.play.example.com")
        );
        assert_eq!(srv_query("play.example.com", 25566), None);
        assert_eq!(srv_query("127.0.0.1", DEFAULT_PORT), None);
        assert_eq!(srv_query("::1", DEFAULT_PORT), None);
    }

    #[test]
    fn the_first_record_gives_the_target_host_and_port() {
        let first = SRV::new(10, 5, 5886, Name::from_ascii("mc.example.").unwrap());
        let second = SRV::new(0, 1, 25565, Name::from_ascii("backup.example.").unwrap());
        assert_eq!(
            srv_target([&first, &second].into_iter()),
            Some(("mc.example.".to_owned(), 5886))
        );
        assert_eq!(srv_target(std::iter::empty()), None);
    }

    #[test]
    fn a_root_target_is_kept_and_fails_later_as_an_unknown_host() {
        let unavailable = SRV::new(0, 0, 0, Name::root());
        assert_eq!(
            srv_target([&unavailable].into_iter()),
            Some((".".to_owned(), 0))
        );
    }
}
