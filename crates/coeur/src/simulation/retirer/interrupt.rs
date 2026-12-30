// SPDX-FileCopyrightText: 2026 ArtCraft Team and the PhotoCraft contributors
// SPDX-License-Identifier: MIT
// Repris de PhotoCraft (github.com/storytold/photocraft, e3a4bb5, crates/algo/src/interrupt.rs) ; réduit à un drapeau d'annulation (`AtomicBool`), sans avancement.

//! Cooperative cancellation for long operations.

use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(test)]
static NEVER: AtomicBool = AtomicBool::new(false);

/// Cancellation check for one long operation. Cheap to copy.
#[derive(Clone, Copy)]
pub(super) struct Interrupt<'a> {
    cancel: &'a AtomicBool,
}

impl<'a> Interrupt<'a> {
    /// Never cancelled.
    #[cfg(test)]
    pub(super) const NONE: Interrupt<'static> = Interrupt { cancel: &NEVER };

    pub(super) fn new(cancel: &'a AtomicBool) -> Self {
        Self { cancel }
    }

    /// Has the operation been cancelled? Algorithms stop as soon as they see `true`.
    pub(super) fn cancelled(self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    /// `Err(Cancelled)` once cancelled, for `?` in loops.
    pub(super) fn check(self) -> Result<(), Cancelled> {
        if self.cancelled() {
            Err(Cancelled)
        } else {
            Ok(())
        }
    }
}

/// Returned by an operation that stopped because its [`Interrupt`] was cancelled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Cancelled;
