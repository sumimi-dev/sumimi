//! The single-writer pipeline.
//!
//! HTTP handlers never touch the database. They hand a [`Hit`] to the [`Writer`], which
//! buffers it in memory and hands batches to one dedicated thread that owns the DuckDB
//! connection. Batches are flushed every few seconds inside a single transaction.
//!
//! Two properties matter:
//!   * **One writer.** DuckDB has a single-writer model anyway; owning the connection in
//!     one thread removes all locking from the request path.
//!   * **Bounded memory.** If the buffer overflows (a traffic spike, a slow disk), the
//!     *oldest* hits are dropped and counted. Analytics may lose a few samples; the server
//!     must not die — and it says so in the log, because a lost hit is a lost hit.
//!
//! # Two strategies
//!
//! **How the queue becomes a batch** is a strategy, and there are two:
//!
//! | | the batch | what it costs |
//! |---|---|---|
//! | **[`streaming`](streaming)** (the default) | whatever arrived in the flush window, all the sites mixed | `write_batch` opens a transaction **per site**, so each site's transaction carries a fraction of its rows |
//! | **[`batched`](batched)** | each site's own rows, cut when the site is full or its oldest row is old | each site's transaction carries **all** of its rows |
//!
//! **Measured (2026-11-30, the product's write path, DuckDB 2.0):** the throughput
//! depends on the rows **per site per write**, not on the batch's size — 33 rows per site
//! gives 20 000 rows/s, 3 rows per site 2 500, 0.3 rows per site 737. With 300 sites the
//! streaming strategy's global batch of a thousand rows leaves each site with three.
//!
//! **The streaming one is the default**: one queue, one condition variable, one place
//! where the memory is bounded — simple, and easy to keep. The batched one is the
//! comparison, and it is where the two knobs live (how many rows a site may hold, and
//! how long its oldest row may wait).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::service::models::Hit;
use crate::service::storage::Storage;

pub mod batched;
pub mod streaming;

/// **How the writer turns the queue into batches.**
///
/// A strategy owns the queue, the signal and the counters; the writer thread asks it
/// for the next batch and writes it. The two implementations live in
/// [`streaming`] and [`batched`].
pub trait Strategy: Send + Sync + 'static {
    /// The name — for the logs and the metrics.
    fn name(&self) -> &'static str;

    /// Queue a hit. Returns whether it was **taken**.
    ///
    /// `false` means the queue was full: the hit was not stored, and the caller has to
    /// tell the client — otherwise the client walks away thinking everything was stored,
    /// and the data is gone.
    fn push(&self, hit: Hit) -> bool;

    /// Wait until there is something to write, or the deadline passes.
    ///
    /// It returns when the strategy has rows ready (a full batch, or one whose deadline
    /// has passed) — the loop then asks for them with [`Strategy::take`].
    fn wait(&self);

    /// Take the rows to write — at most `room` of them.
    ///
    /// `None` means there is nothing ready.
    fn take(&self, room: usize) -> Option<Vec<Hit>>;

    /// Everything that is left (the shutdown path).
    fn drain(&self) -> Vec<Hit>;

    /// Ask the writer to stop (and wake it).
    fn stop(&self);

    /// Has the writer been asked to stop?
    fn is_stopped(&self) -> bool;

    /// The rows waiting to be written.
    fn queued(&self) -> u64;

    /// The hits dropped because the queue was full.
    fn dropped(&self) -> u64;
}

/// The most rows in one batch, unless the configuration says otherwise.
///
/// A thousand rows is about 1 MB of `Hit` structs and a few milliseconds of
/// writing — small enough that the dashboard's queries do not wait behind it
/// (the writer holds DuckDB's single write connection), and big enough that
/// the write throughput is not hurt.
///
/// **It was ten thousand** ✓ ⇒ ⇒ ⇒ and that was too many ✓ ⇒ ⇒ ⇒ the batch
/// sits in memory until it is written ✓ ⇒ ⇒ ⇒ so at a low rate it is just
/// memory the server holds for nothing ✓ ⇒ ⇒ ⇒ measured, the same server
/// and the same rate ✓ (Apple M5 ✓, release binary ✓):
///
/// | the rate | a batch of 10 000 | **a batch of 1 000** |
/// | --- | ---: | ---: |
/// | 5 000 /s | 140 MB | **120 MB** ✓ |
/// | 10 000 /s | 158 MB | **123 MB** ✓ |
/// | 20 000 /s | 209 MB | 227 MB |
/// | 40 000 /s | 287 MB | **249 MB** ✓ |
///
/// ⇒ ⇒ ⇒ **three of the four rates are better** ✓ ⇒ ⇒ ⇒ and the fourth is
/// the same ✓ ⇒ ⇒ ⇒ ⇒ so the default is a thousand ✓ ✓ (`SUMIMI_MAX_BATCH`
/// changes it ✓ — see issue #20 ✓).
pub const DEFAULT_MAX_BATCH: usize = 1_000;

/// The default delay between the writer's flushes, in seconds.
pub const DEFAULT_FLUSH_INTERVAL_SECS: u64 = 2;

/// The writer handle handed to the HTTP layer.
#[derive(Clone)]
pub struct Writer {
    /// The strategy that turns the queue into batches.
    strategy: Arc<dyn Strategy>,
    /// The most rows in one batch.
    max_batch: usize,
    /// The version of the data.
    ///
    /// It changes whenever a batch is written, and the report cache carries it:
    /// a report written before the change is stale.
    version: Arc<AtomicU64>,
    /// How many batches have been written.
    flushes: Arc<AtomicU64>,
    /// How long the last write took, in milliseconds.
    last_flush_ms: Arc<AtomicU64>,
    /// The most rows in one batch that was written.
    max_batch_rows: Arc<AtomicU64>,
    /// The durations of the last writes, in milliseconds.
    flush_history: Arc<Mutex<Vec<u64>>>,
}

impl Writer {
    /// Spawn the writer thread and return the handle.
    pub fn spawn(
        storage: Arc<dyn Storage>,
        flush_interval: Duration,
        capacity: usize,
    ) -> (Writer, tokio::task::JoinHandle<()>) {
        Self::spawn_with(storage, flush_interval, capacity, DEFAULT_MAX_BATCH)
    }

    /// The writer, with the batch cap.
    pub fn spawn_with(
        storage: Arc<dyn Storage>,
        flush_interval: Duration,
        capacity: usize,
        max_batch: usize,
    ) -> (Writer, tokio::task::JoinHandle<()>) {
        Self::spawn_with_strategy(
            storage,
            Arc::new(streaming::Streaming::new(
                capacity,
                max_batch,
                flush_interval,
            )),
            max_batch,
        )
    }

    /// **The writer with a strategy of its own** — the batched one, or a test's.
    pub fn spawn_with_strategy(
        storage: Arc<dyn Storage>,
        strategy: Arc<dyn Strategy>,
        max_batch: usize,
    ) -> (Writer, tokio::task::JoinHandle<()>) {
        let writer = Writer::with_strategy(strategy, max_batch);
        let strategy = writer.strategy.clone();
        // The thread has its own copy of the handle — the metrics it records
        // are the same counters the caller reads.
        let for_thread = writer.clone();

        let handle = tokio::task::spawn_blocking(move || {
            writer_loop(storage, strategy, for_thread);
        });

        (writer, handle)
    }

    /// Spawn the writer on its own OS thread.
    ///
    /// The same pipeline as [`Writer::spawn`], but not tied to a Tokio runtime —
    /// for the tools that drive the write path outside a server (the memory
    /// budget, the soak test). The handle can be **joined**, so the caller
    /// knows the last flush has landed.
    pub fn spawn_thread(
        storage: Arc<dyn Storage>,
        flush_interval: Duration,
        capacity: usize,
    ) -> (Writer, std::thread::JoinHandle<()>) {
        Self::spawn_thread_with(storage, flush_interval, capacity, DEFAULT_MAX_BATCH)
    }

    /// The writer on its own thread, with the batch cap.
    pub fn spawn_thread_with(
        storage: Arc<dyn Storage>,
        flush_interval: Duration,
        capacity: usize,
        max_batch: usize,
    ) -> (Writer, std::thread::JoinHandle<()>) {
        Self::spawn_thread_with_strategy(
            storage,
            Arc::new(streaming::Streaming::new(
                capacity,
                max_batch,
                flush_interval,
            )),
            max_batch,
        )
    }

    /// The writer on its own thread, with a strategy of its own.
    pub fn spawn_thread_with_strategy(
        storage: Arc<dyn Storage>,
        strategy: Arc<dyn Strategy>,
        max_batch: usize,
    ) -> (Writer, std::thread::JoinHandle<()>) {
        let writer = Writer::with_strategy(strategy, max_batch);
        let strategy = writer.strategy.clone();
        let for_thread = writer.clone();

        let handle = std::thread::spawn(move || {
            writer_loop(storage, strategy, for_thread);
        });

        (writer, handle)
    }

    /// Build the handle, without starting anything.
    ///
    /// **Public for the measurement** ✓ — `service/tests/allocations.rs`
    /// measures what a push costs as the queue grows ✓ (that is the mechanism
    /// behind "the memory follows the rate" ✓ — see `MEMORY.md` §6 ✓).
    pub fn new(capacity: usize, max_batch: usize) -> Writer {
        Writer::with_strategy(
            Arc::new(streaming::Streaming::new(
                capacity,
                max_batch,
                Duration::from_secs(DEFAULT_FLUSH_INTERVAL_SECS),
            )),
            max_batch,
        )
    }

    /// The handle, with a strategy of its own.
    pub fn with_strategy(strategy: Arc<dyn Strategy>, max_batch: usize) -> Writer {
        Writer {
            strategy,
            max_batch: max_batch.max(1),
            // The clock, so a restart invalidates the cache that is still on disk.
            version: Arc::new(AtomicU64::new(
                chrono::Utc::now().timestamp_millis().max(0) as u64,
            )),
            flushes: Arc::new(AtomicU64::new(0)),
            last_flush_ms: Arc::new(AtomicU64::new(0)),
            max_batch_rows: Arc::new(AtomicU64::new(0)),
            flush_history: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// The name of the strategy in use.
    pub fn strategy(&self) -> &'static str {
        self.strategy.name()
    }

    /// Queue a hit for the next flush.
    ///
    /// Returns whether the hit was **taken**. `false` means the server is over
    /// capacity: the hit was not stored, and the caller has to tell the client
    /// — otherwise the client walks away thinking everything was stored, and
    /// the data is gone.
    pub fn push(&self, hit: Hit) -> bool {
        self.strategy.push(hit)
    }

    /// The most rows in one batch.
    pub fn max_batch(&self) -> usize {
        self.max_batch
    }

    /// Number of hits waiting in memory.
    pub fn queued(&self) -> u64 {
        self.strategy.queued()
    }

    /// Number of hits dropped because the buffer was full.
    pub fn dropped(&self) -> u64 {
        self.strategy.dropped()
    }

    /// The version of the data.
    ///
    /// It changes whenever a batch is written.
    pub fn version(&self) -> &AtomicU64 {
        &self.version
    }

    /// How many batches have been written since the writer started.
    pub fn flushes(&self) -> u64 {
        self.flushes.load(Ordering::Relaxed)
    }

    /// The most rows in one batch since the writer started.
    ///
    /// It must never be more than the cap — that is the whole point of the
    /// cap: the write path's memory does not depend on the traffic.
    pub fn max_batch_rows(&self) -> usize {
        self.max_batch_rows.load(Ordering::Relaxed) as usize
    }

    /// How long the last write took, in milliseconds.
    pub fn last_flush_ms(&self) -> u64 {
        self.last_flush_ms.load(Ordering::Relaxed)
    }

    /// A percentile of the write durations, in milliseconds.
    pub fn flush_percentile(&self, percent: usize) -> u64 {
        let history = self.flush_history();
        if history.is_empty() {
            return 0;
        }
        let mut sorted = history;
        sorted.sort_unstable();
        let index = (percent * sorted.len()) / 100;
        sorted[index.min(sorted.len() - 1)]
    }

    /// The last few write durations, in milliseconds (oldest first).
    pub fn flush_history(&self) -> Vec<u64> {
        self.flush_history
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Record a write duration.
    fn record_flush(&self, millis: u64) {
        self.flushes.fetch_add(1, Ordering::Relaxed);
        self.last_flush_ms.store(millis, Ordering::Relaxed);
        let mut history = self.flush_history.lock().unwrap_or_else(|e| e.into_inner());
        // A ring of the most recent measurements: enough for a median and a
        // tail, without growing without bound on a long-running server.
        const KEEP: usize = 1024;
        if history.len() == KEEP {
            history.remove(0);
        }
        history.push(millis);
    }

    /// Stop the writer thread.
    ///
    /// The thread flushes whatever is still buffered and returns, so the process (and
    /// the Tokio runtime) can shut down cleanly.
    pub fn shutdown(&self) {
        self.strategy.stop();
    }
}

/// The writer thread: wait for hits, drain, persist.
///
/// The event table is **append only**, so this is a bulk append — the fastest path the
/// engine has (measured 641x faster than an upsert, see issue #17).
///
/// **A failed write does not end the thread.** A hiccup — a locked file, a disk that
/// hiccups, a database that is briefly busy — must not cost the site owner the
/// traffic. The batch that failed is **kept** and written again, with a pause
/// between the attempts. The thread only gives up when it is told to stop, and
/// then it writes what is left before it leaves.
fn writer_loop(storage: Arc<dyn Storage>, strategy: Arc<dyn Strategy>, writer: Writer) {
    let max_batch = writer.max_batch;
    // The batch that could not be written yet. It stays here until it is.
    let mut pending: Vec<Hit> = Vec::new();
    let mut failures = 0u32;
    let mut reported_dropped = 0u64;

    loop {
        if strategy.is_stopped() {
            // Flush what is left — and what could not be written — then leave.
            let mut batch = std::mem::take(&mut pending);
            batch.extend(strategy.drain());
            if !batch.is_empty() {
                let started = std::time::Instant::now();
                if let Err(err) = storage.write_batch(&batch) {
                    tracing::error!(
                        error = %err,
                        count = batch.len(),
                        "the last batch could not be written — it is lost"
                    );
                }
                writer.record_flush(started.elapsed().as_millis() as u64);
            }
            tracing::debug!("sumimi writer stopped");
            break;
        }

        // **Wait for a batch** — the strategy knows what a batch is: the
        // streaming one waits for a full queue or the interval, the batched
        // one waits for a site that is full or whose deadline has passed.
        strategy.wait();

        // The batch is **capped**: the memory of the write path is the rows in
        // it, and the rows in it must not depend on how fast the traffic is.
        // Whatever does not fit stays in the queue for the next round — and
        // the loop comes straight back for it (the queue is not empty, so
        // there is no wait).
        let mut batch = std::mem::take(&mut pending);
        let room = max_batch.saturating_sub(batch.len());
        if let Some(rows) = strategy.take(room) {
            batch.extend(rows);
        }
        if batch.is_empty() {
            continue;
        }

        let count = batch.len();
        writer.max_batch_rows.fetch_max(count as u64, Ordering::Relaxed);
        let started = std::time::Instant::now();
        match storage.write_batch(&batch) {
            Ok(()) => {
                failures = 0;
                // The data changed: every cached report is stale now.
                writer.version().fetch_add(1, Ordering::Relaxed);
                writer.record_flush(started.elapsed().as_millis() as u64);
                tracing::debug!(count, strategy = strategy.name(), "flushed batch");
            }
            Err(err) => {
                // Keep the batch and try again. The pause grows with the number of
                // failures, so a database that is down is not hammered.
                failures += 1;
                let pause = Duration::from_millis(250u64.saturating_mul(failures as u64).min(8_000));
                tracing::error!(
                    error = %err,
                    count,
                    failures,
                    "failed to write batch — keeping it and trying again"
                );
                pending = batch;
                std::thread::sleep(pause);
            }
        }

        // Say it when hits are dropped: the buffer was full, so the **oldest**
        // hits are gone. That is data the owner cannot get back — it is said
        // once per batch, not once per hit.
        let dropped = writer.dropped();
        if dropped > reported_dropped {
            tracing::warn!(
                dropped,
                "hits were dropped — the queue was full (raise SUMIMI_MAX_QUEUE)"
            );
            reported_dropped = dropped;
        }
    }
}
