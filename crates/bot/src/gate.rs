use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

struct Held {
    holders: usize,
    freed: Instant,
}

pub(crate) struct Gate {
    held: Mutex<Held>,
    opened: Condvar,
}

pub(crate) struct Hold(Arc<Gate>);

impl Gate {
    pub(crate) fn new() -> Self {
        Self { held: Mutex::new(Held { holders: 0, freed: Instant::now() }), opened: Condvar::new() }
    }

    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn hold(self: &Arc<Self>) -> Hold {
        self.held().holders += 1;

        Hold(Arc::clone(self))
    }

    pub(crate) fn shut(&self) -> bool {
        self.held().holders > 0
    }

    pub(crate) fn pass(&self) {
        let mut held = self.held();

        while held.holders > 0 {
            held = self.opened.wait(held).unwrap_or_else(PoisonError::into_inner);
        }
    }

    pub(crate) fn quiet(&self) -> Duration {
        let held = self.held();

        if held.holders > 0 { Duration::ZERO } else { held.freed.elapsed() }
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        let mut held = self.0.held();

        held.holders = held.holders.saturating_sub(1);
        held.freed = Instant::now();

        if held.holders == 0 {
            self.0.opened.notify_all();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Two people can be served at once, and the idle work waits for both.
    #[test]
    fn the_gate_opens_once_everyone_is_done() {
        let gate = Arc::new(Gate::new());
        let (first, second) = (gate.hold(), gate.hold());

        drop(first);
        assert!(gate.shut());
        assert_eq!(gate.quiet(), Duration::ZERO);

        drop(second);
        assert!(!gate.shut());
        gate.pass();
    }
}
