use std::sync::{
    Mutex,
    atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering},
};

#[derive(Clone, Copy)]
pub struct AlgorithmStep {
    pub name: &'static str,
    pub percent: Option<u8>,
}

pub struct AlgorithmControl {
    cancelled: AtomicBool,
    last_percent: AtomicU8,
    step: Mutex<AlgorithmStep>,
}

impl AlgorithmControl {
    pub fn new(name: &'static str) -> Self {
        Self {
            cancelled: AtomicBool::new(false),
            last_percent: AtomicU8::new(u8::MAX),
            step: Mutex::new(AlgorithmStep { name, percent: None }),
        }
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    pub fn step(&self) -> AlgorithmStep {
        *self.step.lock().unwrap()
    }
}

#[derive(Clone, Copy, Default)]
pub struct AlgorithmProgress<'a>(pub Option<&'a AlgorithmControl>);

impl AlgorithmProgress<'_> {
    pub fn cancelled(self) -> bool {
        self.0.is_some_and(|control| control.cancelled.load(Ordering::Relaxed))
    }

    pub fn stage(self, name: &'static str) -> bool {
        self.update(name, None, false)
    }

    pub fn count(self, name: &'static str, completed: usize, total: usize) -> bool {
        self.report(name, completed, total, false)
    }

    pub(crate) fn finish_unit(self, name: &'static str, counter: &AtomicUsize, total: usize) -> bool {
        self.0.is_none() || self.report(name, counter.fetch_add(1, Ordering::Relaxed) + 1, total, true)
    }

    fn report(self, name: &'static str, completed: usize, total: usize, parallel: bool) -> bool {
        let Some(control) = self.0 else {
            return true;
        };
        if total == 0 {
            return !self.cancelled();
        }
        let percent = (completed.saturating_mul(100) / total).min(99) as u8;
        if completed != 0 && control.last_percent.load(Ordering::Relaxed) == percent {
            return !self.cancelled();
        }
        self.update(name, Some(percent), parallel)
    }

    fn update(self, name: &'static str, percent: Option<u8>, parallel: bool) -> bool {
        if self.cancelled() {
            return false;
        }
        if let Some(control) = self.0 {
            let mut step = control.step.lock().unwrap();
            if parallel && step.name == name && step.percent >= percent {
                return true;
            }
            if step.name != name || step.percent != percent {
                *step = AlgorithmStep { name, percent };
            }
            control
                .last_percent
                .store(percent.unwrap_or(u8::MAX), Ordering::Relaxed);
        }
        true
    }
}
