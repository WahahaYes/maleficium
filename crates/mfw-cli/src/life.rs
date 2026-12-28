//! How long the app runs: while it has a window or an agent is connected, and
//! for a while after the last of them left. An app that nobody comes to ends
//! after the same while.

use std::time::Duration;

use tokio::sync::watch;
use tokio::time::timeout;

/// How long the app waits for a window or an agent.
pub const WAIT: Duration = Duration::from_secs(10);

/// The life of one app. Clones are the same one.
#[derive(Clone)]
pub struct Life {
    state: watch::Sender<State>,
    wait: Duration,
}

#[derive(Default)]
struct State {
    /// How many [`Stay`]s there are.
    stays: usize,
    /// Once it is, it stays so, and nothing new comes in.
    over: bool,
}

/// Something that keeps the app running until it is dropped.
pub struct Stay(Life);

impl Drop for Stay {
    fn drop(&mut self) {
        self.0.state.send_modify(|state| state.stays -= 1);
    }
}

impl Life {
    pub fn new(wait: Duration) -> Self {
        Self {
            state: watch::Sender::default(),
            wait,
        }
    }

    /// Keeps the app running. None once its life is over.
    pub fn stay(&self) -> Option<Stay> {
        let stays = self.state.send_if_modified(|state| {
            state.stays += usize::from(!state.over);
            !state.over
        });
        stays.then(|| Stay(self.clone()))
    }

    /// Ends it, whatever stays.
    pub fn end(&self) {
        self.state.send_modify(|state| state.over = true);
    }

    pub(crate) fn is_over(&self) -> bool {
        self.state.borrow().over
    }

    /// Waits until nothing has stayed for the whole wait, and ends it then.
    pub(crate) async fn unused(&self) {
        let mut seen = self.state.subscribe();
        loop {
            let unused = seen.borrow_and_update().stays == 0;
            let wait = if unused { self.wait } else { Duration::MAX };
            if timeout(wait, seen.changed()).await.is_ok() {
                continue;
            }
            // Under the lock that `stay` takes: whoever comes is in before
            // this, and the wait starts over, or is told that it is over.
            let over = self.state.send_if_modified(|state| {
                let over = !seen.has_changed().unwrap_or(false);
                state.over |= over;
                over
            });
            if over {
                return;
            }
        }
    }
}
