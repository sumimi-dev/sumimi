/// **The HTTP probe** — asks for the page, or only for its head.
pub struct Http;

use std::time::{Duration, Instant};

use super::{Observation, Probe};
use crate::service::uptime::{classify, details_of, request, Rules, Settings, STATUS_DOWN, STATUS_UNKNOWN};

impl Probe for Http {
    fn kind(&self) -> &'static str {
        "http"
    }

    fn ask(
        &self,
        address: &str,
        rules: &Rules,
        settings: &Settings,
        timeout: Duration,
    ) -> Observation {
        let started = Instant::now();
        match request(address, rules, settings, timeout) {
            Ok((http_code, body)) => {
                let latency = started.elapsed().as_millis() as u64;
                match rules.accepts(http_code, body.as_deref()) {
                    Ok(true) => Observation::up(latency, Some(http_code)),
                    Ok(false) => {
                        // **The server answered** — the transport carried it, so
                        // the answer itself is what is wrong.
                        Observation {
                            status: STATUS_DOWN,
                            http_code: Some(http_code),
                            transport_code: Some(0),
                            latency_ms: Some(latency),
                            error: Some(format!("the server answered with {http_code}")),
                            details: None,
                        }
                    }
                    Err(error) => {
                        // **The rule could not be judged** — that is not the
                        // site being down, it is us not being able to say.
                        Observation {
                            status: STATUS_UNKNOWN,
                            http_code: Some(http_code),
                            transport_code: Some(0),
                            latency_ms: Some(latency),
                            error: Some(error),
                            details: None,
                        }
                    }
                }
            }
            Err(error) => {
                let (transport_code, _) = classify(&error);
                Observation::down(
                    started.elapsed().as_millis() as u64,
                    transport_code,
                    error.to_string(),
                    details_of(&error),
                )
            }
        }
    }
}
