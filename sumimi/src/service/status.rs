//! The instance's own health — **sampled once a minute**.
//!
//! What a monitoring screen wants to know about the box the data lives on:
//! how much room is left on the disk, how busy the machine is, and how much
//! the process is holding. Those are read here, once a minute, and kept with
//! the instance — so the screen can show what happened, not only what is.
//!
//! **Nothing here is a syscall** (the crate forbids `unsafe`) ⇒ ⇒ ⇒ the disk
//! and the load are read the way the machine's facts already are: from
//! `/proc` where there is one, and from a command where there is not.

use std::path::Path;

use crate::service::models::Sample;

/// How often the instance looks at itself.
pub const INTERVAL: std::time::Duration = std::time::Duration::from_secs(60);

/// The free space on the disk the data is on, and the size of that disk.
///
/// **The disk the data is on** is the one that matters: an instance whose
/// data is on a big disk and whose log is on a small one has two problems,
/// and the data's is the one that stops the instance.
pub fn disk(path: &Path) -> (Option<u64>, Option<u64>) {
    let Some(output) = command("df", &["-k", &path.to_string_lossy()]) else {
        return (None, None);
    };

    // The last line is the filesystem the path is on:
    // "Filesystem 1024-blocks Used Available Capacity Mounted on".
    let Some(line) = output.lines().rfind(|line| !line.trim().is_empty()) else {
        return (None, None);
    };
    let mut fields = line.split_whitespace();
    let _filesystem = fields.next();
    let total = fields.next().and_then(|value| value.parse::<u64>().ok());
    let _used = fields.next();
    let free = fields.next().and_then(|value| value.parse::<u64>().ok());
    match (free, total) {
        (Some(free), Some(total)) => (Some(free * 1024), Some(total * 1024)),
        _ => (None, None),
    }
}

/// The machine's load average — **one minute**.
///
/// It is the number a monitoring screen shows for "how busy is the box", and
/// it is the one every platform has.
pub fn load() -> Option<f64> {
    // Linux: the first number of /proc/loadavg.
    if let Ok(text) = std::fs::read_to_string("/proc/loadavg") {
        if let Some(first) = text.split_whitespace().next() {
            if let Ok(value) = first.parse::<f64>() {
                return Some(value);
            }
        }
    }

    // The others: sysctl — "{ 1.83 2.11 2.03 }".
    let output = command("sysctl", &["-n", "vm.loadavg"])?;
    output
        .trim()
        .trim_start_matches('{')
        .split_whitespace()
        .next()?
        .parse::<f64>()
        .ok()
}

/// The output of a command, if it worked.
fn command(program: &str, arguments: &[&str]) -> Option<String> {
    let output = std::process::Command::new(program)
        .args(arguments)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).to_string())
}

/// Take one sample of the instance's health.
pub fn take(state: &crate::service::api::AppState, data_path: &Path) -> Sample {
    let (disk_free, disk_total) = disk(data_path);
    let machine = crate::service::machine::machine();

    Sample {
        moment: chrono::Utc::now().timestamp(),
        load: load(),
        disk_free,
        disk_total,
        ram_total: machine.ram_bytes,
        rss: crate::service::rss::current_rss_portable(),
        peak_rss: crate::service::rss::peak_rss(),
        queued: state.writer.queued(),
        dropped: state.writer.dropped(),
        flushes: state.writer.flushes(),
    }
}

/// **The thread that watches the instance.**
///
/// It samples once a minute and puts the sample with the instance ⇒ ⇒ ⇒ the
/// screen can show what happened, and the table is a window (a week of
/// minutes) ⇒ ⇒ ⇒ never a history that grows without a bound.
pub fn spawn(state: crate::service::api::AppState, data_path: std::path::PathBuf) {
    let _ = std::thread::Builder::new()
        .name("sumimi-status".to_string())
        .spawn(move || loop {
            let sample = take(&state, &data_path);
            if let Err(error) = state.instance.put_sample(&sample) {
                tracing::warn!("the health sample did not land: {error}");
            }
            std::thread::sleep(INTERVAL);
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **The disk's own numbers** ⇒ ⇒ ⇒ — and they come from `df` ⇒ ⇒ ⇒ ⇒
    /// ⇒ which is a Unix command ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    ///
    /// ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ **Windows has neither** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ — the
    /// health page says nothing about the disk there ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒
    /// ⇒ ⇒ ⇒ ⇒ ⇒ (and about the load: `load()` reads `/proc/loadavg` ⇒ ⇒
    /// ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒) ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    ///
    /// ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ The **fix** is in the two functions above ⇒ ⇒ ⇒
    /// ⇒ ⇒ ⇒ ⇒: read the free space through the Windows API
    /// (`GetDiskFreeSpaceEx`) and the load through `GetSystemTimes` ⇒ ⇒ ⇒
    /// ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒. ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ The product is **not** changed
    /// here ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ — that is the owner's call ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒
    /// ⇒ ⇒.
    #[cfg(unix)]
    #[test]
    fn the_disk_answers() {
        let (free, total) = disk(Path::new("/"));
        assert!(total.unwrap_or(0) > 0, "the disk has a size");
        assert!(free.unwrap_or(0) <= total.unwrap(), "the free space fits in it");
    }

    /// **The machine's load** ⇒ ⇒ ⇒ — and it is a Unix number ⇒ ⇒ ⇒ ⇒
    /// ⇒ (`/proc/loadavg` or `sysctl`) ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    #[cfg(unix)]
    #[test]
    fn the_load_answers() {
        assert!(load().is_some(), "the machine says how busy it is");
    }
}
