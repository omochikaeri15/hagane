use std::fmt::Display;
use std::sync::{Mutex, PoisonError};

pub(crate) const STEPS: usize = 5;
pub(crate) const SERVER_STEPS: usize = 8;
const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
const SCALE: f64 = 1024.0;

pub(crate) fn info(text: impl Display) -> String {
    format!("  • {text}")
}

pub(crate) fn work(text: impl Display) -> String {
    format!("  + {text}")
}

pub(crate) fn done(text: impl Display) -> String {
    format!("  ~ {text}")
}

pub(crate) fn warn(text: impl Display) -> String {
    format!("  ? {text}")
}

pub fn fail(text: impl Display) -> String {
    format!("  ! {text}")
}

pub(crate) fn size(bytes: u64) -> String {
    let mut value = bytes as f64;
    let mut unit = 0;

    while value >= SCALE && unit + 1 < UNITS.len() {
        value /= SCALE;
        unit += 1;
    }

    match unit {
        0 => format!("{bytes} {}", UNITS[0]),
        _ => format!("{value:.2} {}", UNITS[unit]),
    }
}

pub(crate) struct Steps {
    total: usize,
    marks: usize,
    next: Mutex<usize>,
}

impl Steps {
    pub(crate) fn new(total: usize, marks: usize) -> Self {
        Self { total, marks, next: Mutex::new(1) }
    }

    pub(crate) fn reached(&self, count: usize, say: impl FnOnce()) {
        let mut next = self.next.lock().unwrap_or_else(PoisonError::into_inner);
        let mut crossed = false;

        while *next <= self.marks && count >= (self.total * *next).div_ceil(self.marks) {
            *next += 1;
            crossed = true;
        }

        if crossed {
            say();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    fn said(total: usize, marks: usize) -> Vec<usize> {
        let steps = Steps::new(total, marks);
        let said = RefCell::new(Vec::new());

        for count in 1..=total {
            steps.reached(count, || said.borrow_mut().push(count));
        }

        said.into_inner()
    }

    // Long work reports a set number of times however many files it has, short work once per file at most.
    #[test]
    fn work_reports_at_each_mark_and_always_at_the_end() {
        assert_eq!(said(100, STEPS), [20, 40, 60, 80, 100]);
        assert_eq!(said(390, SERVER_STEPS), [49, 98, 147, 195, 244, 293, 342, 390]);
        assert_eq!(said(7, STEPS), [2, 3, 5, 6, 7]);
        assert_eq!(said(2, STEPS), [1, 2]);
    }

    #[test]
    fn sizes_read_in_the_largest_whole_unit() {
        assert_eq!(size(512), "512 B");
        assert_eq!(size(1536), "1.50 KB");
        assert_eq!(size(1_395_864_371), "1.30 GB");
    }
}
