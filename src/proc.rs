//! A cloneable process handle, so one child can live in a global slot and in a
//! local variable at the same time (the tests own their own throwaway xray).

use std::process::Child;
use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
pub struct Process(Arc<Mutex<Option<Child>>>);

impl Process {
    pub fn new(child: Child) -> Process {
        Process(Arc::new(Mutex::new(Some(child))))
    }

    /// Still running?
    pub fn is_alive(&self) -> bool {
        let mut guard = self.0.lock().unwrap();
        match guard.as_mut() {
            Some(child) => matches!(child.try_wait(), Ok(None)),
            None => false,
        }
    }

    /// Exit code when the process already finished.
    pub fn exit_code(&self) -> Option<i32> {
        let mut guard = self.0.lock().unwrap();
        match guard.as_mut() {
            Some(child) => match child.try_wait() {
                Ok(Some(status)) => Some(status.code().unwrap_or(-1)),
                _ => None,
            },
            None => None,
        }
    }

    pub fn pid(&self) -> Option<u32> {
        self.0.lock().unwrap().as_ref().map(|child| child.id())
    }

    /// Terminate, wait briefly, then make sure it is gone.
    pub fn stop(&self) {
        let mut guard = self.0.lock().unwrap();
        if let Some(mut child) = guard.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    pub fn is_same(&self, other: &Process) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
