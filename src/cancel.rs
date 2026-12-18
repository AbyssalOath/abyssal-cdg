//! Stopping a long export part-way: the export dialog's Cancel button sets
//! a shared flag, and each slow step (the video's frame loop, vocal
//! separation's model passes, the gaps between outputs) checks it and
//! returns [`Cancelled`], so the caller can tell a cancel from a failure.

use std::sync::atomic::{AtomicBool, Ordering};

/// The error a step returns when it stopped because the user cancelled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cancelled;

impl std::fmt::Display for Cancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("cancelled")
    }
}

impl std::error::Error for Cancelled {}

/// Has the user asked to stop?
pub fn requested(flag: &AtomicBool) -> bool {
    flag.load(Ordering::Relaxed)
}

/// `Err(Cancelled)` once the user has asked to stop.
pub fn check(flag: &AtomicBool) -> anyhow::Result<()> {
    if requested(flag) {
        Err(Cancelled.into())
    } else {
        Ok(())
    }
}

/// Did `e` (or anything it wraps) come from a cancel?
pub fn is_cancelled(e: &anyhow::Error) -> bool {
    e.chain().any(|c| c.is::<Cancelled>())
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Context;

    #[test]
    fn a_cancel_is_recognized_even_when_wrapped() {
        let flag = AtomicBool::new(false);
        assert!(check(&flag).is_ok());
        flag.store(true, Ordering::Relaxed);
        let e = check(&flag).context("vocal separation failed").unwrap_err();
        assert!(is_cancelled(&e));
        assert!(!is_cancelled(&anyhow::anyhow!("disk full")));
    }
}
