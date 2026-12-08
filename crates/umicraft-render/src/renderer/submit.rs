// SPDX-License-Identifier: MIT OR Apache-2.0

//! The frame's commands finished, submitted and presented on a thread of
//! their own (perf 3, step P3-1b).
//!
//! wgpu validates and encodes a frame's passes in `CommandEncoder::finish`,
//! not while they are recorded: at render distance 8 `finish` and `submit`
//! take about 0.8 ms of the render thread, 1.2 to 2.2 ms at 32 (measured,
//! `docs/perf-log.md`). The renderer hands the encoder to
//! [`SubmitQueue::submit_later`] and goes on with the next frame's game work.
//!
//! Order is kept the simple way: every use of the queue through
//! [`Deref`] first waits until the frame in flight is submitted, so writes,
//! copies and submissions reach the GPU in the order the render thread made
//! them, as on one thread. Without the thread (the default, or if it cannot
//! start or has stopped) a job runs at once on the caller.
//!
//! **Off by default** (ADR-0102, 2026-11-30): that early wait leaves almost
//! nothing to overlap, and on a dedicated GPU the hand-off halved the frame
//! rate (938 → 466 fps). `UMICRAFT_SUBMIT_THREAD=1` turns it on, to measure.
//!
//! The design follows Horizon's `gfx/submit.rs` documentation
//! (`docs/sources.md`); the code is our own.

use std::ops::Deref;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Instant;

use winit::window::Window;

/// The environment variable that turns the submit thread on with `1`.
pub const SUBMIT_THREAD_VAR: &str = "UMICRAFT_SUBMIT_THREAD";

/// One frame's work for the submit thread.
pub(crate) struct Job {
    /// The frame's commands, finished on the thread (none for a present only).
    pub encoder: Option<wgpu::CommandEncoder>,
    /// The surface texture to present after the submit, if any.
    pub frame: Option<wgpu::SurfaceTexture>,
    /// The window to notify just before the present (Wayland frame pacing).
    pub window: Option<Arc<Window>>,
}

/// How a job went: the timings frame pacing records.
#[derive(Debug, Clone)]
pub(crate) struct Landing {
    /// The job's submission, to wait for its GPU work (none for a present only).
    pub submission: Option<wgpu::SubmissionIndex>,
    /// `finish` plus `submit`, in microseconds.
    pub submit_us: u32,
    /// `present`, in microseconds (0 without a surface texture).
    pub present_us: u32,
    /// When the present returned (or the submit, without one).
    pub done_at: Instant,
}

/// What the render thread and the submit thread share.
#[derive(Debug, Default)]
struct State {
    /// Jobs handed over.
    sent: u64,
    /// Jobs finished.
    landed: u64,
    /// The newest finished job's timings, until taken.
    landing: Option<Landing>,
    /// The thread stopped (it panicked): the caller runs jobs itself.
    stopped: bool,
}

#[derive(Debug, Default)]
struct Shared {
    state: Mutex<State>,
    landed: Condvar,
}

impl Shared {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        // A panic while holding the lock only leaves counters behind.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Blocks until every job sent has landed, or the thread stopped.
    fn wait(&self) {
        let mut state = self.lock();
        while state.landed < state.sent && !state.stopped {
            state = self
                .landed
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn land(&self, landing: Landing) {
        let mut state = self.lock();
        state.landed += 1;
        state.landing = Some(landing);
        self.landed.notify_all();
    }
}

/// Marks the thread stopped when it ends, even by a panic, so no caller
/// waits for jobs that will never land.
struct StopGuard(Arc<Shared>);

impl Drop for StopGuard {
    fn drop(&mut self) {
        let mut state = self.0.lock();
        state.stopped = true;
        self.0.landed.notify_all();
    }
}

/// Runs `job` on `queue` and times it.
fn run_job(queue: &wgpu::Queue, job: Job) -> Landing {
    let start = Instant::now();
    let submission = job
        .encoder
        .map(|encoder| queue.submit(Some(encoder.finish())));
    let submitted = Instant::now();
    let Some(frame) = job.frame else {
        return Landing {
            submission,
            submit_us: micros(submitted - start),
            present_us: 0,
            done_at: submitted,
        };
    };
    if let Some(window) = &job.window {
        window.pre_present_notify();
    }
    queue.present(frame);
    let done_at = Instant::now();
    Landing {
        submission,
        submit_us: micros(submitted - start),
        present_us: micros(done_at - submitted),
        done_at,
    }
}

/// Whether a value of [`SUBMIT_THREAD_VAR`] leaves the thread on.
fn threaded_from_setting(value: Option<&str>) -> bool {
    value.is_some_and(|value| value.trim() == "1")
}

fn micros(duration: std::time::Duration) -> u32 {
    duration.as_micros().min(u128::from(u32::MAX)) as u32
}

/// The renderer's queue, with frames submitted on a thread of their own.
pub(crate) struct SubmitQueue {
    queue: wgpu::Queue,
    shared: Arc<Shared>,
    jobs: Option<Sender<Job>>,
    thread: Option<JoinHandle<()>>,
}

impl SubmitQueue {
    /// Wraps `queue`; starts the submit thread when `threaded`.
    ///
    /// A thread that cannot be spawned leaves the queue working without one.
    pub(crate) fn new(queue: wgpu::Queue, threaded: bool) -> Self {
        let shared = Arc::new(Shared::default());
        let mut this = Self {
            queue,
            shared,
            jobs: None,
            thread: None,
        };
        if threaded {
            this.start_thread();
        }
        this
    }

    /// Whether `UMICRAFT_SUBMIT_THREAD` turns the thread on (`1`; off otherwise).
    pub(crate) fn threaded_from_env() -> bool {
        threaded_from_setting(std::env::var(SUBMIT_THREAD_VAR).ok().as_deref())
    }

    fn start_thread(&mut self) {
        let (jobs, received) = channel::<Job>();
        let queue = self.queue.clone();
        let shared = Arc::clone(&self.shared);
        let spawned = std::thread::Builder::new()
            .name("umicraft-submit".into())
            .spawn(move || {
                let _guard = StopGuard(Arc::clone(&shared));
                while let Ok(job) = received.recv() {
                    let landing = run_job(&queue, job);
                    shared.land(landing);
                }
            });
        match spawned {
            Ok(thread) => {
                self.jobs = Some(jobs);
                self.thread = Some(thread);
            }
            Err(error) => {
                tracing::warn!(%error, "no submit thread: frames are submitted on the render thread");
            }
        }
    }

    /// Whether jobs run on the submit thread.
    pub(crate) fn is_threaded(&self) -> bool {
        self.jobs.is_some() && !self.shared.lock().stopped
    }

    /// Hands `job` over and returns at once; runs it here without a thread.
    pub(crate) fn submit_later(&self, job: Job) {
        let job = match &self.jobs {
            Some(jobs) => {
                let mut state = self.shared.lock();
                if state.stopped {
                    drop(state);
                    job
                } else {
                    state.sent += 1;
                    drop(state);
                    match jobs.send(job) {
                        Ok(()) => return,
                        Err(returned) => {
                            self.shared.lock().sent -= 1;
                            returned.0
                        }
                    }
                }
            }
            None => job,
        };
        let landing = run_job(&self.queue, job);
        self.shared.lock().landing = Some(landing);
    }

    /// Waits until every job handed over is submitted (and presented).
    pub(crate) fn wait(&self) {
        self.shared.wait();
    }

    /// Waits for the jobs in flight, then takes the newest job's timings.
    pub(crate) fn take_landing(&self) -> Option<Landing> {
        self.wait();
        self.shared.lock().landing.take()
    }
}

impl Deref for SubmitQueue {
    type Target = wgpu::Queue;

    /// The queue, once the frame in flight is submitted: what the caller
    /// writes or submits then comes after it, as on one thread.
    fn deref(&self) -> &wgpu::Queue {
        self.wait();
        &self.queue
    }
}

impl Drop for SubmitQueue {
    fn drop(&mut self) {
        // Closing the channel ends the thread once it has run every job.
        self.jobs = None;
        if let Some(thread) = self.thread.take() {
            if thread.join().is_err() {
                tracing::warn!("the submit thread panicked");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn landing(submit_us: u32) -> Landing {
        Landing {
            submission: None,
            submit_us,
            present_us: 0,
            done_at: Instant::now(),
        }
    }

    #[test]
    fn waiting_returns_once_every_sent_job_landed() {
        let shared = Arc::new(Shared::default());
        shared.lock().sent = 2;
        let worker = {
            let shared = Arc::clone(&shared);
            std::thread::spawn(move || {
                for us in [10, 20] {
                    shared.land(landing(us));
                }
            })
        };
        shared.wait();
        let state = shared.lock();
        assert_eq!(state.landed, 2);
        assert_eq!(state.landing.as_ref().map(|l| l.submit_us), Some(20));
        drop(state);
        worker.join().expect("worker");
    }

    #[test]
    fn a_stopped_thread_never_blocks_a_waiter() {
        let shared = Arc::new(Shared::default());
        shared.lock().sent = 3;
        let guard = StopGuard(Arc::clone(&shared));
        let waiter = {
            let shared = Arc::clone(&shared);
            std::thread::spawn(move || {
                shared.wait();
                shared.lock().stopped
            })
        };
        drop(guard);
        assert!(waiter.join().expect("waiter"));
    }

    #[test]
    fn only_one_turns_the_thread_on() {
        assert!(!threaded_from_setting(None));
        assert!(threaded_from_setting(Some(" 1 ")));
        assert!(!threaded_from_setting(Some("0")));
    }
}
