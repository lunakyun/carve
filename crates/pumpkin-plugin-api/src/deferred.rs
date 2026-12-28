//! Carve addition: host calls that can fire events run after the synchronous
//! script code has returned, with a real `.await`.
//!
//! A host call that makes the server fire an event for this plugin has to
//! suspend the export (return to the host) so the event handler can enter the
//! plugin. A plain blocking call keeps the instance busy and hangs the server.
//! Code that can't await queues the call with [`defer`]; every export drains
//! the queue with [`drain`] after its synchronous part is done.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::future::Future;
use std::sync::Mutex;

use crate::registry::LocalBoxFuture;

type Effect = Box<dyn FnOnce() -> LocalBoxFuture<'static, ()>>;

thread_local! {
    static QUEUE: RefCell<VecDeque<Effect>> = const { RefCell::new(VecDeque::new()) };
}

/// Shared by every task: thread-locals are per task here.
static HOOK: Mutex<Option<fn() -> bool>> = Mutex::new(None);

/// Wait for an async host call right here. Nothing can enter the plugin until
/// it returns, so only for calls that can't lead back into it.
pub fn wait_for<T>(call: impl Future<Output = T>) -> T {
    wit_bindgen::block_on(call)
}

/// Queue a host call. It runs, in order, before the current export returns.
pub fn defer<F, Fut>(call: F)
where
    F: FnOnce() -> Fut + 'static,
    Fut: Future<Output = ()> + 'static,
{
    QUEUE.with(|q| {
        let mut q = q.borrow_mut();
        if q.len() >= MAX_QUEUED {
            // A runaway loop must not stall the server with thousands of host calls.
            if q.len() == MAX_QUEUED {
                tracing::warn!("too many queued host calls in one run: the rest are dropped");
                // One marker entry, so the warning shows once per run.
                q.push_back(Box::new(|| Box::pin(async {})));
            }
            return;
        }
        q.push_back(Box::new(move || Box::pin(call())));
    });
}

/// Most host calls one run may queue.
const MAX_QUEUED: usize = 1000;

/// Whether a queued call is waiting.
#[must_use]
pub fn has_deferred() -> bool {
    QUEUE.with(|q| !q.borrow().is_empty())
}

/// Set the function [`drain`] calls when the queue is empty. It resumes
/// whatever waited for the queued calls and returns true if it did.
pub fn set_resume_hook(hook: fn() -> bool) {
    if let Ok(mut h) = HOOK.lock() {
        *h = Some(hook);
    }
}

/// Run queued calls (and the resume hook) until nothing is left.
pub async fn drain() {
    loop {
        let next = QUEUE.with(|q| q.borrow_mut().pop_front());
        match next {
            Some(call) => {
                call().await;
            }
            None => {
                let hook = HOOK.lock().ok().and_then(|h| *h);
                let resumed = hook.is_some_and(|h| h());
                if !resumed && !has_deferred() {
                    break;
                }
            }
        }
    }
}
