//! The debug page — **the instance's own picker, around the dashboard.**
//!
//! It is behind the instance's own switch ⇒ ⇒ — off by default ⇒ ⇒ — and the
//! picker is served from here ⇒ ⇒ (the local tool injects the same file ⇒ ⇒ —
//! see `scripts/debug-proxy.mjs`).
//!
//! ⇒ ⇒ The page is **the outer layer** ⇒ ⇒: the dashboard sits in an iframe ⇒
//! ⇒ and the picker reads the frame's DOM ⇒ ⇒ (same origin ⇒ ⇒, so it can
//! ⇒ ⇒), and the product itself has no debugging interface at all ⇒ ⇒.

use crate::instance::Instance;

/// The page — the dashboard in an iframe, with the tools beside it.
///
/// **It is a tool of its own** ⇒ ⇒ — the elements, the state, the requests
/// and the errors ⇒ ⇒ — and the dashboard carries nothing of it ⇒ ⇒.
const PAGE: &str = include_str!("debug_page.html");

/// The setting that holds the switch.
const SWITCH: &str = "debug";

/// Whether the instance's debug mode is on.
pub fn enabled(instance: &dyn Instance) -> bool {
    matches!(
        instance.setting(SWITCH).ok().flatten().as_deref(),
        Some("on")
    )
}

/// Turn the debug mode on or off.
pub fn set(instance: &dyn Instance, on: bool) -> anyhow::Result<()> {
    instance.set_setting(SWITCH, if on { "on" } else { "off" })?;
    Ok(())
}

/// The page — the dashboard in an iframe, with the tools beside it.
pub fn page() -> &'static str {
    PAGE
}
