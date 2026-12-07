use std::{collections::{HashMap, VecDeque}, sync::{Arc, Mutex, atomic::{AtomicU64, Ordering}}};
use tokio::sync::{Notify, Semaphore, OwnedSemaphorePermit, watch};

use crate::LlmError;

#[derive(Clone, Debug)]
pub struct CancelToken {
    id: u64,
    tx: watch::Sender<CancelState>,
    rx: watch::Receiver<CancelState>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CancelState {
    Pending,
    Preempted,
    Cancelled,
}

impl Default for CancelToken {
    fn default() -> Self {
        Self::new()
    }
}

impl CancelToken {
    pub fn new() -> Self {
        static NEXT_ID: AtomicU64 = AtomicU64::new(1);
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = watch::channel(CancelState::Pending);
        Self { id, tx, rx }
    }

    pub fn is_same(&self, other: &Self) -> bool {
        self.id == other.id
    }

    pub fn cancel(&self) {
        self.tx.send_replace(CancelState::Cancelled);
    }

    fn preempt(&self) {
        self.tx.send_if_modified(|state| {
            if *state != CancelState::Pending {
                return false;
            }
            *state = CancelState::Preempted;
            true
        });
    }

    pub fn is_cancelled(&self) -> bool {
        self.error().is_some()
    }

    pub fn error(&self) -> Option<LlmError> {
        match *self.rx.borrow() {
            CancelState::Pending => None,
            CancelState::Preempted => Some(LlmError::Preempted),
            CancelState::Cancelled => Some(LlmError::Cancelled),
        }
    }

    pub async fn cancelled(&self) {
        let _ = self.rx.clone().wait_for(|state| *state != CancelState::Pending).await;
    }
}

pub(crate) async fn cancellable<T>(
    cancel: Option<&CancelToken>,
    work: impl Future<Output = Result<T, LlmError>>,
) -> Result<T, LlmError> {
    match cancel {
        Some(token) => tokio::select! {
            biased;
            () = token.cancelled() => Err(token.error().unwrap_or(LlmError::Cancelled)),
            result = work => result,
        },
        None => work.await,
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum LlmPriority {
    High,
    Low,
}

#[derive(Default)]
struct LocalState {
    active: bool,
    preempt: Option<CancelToken>,
    queue: VecDeque<(LlmPriority, Arc<Notify>)>,
}

#[derive(Clone)]
pub struct LlmScheduler {
    local: Arc<Mutex<LocalState>>,
    remote: Arc<Semaphore>,
}

impl Default for LlmScheduler {
    fn default() -> Self {
        Self::new(4)
    }
}

impl LlmScheduler {
    pub fn new(remote_concurrency: usize) -> Self {
        Self {
            local: Arc::default(),
            remote: Arc::new(Semaphore::new(remote_concurrency.clamp(1, Semaphore::MAX_PERMITS))),
        }
    }

    pub async fn acquire(
        &self,
        is_loopback: bool,
        priority: LlmPriority,
        task_cancel: Option<&CancelToken>,
        preemptible: bool,
    ) -> Result<LlmPermit, LlmError> {
        cancellable(task_cancel, async {
            if !is_loopback {
                let permit = self.remote.clone().acquire_owned().await.expect("semaphore stays open");
                return Ok(LlmPermit { local: None, _remote: Some(permit) });
            }

            let waiter = Waiter {
                local: &self.local,
                wake: Arc::new(Notify::new()),
                priority,
            };
            waiter.enqueue();
            loop {
                {
                    let mut state = self.local.lock().unwrap_or_else(|e| e.into_inner());
                    if !state.active && state.queue.front().is_some_and(|(_, wake)| Arc::ptr_eq(wake, &waiter.wake)) {
                        state.queue.pop_front();
                        state.active = true;
                        state.preempt = if priority == LlmPriority::Low && preemptible {
                            task_cancel.cloned()
                        } else {
                            None
                        };
                        return Ok(LlmPermit { local: Some(self.local.clone()), _remote: None });
                    }
                }
                waiter.wake.notified().await;
            }
        }).await
    }
}

struct Waiter<'a> {
    local: &'a Mutex<LocalState>,
    wake: Arc<Notify>,
    priority: LlmPriority,
}

impl Waiter<'_> {
    fn enqueue(&self) {
        let mut state = self.local.lock().unwrap_or_else(|e| e.into_inner());
        let index = if self.priority == LlmPriority::High {
            if let Some(token) = &state.preempt {
                token.preempt();
            }
            state.queue.iter().position(|(priority, _)| *priority == LlmPriority::Low)
                .unwrap_or(state.queue.len())
        } else {
            state.queue.len()
        };
        state.queue.insert(index, (self.priority, self.wake.clone()));
    }
}

impl Drop for Waiter<'_> {
    fn drop(&mut self) {
        let mut state = self.local.lock().unwrap_or_else(|e| e.into_inner());
        state.queue.retain(|(_, wake)| !Arc::ptr_eq(wake, &self.wake));
        if !state.active && let Some((_, wake)) = state.queue.front() {
            wake.notify_one();
        }
    }
}

pub struct LlmPermit {
    local: Option<Arc<Mutex<LocalState>>>,
    _remote: Option<OwnedSemaphorePermit>,
}

impl Drop for LlmPermit {
    fn drop(&mut self) {
        if let Some(local) = &self.local {
            let mut state = local.lock().unwrap_or_else(|e| e.into_inner());
            state.active = false;
            state.preempt = None;
            if let Some((_, wake)) = state.queue.front() {
                wake.notify_one();
            }
        }
    }
}

#[derive(Default)]
pub struct RequestRegistry {
    entries: Mutex<HashMap<String, CancelToken>>,
}

impl RequestRegistry {
    pub fn register(&self, id: &str) -> CancelToken {
        let token = CancelToken::new();
        if let Some(previous) = self.entries.lock().unwrap_or_else(|e| e.into_inner()).insert(id.to_owned(), token.clone()) {
            previous.cancel();
        }
        token
    }

    pub fn cancel(&self, id: &str) -> bool {
        let entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(token) = entries.get(id) {
            token.cancel();
            true
        } else {
            false
        }
    }

    /// Removes `id` unconditionally. Prefer [`Self::remove_token`] when a newer request may have
    /// replaced an earlier one with the same `id`.
    pub fn remove(&self, id: &str) {
        self.entries.lock().unwrap_or_else(|e| e.into_inner()).remove(id);
    }

    /// Removes `id` only if the currently registered token matches `token`, preventing a finished
    /// superseded request from removing a newer request's cancel token.
    pub fn remove_token(&self, id: &str, token: &CancelToken) -> bool {
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        if entries.get(id).is_some_and(|current| current.is_same(token)) {
            entries.remove(id);
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod registry_tests {
    use super::*;

    #[test]
    fn superseded_request_cannot_remove_its_replacement() {
        let registry = RequestRegistry::default();
        let old = registry.register("job");
        let new = registry.register("job");
        assert!(!registry.remove_token("job", &old));
        assert!(registry.cancel("job"));
        assert!(registry.remove_token("job", &new.clone()));
        assert!(!registry.cancel("job"));
    }
}
