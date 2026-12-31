//! The debug mode — **the switch, and nothing else.**
//!
//! The mode is off by default ⇒ ⇒. When it is on, the dashboard writes a
//! trace of what it does into the console ⇒ ⇒ — every request, every state
//! change, every error ⇒ ⇒ — so the browser's own tools can show it ⇒ ⇒.
//!
//! ⇒ ⇒ **There is no page of our own** ⇒ ⇒ — the elements, the styles and
//! the network are the browser's business ⇒ ⇒; what only we know is what the
//! page is *doing* ⇒ ⇒, and that is what the mode turns on ⇒ ⇒.

use crate::service::instance::Instance;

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
