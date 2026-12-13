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

/// The picker — the same file the local proxy injects.
const LAYER: &str = include_str!("debug_layer.js");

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

/// The page — the dashboard in an iframe, with the picker around it.
pub fn page() -> String {
    format!(
        r#"<!doctype html>
<html lang="zh">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Sumimi debug</title>
<style>
  html, body {{ margin: 0; height: 100%; background: #070b14; }}
  iframe {{ display: block; width: 100%; height: 100%; border: 0; }}
</style>
</head>
<body>
<iframe id="sumimi-app" src="/" title="Sumimi"></iframe>
<script>
{LAYER}
</script>
</body>
</html>
"#
    )
}
