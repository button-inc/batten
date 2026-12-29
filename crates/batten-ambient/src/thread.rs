//! The one owner of OS threads (CLOUD-3135): a CPU fan-out over items, and
//! nothing else. A wait (a child, a pipe, a clock) is a task on the compio
//! runtime, never a thread, and every other crate forbids spawning one.

/// `each` over every item of `items` on at most `workers` threads, answers in
/// `items`' order; `None` for an item whose `each` panicked.
///
/// THE WORKSPACE'S ONE CPU FAN-OUT (CLOUD-3135): waiting on a child, a pipe or
/// a clock is a task on the call's runtime (`crate::reactor`), never a thread; only
/// work that computes is spread here, and no other crate may spawn a thread.
pub fn fan_out<T: Sync, R: Send>(
    items: &[T],
    workers: usize,
    each: &(dyn Fn(&T) -> R + Sync),
) -> Vec<Option<R>> {
    let mut slots: Vec<Option<R>> = items.iter().map(|_| None).collect();
    fan_out_arriving(items, workers, each, &mut |at, done| {
        if let Some(slot) = slots.get_mut(at) {
            *slot = Some(done);
        }
        true
    });
    slots
}

/// [`fan_out`], each answer handed to `arrived` on the CALLING thread the
/// moment its item finishes, with the item's index; `arrived` answering
/// `false` takes no further item. Arrival order is completion order.
#[expect(
    clippy::disallowed_methods,
    reason = "the one owner of OS threads, at most `workers` of them: every other crate forbids spawning one"
)]
pub fn fan_out_arriving<T: Sync, R: Send>(
    items: &[T],
    workers: usize,
    each: &(dyn Fn(&T) -> R + Sync),
    arrived: &mut dyn FnMut(usize, R) -> bool,
) {
    let workers = workers.clamp(1, items.len().max(1));
    if workers == 1 {
        for (at, item) in items.iter().enumerate() {
            if !arrived(at, each(item)) {
                return;
            }
        }
        return;
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let stopped = std::sync::atomic::AtomicBool::new(false);
    let (sent, arrivals) = std::sync::mpsc::channel::<(usize, R)>();
    std::thread::scope(|scope| {
        for _ in 0..workers {
            let sent = sent.clone();
            let (next, stopped) = (&next, &stopped);
            let _ = scope.spawn(move || {
                while !stopped.load(std::sync::atomic::Ordering::Relaxed) {
                    let at = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(item) = items.get(at) else {
                        break;
                    };
                    if sent.send((at, each(item))).is_err() {
                        break;
                    }
                }
            });
        }
        drop(sent);
        for (at, done) in arrivals {
            if !arrived(at, done) {
                stopped.store(true, std::sync::atomic::Ordering::Relaxed);
                break;
            }
        }
    });
}

/// `first` and `second` run at once, on two threads this call owns, and both
/// answers come back once both end: structured join-two, as `rayon::join` is.
/// For work whose SUBJECT is concurrency (a waiter parked while another side
/// acts); a wait on IO is a compio task, never this.
///
/// # Panics
///
/// When either side panics: its panic is resumed here.
#[expect(
    clippy::disallowed_methods,
    reason = "the one owner of OS threads, one of them, joined when `second` has answered: every other crate forbids spawning one"
)]
pub fn both<A: Send, B>(first: impl FnOnce() -> A + Send, second: impl FnOnce() -> B) -> (A, B) {
    // `second` runs on the calling thread, so it need not be `Send`.
    std::thread::scope(|scope| {
        let other = scope.spawn(first);
        let mine = second();
        let theirs = other
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
        (theirs, mine)
    })
}
