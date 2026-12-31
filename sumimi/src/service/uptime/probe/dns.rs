/// **The DNS probe** — did the name resolve?
pub struct Dns;

use std::net::ToSocketAddrs;
use std::time::{Duration, Instant};

use super::{host_of, Observation, Probe};
use crate::service::uptime::{Rules, Settings};

impl Probe for Dns {
    fn kind(&self) -> &'static str {
        "dns"
    }

    fn ask(
        &self,
        address: &str,
        _rules: &Rules,
        _settings: &Settings,
        _timeout: Duration,
    ) -> Observation {
        let started = Instant::now();
        let host = host_of(address);
        if host.is_empty() {
            return Observation::down(0, 10, format!("{address} has no host"), None);
        }
        match (host.as_str(), 0u16).to_socket_addrs() {
            Ok(addresses) => {
                let found: Vec<String> = addresses.map(|address| address.to_string()).collect();
                if found.is_empty() {
                    return Observation::down(
                        started.elapsed().as_millis() as u64,
                        1,
                        format!("{host} has no address"),
                        None,
                    );
                }
                Observation::up(started.elapsed().as_millis() as u64, None)
            }
            Err(error) => Observation::down(
                started.elapsed().as_millis() as u64,
                1,
                format!("{host} could not be looked up: {error}"),
                None,
            ),
        }
    }
}
