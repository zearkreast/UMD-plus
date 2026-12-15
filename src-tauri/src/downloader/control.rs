//! Pause / cancel signalling for an in-flight download.
//!
//! Download loops check [`TaskControl::interrupted`] between chunks and unwind
//! so paused transfers do not hold connections open; resuming starts a fresh
//! ranged request.

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

const RUNNING: u8 = 0;
const PAUSED: u8 = 1;
const CANCELED: u8 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlState {
    Running,
    Paused,
    Canceled,
}

#[derive(Debug)]
pub struct TaskControl {
    state: AtomicU8,
}

impl Default for TaskControl {
    fn default() -> Self {
        Self::new()
    }
}

impl TaskControl {
    pub fn new() -> Self {
        Self {
            state: AtomicU8::new(RUNNING),
        }
    }

    pub fn shared() -> Arc<Self> {
        Arc::new(Self::new())
    }

    pub fn state(&self) -> ControlState {
        match self.state.load(Ordering::Acquire) {
            PAUSED => ControlState::Paused,
            CANCELED => ControlState::Canceled,
            _ => ControlState::Running,
        }
    }

    pub fn pause(&self) {
        // Cancelling is final: a late pause must not revive a cancelled task.
        let _ = self.state.compare_exchange(
            RUNNING,
            PAUSED,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
    }

    pub fn cancel(&self) {
        self.state.store(CANCELED, Ordering::Release);
    }

    /// True when a transfer loop should stop, for either pause or cancel.
    /// The caller inspects [`Self::state`] afterwards to tell them apart.
    pub fn interrupted(&self) -> bool {
        self.state() != ControlState::Running
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_running() {
        assert_eq!(TaskControl::new().state(), ControlState::Running);
        assert!(!TaskControl::new().interrupted());
    }

    #[test]
    fn pause_interrupts_without_canceling() {
        let control = TaskControl::new();
        control.pause();
        assert_eq!(control.state(), ControlState::Paused);
        assert!(control.interrupted());
    }

    #[test]
    fn cancel_wins_over_a_later_pause() {
        let control = TaskControl::new();
        control.cancel();
        control.pause();
        assert_eq!(control.state(), ControlState::Canceled);
        assert!(control.interrupted());
    }
}
