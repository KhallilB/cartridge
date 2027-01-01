//! How much work one edit may put into macros and the names and numbers they stand for.

use std::cell::Cell;

/// Counted in letters written or read again, with a fixed cost for each step.
const MOST_WORK: usize = 400_000_000;
/// What one line may take of it, so one that never ends leaves the rest checked.
const MOST_FOR_ONE: usize = MOST_WORK / 400;
const STEP: usize = 32;

#[derive(Debug)]
pub(super) struct Budget {
    left: Cell<usize>,
    for_one: Cell<usize>,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            left: Cell::new(MOST_WORK),
            for_one: Cell::new(MOST_FOR_ONE),
        }
    }
}

impl Budget {
    /// Starts on another line, or another use of a macro.
    pub fn start(&self) {
        self.for_one.set(MOST_FOR_ONE);
    }

    /// Takes one step over this many letters. Once this is `false`, the answer is "can't tell".
    pub fn spend(&self, letters: usize) -> bool {
        let work = letters.saturating_add(STEP);
        let take = |from: &Cell<usize>| {
            let left = from.get().checked_sub(work);
            from.set(left.unwrap_or(0));
            left.is_some()
        };
        take(&self.for_one) && take(&self.left)
    }

    /// Whether the line, or the whole edit, has nothing left.
    pub fn is_spent(&self) -> bool {
        self.for_one.get() == 0 || self.ran_out()
    }

    /// Whether the whole edit has nothing left.
    pub fn ran_out(&self) -> bool {
        self.left.get() == 0
    }

    #[cfg(test)]
    pub fn leave(&self, share: f64) {
        self.left.set((MOST_WORK as f64 * share) as usize);
    }

    #[cfg(test)]
    pub fn used(&self) -> f64 {
        1.0 - self.left.get() as f64 / MOST_WORK as f64
    }
}
