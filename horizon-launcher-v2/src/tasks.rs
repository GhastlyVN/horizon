//! Background jobs and the messages they send back to the UI.

use crate::models::Outcome;
use eframe::egui;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub enum Event {
    Progress {
        task: u64,
        text: String,
        frac: Option<f32>,
    },
    Done {
        task: u64,
        outcome: Outcome,
    },
    Failed {
        task: u64,
        message: String,
    },
    /// A worker's side channel (device code, game exit) that does not finish the job.
    Later(Outcome),
}

/// What a running worker may use: progress, cancellation and a way to push side messages.
pub struct Job {
    pub id: u64,
    pub tx: std::sync::mpsc::Sender<Event>,
    pub cancel: Arc<AtomicBool>,
    pub ctx: egui::Context,
    pub(crate) last: Mutex<Instant>,
}

impl Job {
    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    pub fn progress(&self, text: impl Into<String>, frac: Option<f32>) {
        let mut last = self.last.lock().unwrap();
        let now = Instant::now();
        let important = frac.is_none_or(|f| f <= 0.0 || f >= 1.0);
        if !important && now.duration_since(*last) < Duration::from_millis(80) {
            return;
        }
        *last = now;
        drop(last);
        let _ = self.tx.send(Event::Progress {
            task: self.id,
            text: text.into(),
            frac,
        });
        self.ctx.request_repaint();
    }

    pub fn later(&self, outcome: Outcome) {
        let _ = self.tx.send(Event::Later(outcome));
        self.ctx.request_repaint();
    }
}

/// Runs `work` on a worker thread. The closure returns the outcome that finishes the task.
pub fn spawn<F>(
    ctx: &egui::Context,
    tx: std::sync::mpsc::Sender<Event>,
    id: u64,
    cancel: Arc<AtomicBool>,
    work: F,
) where
    F: FnOnce(&Job) -> Result<Outcome, String> + Send + 'static,
{
    let job = Job {
        id,
        tx,
        cancel,
        ctx: ctx.clone(),
        last: Mutex::new(Instant::now() - Duration::from_secs(1)),
    };
    std::thread::spawn(move || {
        let result = work(&job);
        let event = match result {
            Ok(outcome) => Event::Done { task: id, outcome },
            Err(message) => Event::Failed { task: id, message },
        };
        let _ = job.tx.send(event);
        job.ctx.request_repaint();
    });
}
