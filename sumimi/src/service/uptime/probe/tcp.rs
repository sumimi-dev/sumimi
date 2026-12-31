/// **The TCP probe** — the cheapest one: is the port open?
pub struct Tcp;

use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

use super::{host_and_port, Observation, Probe};
use crate::service::uptime::{Rules, Settings};

impl Probe for Tcp {
    fn kind(&self) -> &'static str {
        "tcp"
    }

    fn ask(
        &self,
        address: &str,
        _rules: &Rules,
        _settings: &Settings,
        timeout: Duration,
    ) -> Observation {
        let started = Instant::now();
        let Some((host, port)) = host_and_port(address) else {
            return Observation::down(
                0,
                10,
                format!("{address} is not a host and a port"),
                None,
            );
        };
        let addresses = match (host.as_str(), port).to_socket_addrs() {
            Ok(addresses) => addresses.collect::<Vec<_>>(),
            Err(error) => {
                return Observation::down(
                    started.elapsed().as_millis() as u64,
                    1,
                    format!("{host} could not be looked up: {error}"),
                    None,
                )
            }
        };
        let mut last = String::new();
        for socket in addresses {
            match TcpStream::connect_timeout(&socket, timeout) {
                Ok(_) => {
                    return Observation::up(started.elapsed().as_millis() as u64, None);
                }
                Err(error) => last = format!("{socket}: {error}"),
            }
        }
        if last.is_empty() {
            last = format!("{host} has no address");
        }
        Observation::down(
            started.elapsed().as_millis() as u64,
            2,
            format!("the port did not open: {last}"),
            None,
        )
    }
}
