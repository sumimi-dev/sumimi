//! The **batched** strategy — one bucket per site, one deadline per site.
//!
//! The streaming strategy's batch is cut at the flush moment, so a site with a
//! fraction of the traffic gets a transaction with a fraction of its rows.
//! This one gives **each site its own bucket**: the rows of a site accumulate
//! until the site is full (the length) or until its oldest row is old enough
//! (the delay), and then that site is written **on its own** — so its
//! transaction carries all of its rows.
//!
//! **Measured (2026-11-30, the product's write path, DuckDB 2.0):** the
//! throughput depends on the rows **per site per write** — 33 rows per site
//! gives 20 000 rows/s, 3 rows per site 2 500, 0.3 rows per site 737.
//!
//! **Two knobs:**
//!
//! | | what it is | the default |
//! |---|---|---|
//! | **the length** | the rows a site may hold before it is written | `SUMIMI_MAX_BATCH` |
//! | **the delay** | how long a site's oldest row may wait | `SUMIMI_FLUSH_INTERVAL_SECS` |
//!
//! **The waiting side:** one thread, one condition variable, and the deadline
//! it sleeps until is **the earliest one among the sites** — so it wakes when
//! the first site is due, not when the last one is. No timer thread, no
//! polling: `wait_timeout` on the condition variable *is* "sleep until then".
//!
//! **The cost:** the waking is one per site per delay (each site's deadline is
//! its own moment), and each waking scans the buckets for the earliest
//! deadline. A few hundred sites is nothing; tens of thousands want a heap.

use std::collections::HashMap;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

use crate::service::models::Hit;
use crate::service::writer::Strategy;

/// One site's rows, waiting for their write.
#[derive(Debug)]
struct SiteBuffer {
    /// The rows, in the order they arrived.
    rows: VecDeque<Hit>,
    /// When the oldest row arrived — **the deadline is this plus the delay**.
    since: Instant,
}

/// The batched strategy — one bucket per site.
#[derive(Debug)]
pub struct Batched {
    sites: Mutex<HashMap<String, SiteBuffer>>,
    signal: Condvar,
    dropped: AtomicU64,
    stopped: AtomicBool,
    /// The rows a site may hold before it is written (the length).
    length: usize,
    /// The rows all the sites together may hold (the memory bound).
    capacity: usize,
    /// How long a site's oldest row may wait (the delay).
    delay: Duration,
}

impl Batched {
    /// The strategy, with the memory bound, the length and the delay.
    pub fn new(capacity: usize, length: usize, delay: Duration) -> Self {
        Self {
            sites: Mutex::new(HashMap::new()),
            signal: Condvar::new(),
            dropped: AtomicU64::new(0),
            stopped: AtomicBool::new(false),
            length: length.max(1),
            capacity,
            delay,
        }
    }
}

impl Strategy for Batched {
    fn name(&self) -> &'static str {
        "batched"
    }

    fn push(&self, hit: Hit) -> bool {
        let mut sites = self.sites.lock().unwrap_or_else(|e| e.into_inner());

        // **The memory bound** — the rows across all the sites. A site's own
        // bucket is capped by the length; the whole queue is capped here.
        let total: usize = sites.values().map(|bucket| bucket.rows.len()).sum();
        if total >= self.capacity {
            self.dropped.fetch_add(1, Ordering::Relaxed);
            return false;
        }

        let bucket = sites
            .entry(hit.website_id.clone())
            .or_insert_with(|| SiteBuffer {
                rows: VecDeque::new(),
                since: Instant::now(),
            });
        bucket.rows.push_back(hit);
        // **Wake the writer when this site is full** — the same rule as the
        // streaming one: do not wake it for every row.
        let full = bucket.rows.len() >= self.length;
        drop(sites);
        if full {
            self.signal.notify_one();
        }
        true
    }

    fn wait(&self) {
        let mut sites = self.sites.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if self.is_stopped() {
                return;
            }
            // **The earliest deadline** among the sites that have rows.
            let deadline = sites
                .values()
                .filter(|bucket| !bucket.rows.is_empty())
                .map(|bucket| bucket.since + self.delay)
                .min();
            let wait_for = match deadline {
                Some(deadline) => deadline.saturating_duration_since(Instant::now()),
                // Nothing waiting: sleep for the delay, then look again.
                None => self.delay,
            };
            if wait_for.is_zero() {
                return;
            }
            let (guard, _) = self
                .signal
                .wait_timeout(sites, wait_for)
                .unwrap_or_else(|e| e.into_inner());
            sites = guard;
        }
    }

    fn take(&self, room: usize) -> Option<Vec<Hit>> {
        let mut sites = self.sites.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        let mut batch = Vec::new();
        sites.retain(|_, bucket| {
            let due = bucket.since + self.delay <= now;
            let ready = due || bucket.rows.len() >= self.length;
            if ready && batch.len() < room {
                batch.extend(bucket.rows.drain(..));
                // The bucket goes away — the next row of that site starts a
                // new one, with its own deadline.
                false
            } else {
                true
            }
        });
        if batch.is_empty() {
            None
        } else {
            Some(batch)
        }
    }

    fn drain(&self) -> Vec<Hit> {
        let mut sites = self.sites.lock().unwrap_or_else(|e| e.into_inner());
        let mut rows = Vec::new();
        for (_, bucket) in sites.drain() {
            rows.extend(bucket.rows);
        }
        rows
    }

    fn stop(&self) {
        // **The lock is taken first** — so the notification cannot land
        // between the writer's check and its wait (the writer holds this lock
        // while it waits, and `wait_timeout` releases it atomically).
        let _guard = self.sites.lock().unwrap_or_else(|e| e.into_inner());
        self.stopped.store(true, Ordering::Relaxed);
        self.signal.notify_all();
    }

    fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Relaxed)
    }

    fn queued(&self) -> u64 {
        let sites = self.sites.lock().unwrap_or_else(|e| e.into_inner());
        sites.values().map(|bucket| bucket.rows.len() as u64).sum()
    }

    fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }
}
