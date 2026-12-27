//! The per-context sighting store: which arm a refusal gets in one context,
//! and the legend once per epoch (CLOUD-2075, CLOUD-2145).
//!
//! Moved out of `refusal` (CLOUD-2904): a [`crate::refusal::Refusal`] is a
//! value, and this is the store that reads `$GIT_DIR` and writes under it, so
//! the value can move to a crate of its own while the store stays with the
//! repository access it needs.

use std::path::Path;

use crate::refusal::{Arm, Refusal};

/// Where the per-session sightings live, under `$GIT_DIR`.
///
/// A FACT ABOUT THIS SESSION, NOT A RECEIPT: nothing here attests that a decision
/// was taken, it records that a sentence has been read. Filing it beside the
/// receipts would put a note where every reader expects a claim.
const STORE: &str = "batten-sightings";

/// Whether this RULE has already explained itself this session, marking it if
/// not (CLOUD-1386, re-keyed by CLOUD-1637).
///
/// **KEYED ON THE PAIR — the rule AND the class — because each alone is wrong in
/// one direction, and both directions were measured.**
///
/// It digested the CLASS TOKEN for its whole life, on the premise that the class
/// is what gets explained. That holds only where a class has one raiser, and it
/// does not for the native-kind population: `[[rule]]` rows of kind `shape`,
/// `receipt`, `forbid`, `pipeline`, `command`, `ratchet` and `secrets` declare no
/// class of their own and raise the kind's native one, so every plain `shape`
/// row (eleven in this config when CLOUD-1806 counted) raises `call name
/// refused` and ten `receipt` rows share four classes. Under a token key the
/// first `shape` row to fire consumed the sighting for all of them, and the
/// next row's FIRST firing rendered as a repeat with its
/// rule-specific remedy never pointed at. CLOUD-1637's second amendment is where
/// that was corrected, and it prescribed the rule id.
///
/// **The rule id alone is wrong the other way, which the amendment did not
/// count.** A rule can raise SEVERAL classes: `verdict-not-discarded` is one row
/// and raises `verdict read dropped`, `verdict carry other` and `turn watch
/// dropped`. Measured on a fixture whose store started empty, firing the three in
/// order: the first carried its definition and the second and third came back
/// compact on their own FIRST firing — the same silent withholding, one axis over.
///
/// So the key is what the line actually delivers, which is neither name by
/// itself: the class's gloss AND the row's remedy, and a reader who has seen one
/// pairing has not seen the other. Recorded on CLOUD-1637 so the prescribed
/// single key is not reinstated as a simplification.
///
/// The key space does not grow for the population that was already 1:1: where a
/// rule is its class's sole raiser the pair has one member per name, and after
/// CLOUD-1638 collapses the two names there it is one string repeated.
///
/// It also makes the store reachable for an UNDECLARED refusal, which has a rule
/// id and no token — the pair degenerates to the id. That is what lets the
/// undeclared arm below be bounded at all rather than repeating its long form
/// identically forever.
///
/// **The repeat cost and the first-sighting value are different quantities**, and
/// a refusal renderer that cannot tell them apart has to pick one and be wrong
/// about the other. CLOUD-1286 removed the class's route from every declared
/// refusal because it was paying it on every firing; the measured consequence was
/// a reader who met `branch write unsafe` for the first time, learned nothing
/// actionable, and reported a working gate as a design defect. Neither "always"
/// nor "never" is right. "Once" is.
///
/// SCOPED TO THE CONTEXT, NOT THE CLONE (CLOUD-2075). The store lives under
/// `$GIT_DIR/batten-sightings/<digest(context)>/<digest(key)>`, where the context
/// is the session plus the agent id where a subagent is the reader — a
/// subagent's first sighting used to come back compact because another context
/// in the clone had already marked it. Each file holds the full arm's text, for
/// a reader of the store; nothing re-delivers it.
///
/// **A window is an epoch, and a new one starts empty (CLOUD-2145).** A
/// `SessionStart` that loses the window — `compact`, `clear`, `startup` —
/// forgets this context alone, and each gate's NEXT firing is full again; one
/// that carries it over — `resume`, `fork` — keeps it. Nothing is pushed at the
/// boundary: an eager re-delivery paid for every gate the previous window met,
/// most of which never fire again, into one channel with a size cap.
///
/// **A failure to read or write answers TRUE**, which is the direction that
/// matters: an unreadable store means the class explains itself again, costing a
/// clause. The opposite default would silently withhold the remedy from a reader
/// who has never seen it, which is the whole defect.
#[must_use]
pub fn first_sighting(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    context: &str,
    key: &str,
    full: &str,
) -> bool {
    let Some(dir) = context_dir(&cache.env(), root, context) else {
        return true;
    };
    // One file per key, CREATED EXCLUSIVELY (CLOUD-2145): the existence test and
    // the mark are one operation, so of a parallel batch of identical firings
    // exactly one reads "first". A check-then-write let every one of them.
    let path = dir.join(crate::digest::sha256_hex(key.as_bytes()));
    let files = cache.files();
    let _ = files.create_dir_all(&dir);
    // An error other than "already there" answers TRUE: an unwritable store
    // means the next firing explains itself again, which is the safe direction.
    //
    // UNSYNCED (CLOUD-2315): this runs on every refused call, and a marker lost
    // to a power failure costs one repeated explanation — the same answer as an
    // unwritable store. Measured, its `fsync` was 40 ms of one deny.
    files
        .create_exclusive_as(&path, full.as_bytes(), crate::durable::Persist::Atomic)
        .unwrap_or(true)
}

/// The one sentence a finding cannot carry itself, delivered once per epoch
/// ahead of the first finding that reaches a context (CLOUD-2145): where a
/// definition no longer in context is looked up. The line's shape is NOT
/// described here: it is the same every time, so the first finding shows it.
pub const LEGEND: &str = "`batten policy explain <class>` prints any finding's definition.";

/// The sighting key the legend is marked under: no class token has a space-free
/// spelling, so it collides with none.
const LEGEND_KEY: &str = "legend";

/// Whether this context's epoch still owes the legend, marking it delivered.
#[must_use]
pub fn legend_due(cache: &crate::run_cache::ParseCache, root: &Path, context: &str) -> bool {
    first_sighting(cache, root, context, LEGEND_KEY, LEGEND)
}

/// `text` with the legend ahead of it if this context has not had it this epoch.
#[must_use]
pub fn with_legend(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    context: &str,
    text: &str,
) -> String {
    if legend_due(cache, root, context) {
        return format!("{LEGEND}\n{text}");
    }
    text.to_owned()
}

/// The directory one context's sightings live in.
fn context_dir(
    env: &batten_ambient::host::HostEnv,
    root: &Path,
    context: &str,
) -> Option<std::path::PathBuf> {
    let store = crate::git::store_git_dir(env, root).ok()?.join(STORE);
    Some(store.join(crate::digest::sha256_hex(context.as_bytes())))
}

/// Which arm this firing of `refusal` gets in `context`, marking it seen.
#[must_use]
pub fn sight(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    context: &str,
    refusal: &Refusal,
) -> Arm {
    let full = refusal.render_finding(Arm::Full);
    let key = refusal.sighting_key();
    if !first_sighting(cache, root, context, &key, &full) {
        return Arm::Pointer;
    }
    Arm::Full
}

/// Which arm `refusal` WOULD get in `context`, marking nothing (CLOUD-2175).
///
/// The advisory channel decides what fits by this, then marks only what it
/// admits: a finding marked and then cut would read as delivered to a reader
/// who never saw it, and its next firing would be the pointer alone.
#[must_use]
pub fn peek(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    context: &str,
    refusal: &Refusal,
) -> Arm {
    let Some(dir) = context_dir(&cache.env(), root, context) else {
        return Arm::Full;
    };
    let key = refusal.sighting_key();
    if cache
        .files()
        .exists(&dir.join(crate::digest::sha256_hex(key.as_bytes())))
    {
        Arm::Pointer
    } else {
        Arm::Full
    }
}

/// Forget every item this ONE context has seen (CLOUD-2075). Other contexts in
/// the clone are never touched.
pub fn forget_sightings(cache: &crate::run_cache::ParseCache, root: &Path, context: &str) {
    if let Some(dir) = context_dir(&cache.env(), root, context) {
        let _ = cache.files().remove_dir_all(&dir);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod sightings {
    use super::*;

    /// The case's parse cache, over a fresh in-memory filesystem: the marks
    /// land there, never on disk.
    fn held_cache() -> crate::run_cache::ParseCache {
        crate::run_cache::ParseCache::off()
            .with_files(std::sync::Arc::new(crate::fsio::memory::Memory::new()))
    }

    /// A git repository to key the store against.
    fn repo(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("batten-sighting-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("the fixture directory");
        // A real git directory, because `first_sighting` keys its store off
        // `$GIT_DIR`: without one every case below measures the unreadable-store
        // arm instead of the once-per-session one under test. In-process through
        // `gix` — the fixture needs a `.git`, not the git binary (CLOUD-1924).
        crate::gitwrite::init_on_main(&dir).expect("git init");
        dir
    }

    /// ONCE, THEN NEVER — and both halves are the assertion.
    ///
    /// The first half alone is satisfied by a predicate that always answers true,
    /// which is the "always" rendering CLOUD-1286 removed for cost. The second
    /// alone is satisfied by one that always answers false, which is the "never"
    /// rendering that cost a session. Neither is right and only the pair says so.
    #[test]
    fn a_class_explains_itself_once_and_then_stops() {
        let cache = held_cache();
        let dir = repo("once");
        assert!(
            first_sighting(&cache, &dir, "s", "branch write unsafe", "full"),
            "a class this context has not raised explains itself"
        );
        assert!(
            !first_sighting(&cache, &dir, "s", "branch write unsafe", "full"),
            "and does not explain itself a second time"
        );
    }

    /// The store is KEYED, so one class going quiet does not silence another.
    #[test]
    fn each_class_is_counted_on_its_own() {
        let cache = held_cache();
        let dir = repo("keyed");
        assert!(first_sighting(
            &cache,
            &dir,
            "s",
            "branch write unsafe",
            "a"
        ));
        assert!(
            first_sighting(&cache, &dir, "s", "path write refused", "b"),
            "a different class has still never been seen"
        );
    }

    /// THE CLEAR IS THE LOAD-BEARING HALF, and it is per context: forgetting one
    /// context leaves another's sightings alone (CLOUD-2075).
    #[test]
    fn a_new_session_hears_it_again() {
        let cache = held_cache();
        let dir = repo("cleared");
        assert!(first_sighting(
            &cache,
            &dir,
            "a",
            "branch write unsafe",
            "full"
        ));
        assert!(first_sighting(
            &cache,
            &dir,
            "b",
            "branch write unsafe",
            "full"
        ));
        assert!(!first_sighting(
            &cache,
            &dir,
            "a",
            "branch write unsafe",
            "full"
        ));

        forget_sightings(&cache, &dir, "a");
        assert!(
            first_sighting(&cache, &dir, "a", "branch write unsafe", "full"),
            "session start forgets, so the next reader is told"
        );
        assert!(
            !first_sighting(&cache, &dir, "b", "branch write unsafe", "full"),
            "and another context keeps what it saw"
        );
    }

    /// The legend rides the first delivery of an epoch and no later one, and a
    /// forgotten context hears it again (CLOUD-2145).
    #[test]
    fn the_legend_comes_once_per_epoch() {
        let cache = held_cache();
        let dir = repo("legend");
        let first = with_legend(&cache, &dir, "s", "line one");
        assert!(first.starts_with(LEGEND) && first.ends_with("line one"));
        assert_eq!(with_legend(&cache, &dir, "s", "line two"), "line two");
        assert!(
            with_legend(&cache, &dir, "t", "other").starts_with(LEGEND),
            "another context is its own epoch"
        );
        forget_sightings(&cache, &dir, "s");
        assert!(with_legend(&cache, &dir, "s", "again").starts_with(LEGEND));
    }

    /// A TREE WITH NO GIT DIRECTORY ANSWERS TRUE, which is the safe direction:
    /// an unreachable store costs a clause, where the opposite default costs a
    /// reader the only actionable part of the refusal.
    #[test]
    fn an_unreachable_store_explains_itself_rather_than_going_quiet() {
        let cache = held_cache();
        // A path no repository resolves from: nothing on disk is created.
        let dir = std::env::temp_dir().join(format!("batten-no-git-{}", std::process::id()));
        assert!(first_sighting(
            &cache,
            &dir,
            "s",
            "branch write unsafe",
            "full"
        ));
        assert!(
            first_sighting(&cache, &dir, "s", "branch write unsafe", "full"),
            "and keeps doing so, because nothing could record that it had"
        );
    }
}
