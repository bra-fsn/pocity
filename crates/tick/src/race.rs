//! Test seam: runs a hook between a stage's decisions and its writes.
//!
//! The race tests of `crates/tick/tests` use it to make a wallet change at the
//! moment the stage has decided from the balance it read and has not posted
//! yet, which is the only window in which a charge can find the payer short.
//! Nothing is installed in production, and [`fire`] then costs one uncontended
//! lock.

use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;

/// A boxed future the hook returns.
pub type HookFuture = Pin<Box<dyn Future<Output = ()> + Send>>;

type Hook = Box<dyn FnOnce() -> HookFuture + Send>;

static HOOK: Mutex<Option<(&'static str, Hook)>> = Mutex::new(None);

/// Runs `hook` once, the next time stage `stage` reaches its write phase.
/// Replaces an installed hook.
pub fn install_once<F>(stage: &'static str, hook: F)
where
    F: FnOnce() -> HookFuture + Send + 'static,
{
    let mut slot = HOOK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *slot = Some((stage, Box::new(hook)));
}

/// Removes an installed hook that never ran.
pub fn clear() {
    let mut slot = HOOK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *slot = None;
}

/// Called by the stage runner after the decisions, before the writes.
pub(crate) async fn fire(stage: &str) {
    let hook = {
        let mut slot = HOOK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match slot.take() {
            Some((wanted, hook)) if wanted == stage => Some(hook),
            other => {
                *slot = other;
                None
            }
        }
    };
    if let Some(hook) = hook {
        hook().await;
    }
}
