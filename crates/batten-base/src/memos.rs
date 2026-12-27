//! What one run's modules each keep for that run, held without naming them
//! (CLOUD-2904 AU30).
//!
//! The run's parse cache is read by nearly every module, so a field per
//! module's memo made it depend on each of them and tied them all into one
//! cycle. Here the KEY IS THE TYPE: a module declares its own memo type and asks
//! for it, and the carrier knows none.

use std::any::Any;
use std::sync::OnceLock;

/// One value per type, each made by its `Default` on the first ask and kept as
/// long as this is. Append-only, so an answer is a plain borrow and no ask
/// waits on a lock another holds.
#[derive(Default)]
pub struct Memos {
    first: OnceLock<Box<Slot>>,
}

struct Slot {
    value: Box<dyn Any + Send + Sync>,
    next: OnceLock<Box<Slot>>,
}

impl Memos {
    /// Nothing kept yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            first: OnceLock::new(),
        }
    }

    /// The one `T` kept here, made on the first ask.
    pub fn of<T: Default + Send + Sync + 'static>(&self) -> &T {
        let mut link = &self.first;
        loop {
            // A link another thread filled first holds its value, not ours: the
            // walk goes on from it, so two first asks never lose either.
            let slot = link.get_or_init(|| {
                Box::new(Slot {
                    value: Box::new(T::default()),
                    next: OnceLock::new(),
                })
            });
            if let Some(found) = slot.value.downcast_ref::<T>() {
                return found;
            }
            link = &slot.next;
        }
    }
}

impl std::fmt::Debug for Memos {
    /// The values are other modules', so their count is named and nothing else.
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let kept = std::iter::successors(self.first.get(), |slot| slot.next.get()).count();
        write!(out, "Memos({kept})")
    }
}

#[cfg(test)]
mod tests {
    use super::Memos;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[derive(Default)]
    struct Fetched(AtomicUsize);
    #[derive(Default)]
    struct Marked(AtomicUsize);

    #[test]
    fn each_type_keeps_its_own_value_and_every_ask_reads_the_same_one() {
        let memos = Memos::new();
        memos.of::<Fetched>().0.store(3, Ordering::SeqCst);
        memos.of::<Marked>().0.store(5, Ordering::SeqCst);
        assert_eq!(memos.of::<Fetched>().0.load(Ordering::SeqCst), 3);
        assert_eq!(memos.of::<Marked>().0.load(Ordering::SeqCst), 5);
        assert_eq!(format!("{memos:?}"), "Memos(2)");
    }

    #[test]
    fn two_runs_keep_two_values() {
        let (one, other) = (Memos::new(), Memos::new());
        one.of::<Fetched>().0.store(3, Ordering::SeqCst);
        assert_eq!(other.of::<Fetched>().0.load(Ordering::SeqCst), 0);
    }
}
