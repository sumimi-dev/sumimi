//! The **streaming** strategy — the simple one, and the default.
//!
//! One queue, one condition variable, one place where the memory is bounded.
//! The batch is whatever arrived in the flush window (up to the cap), **all the
//! sites mixed**, and `write_batch` opens a transaction per site — so a site
//! with a fraction of the traffic gets a transaction with a fraction of the
//! rows.
//!
//! **What it wins:** simplicity. One queue, one signal, one place to look when
//! the memory grows. It is the strategy the write path has always had.
//!
//! **What it loses:** the rows per site. Measured (2026-11-30, the product's
//! write path, DuckDB 2.0): the throughput depends on the rows **per site per
//! write** — 33 rows per site gives 20 000 rows/s, 3 rows per site 2 500, 0.3
//! rows per site 737. With 300 sites and a batch of a thousand rows, each site
//! gets three.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

use crate::service::models::Hit;
use crate::service::queue::ChunkedQueue;
use crate::service::writer::Strategy;

/// The shared buffer between the request handlers and the writer thread.
#[derive(Debug)]
pub struct Buffer {
    queue: Mutex<ChunkedQueue<Hit>>,
    signal: Condvar,
    dropped: AtomicU64,
    /// Set when the writer should stop.
    stopped: AtomicBool,
}

impl Buffer {
    fn new(capacity: usize) -> Self {
        Self {
            queue: Mutex::new(ChunkedQueue::new(capacity)),
            signal: Condvar::new(),
            dropped: AtomicU64::new(0),
            stopped: AtomicBool::new(false),
        }
    }

    /// Ask the writer to stop (it flushes what it has and returns).
    ///
    /// **The lock is taken first** — so the notification cannot land between
    /// the writer's check and its wait.
    fn stop(&self) {
        let _guard = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        self.stopped.store(true, Ordering::Relaxed);
        self.signal.notify_all();
    }

    /// Has the writer been asked to stop?
    fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Relaxed)
    }

    /// Push a hit, if there is room for it.
    ///
    /// Returns whether the hit was **taken**. When the queue is full it is
    /// **not**: the events already in the queue were acknowledged to their
    /// clients, and dropping one of those would lose data somebody believes
    /// they sent. So the server refuses the new one instead — and the caller
    /// answers `503`, so the client knows and can send it again.
    ///
    /// That is the whole invariant: **what we acknowledged, we have.**
    fn push(&self, hit: Hit, batch_size: usize) -> bool {
        let mut queue = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        if !queue.push_back(hit) {
            self.dropped.fetch_add(1, Ordering::Relaxed);
            return false;
        }
        // Wake the writer only when a **batch** is ready. Waking it for every
        // push would be a context switch per request for nothing: it would
        // look, find one row, and go back to sleep.
        let batch_ready = queue.len() >= batch_size;
        drop(queue);
        if batch_ready {
            self.signal.notify_one();
        }
        true
    }

    /// Take everything currently buffered.
    fn drain(&self) -> Vec<Hit> {
        let mut queue = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        queue.drain_all()
    }

    /// Take **at most** `max` rows from the front — the rest stay in the
    /// queue, in order, for the next batch.
    fn take_front(&self, max: usize) -> Vec<Hit> {
        let mut queue = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        queue.take_front(max)
    }

    /// The rows waiting to be written.
    fn queued(&self) -> u64 {
        self.queue.lock().unwrap_or_else(|e| e.into_inner()).len() as u64
    }

    /// The hits dropped because the queue was full.
    fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }
}

/// The streaming strategy — one queue, one batch, all the sites mixed.
#[derive(Debug)]
pub struct Streaming {
    buffer: Buffer,
    /// The most rows in one batch.
    max_batch: usize,
    /// How long the writer waits before it writes what it has.
    interval: Duration,
}

impl Streaming {
    /// The strategy, with the queue's capacity, the batch's cap and the delay.
    pub fn new(capacity: usize, max_batch: usize, interval: Duration) -> Self {
        Self {
            buffer: Buffer::new(capacity),
            max_batch: max_batch.max(1),
            interval,
        }
    }
}

impl Strategy for Streaming {
    fn name(&self) -> &'static str {
        "streaming"
    }

    fn push(&self, hit: Hit) -> bool {
        self.buffer.push(hit, self.max_batch)
    }

    fn wait(&self) {
        // Block until there is a **batch** to write — or the interval elapses.
        //
        // The batch is the point: a DuckDB append per row is slow, and the
        // memory it costs is per batch, not per row. So the writer waits for
        // a full one and only gives up when the interval has passed.
        //
        // (It used to wait only when the queue was **empty**, so it wrote
        // whatever was there — usually one row. That made every request its
        // own transaction.)
        let mut queue = self
            .buffer
            .queue
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        while queue.len() < self.max_batch && !self.buffer.is_stopped() {
            let (guard, timeout) = self
                .buffer
                .signal
                .wait_timeout(queue, self.interval)
                .unwrap_or_else(|e| e.into_inner());
            queue = guard;
            if timeout.timed_out() {
                break;
            }
        }
    }

    fn take(&self, room: usize) -> Option<Vec<Hit>> {
        let rows = self.buffer.take_front(room);
        if rows.is_empty() {
            None
        } else {
            Some(rows)
        }
    }

    fn drain(&self) -> Vec<Hit> {
        self.buffer.drain()
    }

    fn stop(&self) {
        self.buffer.stop();
    }

    fn is_stopped(&self) -> bool {
        self.buffer.is_stopped()
    }

    fn queued(&self) -> u64 {
        self.buffer.queued()
    }

    fn dropped(&self) -> u64 {
        self.buffer.dropped()
    }
}
