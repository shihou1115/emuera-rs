//! Small order-preserving parallel helpers for loading (no thread pool dependency).

use std::sync::{Condvar, Mutex, OnceLock};

const MAX_LOAD_WORKERS: usize = 8;

static MEMORY_RECLAIM_HOOK: OnceLock<fn()> = OnceLock::new();

/// Registers a process-wide allocator reclamation callback (e.g. `mi_collect(true)`).
pub fn set_memory_reclaim_hook(hook: fn()) {
    let _ = MEMORY_RECLAIM_HOOK.set(hook);
}

/// Hints the global allocator to purge freed/abandoned arena pages back to the OS.
pub fn reclaim_memory() {
    if let Some(hook) = MEMORY_RECLAIM_HOOK.get() {
        hook();
    }
}

/// Stack of worker threads: like the loading thread itself (CLI / GUI session, 256 MB), since a
/// `{ ... }` block of thousands of joined lines parses into a very deep expression tree.
/// Only reserved address space; pages are committed as the stack actually grows.
pub const WORKER_STACK_SIZE: usize = 256 * 1024 * 1024;

/// Number of worker threads to use for `items` units of work (at most `max`).
pub fn worker_count(items: usize, max: usize) -> usize {
    std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(max)
        .min(items)
}

/// Runs `produce` over `items` on worker threads and hands the results to `consume` on the
/// calling thread in item order, as soon as each next result is ready. Runs inline when there
/// is at most one item or one CPU.
pub fn for_each_ordered<T: Sync, R: Send>(
    items: &[T],
    produce: impl Fn(&T) -> R + Sync,
    mut consume: impl FnMut(usize, R),
) {
    let workers = worker_count(items.len(), MAX_LOAD_WORKERS);
    if workers <= 1 {
        for (i, item) in items.iter().enumerate() {
            consume(i, produce(item));
        }
        return;
    }
    let window = (workers * 2).max(8);
    struct WindowState {
        next: usize,
        consumed: usize,
        done: bool,
    }
    let state = Mutex::new(WindowState {
        next: 0,
        consumed: 0,
        done: false,
    });
    let cvar = Condvar::new();
    std::thread::scope(|scope| {
        struct DoneGuard<'a> {
            state: &'a Mutex<WindowState>,
            cvar: &'a Condvar,
        }
        impl Drop for DoneGuard<'_> {
            fn drop(&mut self) {
                let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
                guard.done = true;
                self.cvar.notify_all();
            }
        }
        struct WorkerPanicGuard<'a> {
            state: &'a Mutex<WindowState>,
            cvar: &'a Condvar,
        }
        impl Drop for WorkerPanicGuard<'_> {
            fn drop(&mut self) {
                if std::thread::panicking() {
                    let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    guard.done = true;
                    self.cvar.notify_all();
                }
            }
        }
        let _done_guard = DoneGuard {
            state: &state,
            cvar: &cvar,
        };
        let (tx, rx) = std::sync::mpsc::channel();
        for _ in 0..workers {
            let tx = tx.clone();
            let (state, cvar, produce) = (&state, &cvar, &produce);
            std::thread::Builder::new()
                .stack_size(WORKER_STACK_SIZE)
                .spawn_scoped(scope, move || {
                    let _panic_guard = WorkerPanicGuard { state, cvar };
                    loop {
                        let i = {
                            let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
                            while !guard.done
                                && guard.next < items.len()
                                && guard.next - guard.consumed >= window
                            {
                                guard = cvar.wait(guard).unwrap_or_else(|e| e.into_inner());
                            }
                            if guard.done || guard.next >= items.len() {
                                break;
                            }
                            let i = guard.next;
                            guard.next += 1;
                            i
                        };
                        if tx.send((i, produce(&items[i]))).is_err() {
                            let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
                            guard.done = true;
                            cvar.notify_all();
                            break;
                        }
                    }
                })
                .expect("failed to spawn loader thread");
        }
        drop(tx);
        let mut pending = std::collections::HashMap::new();
        let mut want = 0;
        for (i, result) in rx {
            pending.insert(i, result);
            let mut advanced = false;
            while let Some(result) = pending.remove(&want) {
                consume(want, result);
                want += 1;
                advanced = true;
            }
            if advanced {
                let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
                guard.consumed = want;
                cvar.notify_all();
            }
        }
    });
}

/// Like [`for_each_ordered`], collecting the results in item order.
pub fn map_ordered<T: Sync, R: Send>(items: &[T], produce: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let mut out = Vec::with_capacity(items.len());
    for_each_ordered(items, produce, |_, r| out.push(r));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn results_come_back_in_item_order() {
        let items: Vec<u64> = (0..500).collect();
        // Uneven work so workers finish out of order.
        let out = map_ordered(&items, |&n| {
            let mut x = n;
            for _ in 0..(n % 7) * 1000 {
                x = x.wrapping_mul(6364136223846793005).wrapping_add(1);
            }
            (n, x)
        });
        assert_eq!(out.len(), 500);
        assert!(out.iter().enumerate().all(|(i, (n, _))| *n == i as u64));
        let mut seen = Vec::new();
        for_each_ordered(&items, |&n| n * 2, |i, r| seen.push((i, r)));
        assert!(seen.iter().enumerate().all(|(i, &(j, r))| i == j && r == 2 * i as u64));
    }

    #[test]
    fn slow_first_item_does_not_deadlock_bounded_window() {
        let items: Vec<usize> = (0..128).collect();
        let mut out = Vec::with_capacity(items.len());
        for_each_ordered(
            &items,
            |&n| {
                if n == 0 {
                    std::thread::sleep(std::time::Duration::from_millis(60));
                }
                n
            },
            |i, r| {
                assert_eq!(i, out.len());
                out.push(r);
            },
        );
        assert_eq!(out, items);
    }

    #[test]
    fn producer_panic_propagates_instead_of_deadlocking() {
        // Without the worker panic guard, the consumer waits forever for the panicked item while the
        // surviving workers park on the full window holding their senders.
        let items: Vec<usize> = (0..256).collect();
        let mut consumed = Vec::new();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            for_each_ordered(
                &items,
                |&n| {
                    if n == 3 {
                        panic!("producer failed on item 3");
                    }
                    n
                },
                |i, _| consumed.push(i),
            );
        }));
        assert!(result.is_err(), "the worker panic must reach the caller");
        // Results are only ever handed over in order, so nothing past the failed item is consumed.
        assert!(consumed.iter().enumerate().all(|(i, &n)| i == n && n < 3), "{consumed:?}");
    }

    #[test]
    fn memory_reclaim_hook_invokes_registered_callback() {
        use std::sync::atomic::{AtomicBool, Ordering};
        static CALLED: AtomicBool = AtomicBool::new(false);
        fn mark() {
            CALLED.store(true, Ordering::SeqCst);
        }
        set_memory_reclaim_hook(mark);
        reclaim_memory();
        assert!(CALLED.load(Ordering::SeqCst));
    }
}
