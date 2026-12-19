# Rust conventions

These load when you touch Rust; they do not need to be in context otherwise.

## Proudly found elsewhere: evidence before code

**Every design choice starts from what the ecosystem has already proven, and
is made on evidence, never on recall.** A pattern, crate or idiom named from
memory is a hypothesis until its source is read; a doctrine line that names
one cites where and when it was read. The methods below are how that is done,
every time — at a slice's opening, at a dependency bump, and whenever a
choice is about to be made.

### The methods

1. **Source tiers, by authority** — a higher tier settles a conflict:
   1. **The dependency itself at the pinned version:** its source in
      `~/.cargo/registry/src/*/<crate>-<version>/` (features, public modules,
      backends, `#[macro_export]`s, its own tests), its docs.rs page, its
      companion crates (same repository or organisation, built for exactly
      this: gix → `gix-testtools`, rustls → `rcgen`, serde → `serde_test`).
   2. **The Rust project's own documentation:** The Rust Book, the Rust API
      Guidelines, the Cargo, rustdoc and Clippy books, the Reference.
   3. **Maintained guideline sets from organisations that ship Rust at
      scale:** Microsoft's Pragmatic Rust Guidelines (versioned, with an
      agent-readable `agents/all.txt` and a changelog), Google's Comprehensive
      Rust, Effective Rust (Drysdale).
   4. **Measured-quality communities and literature** — a source here counts
      only with its quality signal recorded:
      - peer-reviewed research: citation count and `is_retracted: false` from
        OpenAlex (`https://api.openalex.org/works?filter=title.search:…`; a
        relevance search sorted by citations returns unrelated works), found
        through the research connectors (Consensus, Scholar Gateway);
      - **recognised practitioners**, the individuals whose books and
        essays the field's practice is built on, read in their own canon
        and not only where a search surfaces them. Reputation is measured,
        never assumed from a name: the books' OpenAlex citations, their
        publisher, and their reception on the venues below. Measured 19 Dec
        2026: Martin Fowler (_Refactoring_, 1,883 citations; martinfowler.com
        bliki and articles: test doubles, mocks and stubs, contract tests,
        self-initializing fakes, sociable and solitary unit tests,
        non-determinism, test shapes), Kent Beck (_Test Driven Development:
        By Example_, 1,746), Gerard Meszaros (_xUnit Test Patterns_, 655 —
        the test-double vocabulary), Michael Feathers (_Working Effectively
        with Legacy Code_, 225 — seams), Steve Freeman and Nat Pryce
        (_Growing Object-Oriented Software, Guided by Tests_, 132; "Mock
        roles, not objects", 115), Titus Winters et al. (_Software
        Engineering at Google_, 133 — test sizes, hermetic tests, fakes over
        mocks). Rust's own: Jon Gjengset, Aleksey Kladov (matklad), David
        Tolnay, Luca Palmieri. Each is read for the practice at hand before
        that practice is decided; a practitioner's claim still needs a
        second source of tier 3–4 to be corroborated;
      - critically acclaimed books: publisher, edition and independent
        reviews named, not the book's own description;
      - Hacker News, in two roles. As a SIGNAL: a thread's points and comment
        count from the Algolia API
        (`https://hn.algolia.com/api/v1/search?query=…&tags=story&numericFilters=points>100`).
        As the PRACTITIONERS' REVIEW of a source: where style guides, code
        quality and engineering practice at the cutting edge are discovered,
        and where their value is validated or disputed. Every source of tiers
        2–5 the doctrine relies on is looked up there by its own address
        (`restrictSearchableAttributes=url`) and by its title, its threads'
        discussion read, and its reception recorded beside it: what
        practitioners confirmed from their own use, what they disputed, and
        the better sources they pointed to. A source the review disputes on a
        point loses that point to a conflict row; one it praises is still
        corroborated claim by claim, never adopted whole;
      - r/rust and other subreddits: the post's score and the comment's
        score, read from the fetched page (the JSON API refuses this
        container, measured 19 Dec 2026).
      - **The Rust ecosystem's own venues, ahead of general ones for a Rust
        question** — found by starting from the venues the Rust Project
        names on `rust-lang.org/community`, then the ones its practitioners
        cite. Each with its signal and how it was reached here (measured 19
        Dec 2026):
        - users.rust-lang.org and internals.rust-lang.org (the Project's
          Discourse forums): topic and post like counts, from
          `/search.json?q=<terms> order:likes` — reachable;
        - RFC discussions (`rust-lang/rfcs`) and the Project's Zulip: where
          the language and tooling teams argue a practice before adopting
          it; the RFC's acceptance is the signal. The GitHub API refuses
          repositories outside this session's scope and Zulip answers only
          HTML, so these are read through a fetched page;
        - lobste.rs (invitation-only membership): story score and comment
          count, from its search page and `/t/rust.json` — reachable;
        - This Week in Rust: inclusion in the Project's edited weekly is the
          signal — the site is reachable, its repository is not through the
          API here;
        - curated crate lists: blessed.rs (edited recommendations per
          category, reachable), lib.rs (ranking; refuses this container) —
          a crate's presence there corroborates adoption, never replaces
          the evaluation below;
        - acclaimed Rust books, with publisher, edition and independent
          reviews recorded. Leads named from recall and NOT YET VERIFIED:
          Rust for Rustaceans, Programming Rust, Zero To Production in Rust
          (its testing chapters) — each stays a lead until its reception
          is measured and its chapter read;
        - conference talks (RustConf, EuroRust, RustNL): acceptance by the
          programme committee is the signal; the talk is a lead until
          watched or its transcript read.
   5. **Published agent skills** (`SKILL.md` repositories and skill
      marketplaces): a lead to claims, adopted only when tiers 1–4
      corroborate; licence and last commit recorded.
   6. **Unmeasured posts and answers** (blogs, gists, low-scored threads):
      leads only, never a source.
   7. **A source that does not load is recovered, never dropped.** Refused,
      blocked, paywalled, unlicensed, rate-limited or badly parsed starts a
      recovery; it is never a reason to leave good information out. Agents
      run on least privilege: a denial is always temporary, and what this
      agent can reach now says nothing about what the organisation owns — it
      holds paid licences, sources, connectors and assets no single session
      sees. Absence from this agent's search is never evidence of absence.
      The the ladder, in order: a copy already held; public recordings (Internet Archive, Common Crawl); the origin; a browser; a reader service; the organisation's connectors; the owner; purchase last, counted as a failure. A paper is fetched by its DOI. Every attempt is a row; an origin is paced and remembered, and one that refused ends in a retry row, never a purchase. This session runs the rungs it can
      (another endpoint or format, RSS, an archive's API, the web-fetch
      agent, a fixed parser — a parse that finds nothing is this session's
      defect first; a public repository through `add_repo`; a host or
      credential through the environment tools) and hands each rung it
      cannot run on as an open row naming the source, why it matters and
      every rung tried — never a silent omission.
2. **Discovery — the concrete steps:**
   - the pinned source: read the crate directory above; `cargo info <crate>`
     for features, licence and repository;
   - the crates.io API (`https://crates.io/api/v1/crates/<c>` for version,
     last release, total and 90-day downloads; `/<c>/<v>/dependencies` for
     what it pulls in — tokio, async-std, smol), one request a second, a
     generic User-Agent;
   - the ecosystem by pattern: crates.io's `development-tools::testing`
     category and its lib.rs listing; the "alternatives" sections the
     candidates' own docs give (e.g. `expect-test` names insta and k9);
   - the skill marketplace and a web search for published `SKILL.md` files
     and guideline sets on the topic;
   - the measured communities for the pattern: Hacker News threads above a
     points threshold, top r/rust posts, OpenAlex for research on the
     technique (e.g. mutation testing, property testing), each with its
     signal recorded;
   - Hacker News as a discovery channel, not only for Rust keywords: the
     engineering practice itself (test doubles, contract testing, snapshot,
     property, mutation and simulation testing, style guides, code review),
     the new guideline sets and tools its threads surface, and the
     alternatives its commenters name;
   - the reception of every source already relied on: its HN threads found
     by address and title and their discussion read (the
     `hn_reception` query: stories by URL and title, top-level comments
     written out for reading), recorded in the reception table;
   - every lead read in full (a fetched page, not a search snippet) before a
     claim is taken from it.
3. **Evaluation — the criteria, written per candidate:** maintenance (release
   within the last 12 months, open-issue response); adoption RELATIVE to its
   alternatives (90-day downloads); licence (`deny.toml` allows it);
   transitive cost (`cargo tree -e normal`: no tokio in the shipped closure,
   a test-only dependency stated as such); fit (async without a runtime for
   compio; works from `tests/it/`, not only `#[cfg(test)]`); `unsafe` (the
   workspace forbids it, so a crate whose mechanism is unsafe patching is
   out). A candidate that fails one is recorded with the failing criterion.
4. **Corroboration — what may enter doctrine:** a claim from tier 1 or 2
   alone; otherwise two independent sources from tiers 3–5 that agree, at
   least one of them from tier 3 or 4 with its quality signal recorded. A
   single skill's claim, an unmeasured post, or recall stays a hypothesis.
   Sources that conflict are recorded with both sides and settled by the
   higher tier or by a measurement in this repository.
5. **Recording:** the evidence tables below (each row: crate and version,
   date read, numbers, source, decision, rejected alternatives with the
   reason); the research note on the tracker row (AGENTS.md rule 7). The
   decision's code carries a one-line pointer to its row.
6. **Keeping it current:**
   - a row whose crate's version moves in `Cargo.lock` is re-read; a gate
     compares each tabled version with `Cargo.lock` (owed);
   - a tier-3 set is re-read when its version or changelog moves;
   - each boundary slice opens with this search for its pattern, and its
     findings extend the tables;
   - the evidence collection is a repeatable task, not a one-off script
     (owed: `research:crate`, the crates.io query above as a mise task).

When the search finds nothing that fits, the code written here names what was
searched and why each candidate failed.

**Read, 19 Dec 2026, at the pinned versions** (each row from the crate's own
source or `cargo info`; extend this table as each slice's search reads more):

| Dependency       | Ships for testing                                                                               | Here                                                                                                                                                                                                                                                                                                                                    |
| ---------------- | ----------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `compio` 0.19.2  | feature `macros` (`#[compio::test]`)                                                            | not enabled — owed                                                                                                                                                                                                                                                                                                                      |
| `redb` 5.0.0     | `backends::InMemoryBackend` (public)                                                            | used by the in-memory unit store                                                                                                                                                                                                                                                                                                        |
| `vfs` 0.13.0     | `MemoryFS`, `OverlayFS`; feature `export-test-macros` exports the `test_vfs!` conformance suite | `MemoryFS`/`OverlayFS` used; `test_vfs!` NOT re-run, on evidence: vfs runs it on both itself (`impls/memory.rs:353`, `impls/overlay.rs:204`, `:381`), and it checks `vfs::FileSystem` implementers while ours implement `files::Files` — our wrapper's conformance is the contract case `the_memory_files_answer_what_the_disk_answers` |
| `hyper` 1.13.0   | nothing public (`mod mock` private, commented out)                                              | forge recorded and replayed through httpmock (admitted)                                                                                                                                                                                                                                                                                 |
| `gix` 0.91.0     | companion `gix-testtools`                                                                       | a dependency                                                                                                                                                                                                                                                                                                                            |
| `rustls` 0.23.46 | companion `rcgen` 0.14 (rustls/rcgen)                                                           | a dependency (test certificates)                                                                                                                                                                                                                                                                                                        |
| `serde` 1.0.230  | companion `serde_test` 1.0.177 (serde-rs/test)                                                  | not used — judge in the slice that tests a `Deserialize` impl                                                                                                                                                                                                                                                                           |
| `clap` 4.6.10    | features `unstable-derive-ui-tests`; `snapbox`/`trycmd` 1.2 (assert-rs/snapbox)                 | not used — judge in the process-boundary slice                                                                                                                                                                                                                                                                                          |
| `insta` 1.49.0   | companion `cargo-insta`                                                                         | `insta` a dependency                                                                                                                                                                                                                                                                                                                    |

**The testing-pattern catalogue, read 19 Dec 2026** (numbers from the
crates.io API: latest version, last release, 90-day downloads, async runtime
among normal dependencies; behaviour from each crate's docs.rs page):

| Pattern                          | Chosen, and why                                                                                                                                                                                                                                                                                                                                                       | Evaluated, not chosen                                                                                                                                                                                                                                             |
| -------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Mock and spy over a trait        | FIRST a real double: the seam's in-memory implementation, recording what it was asked, proven by contract (corroborated below). WHEN NONE IS FEASIBLE, `mockall` 0.15.0 (2026-06, 39.5M/90d, no runtime): `#[automock]`; native `async fn` in traits, `async_trait`, `trait_variant`; a spy is an expectation whose `returning`/`withf` closure records its arguments | `autospy` 1.6.1 (838/90d — adoption); `unimock` 0.6.8 (54k/90d, optional tokio); `faux` 0.1.13 ("liberal use of unsafe" — forbidden); `mry` 0.17.0 (13k/90d, "still being developed"); `mocktopus` 0.8.0 (nightly only, 2022); `double`, `mockers` (unmaintained) |
| Async test runner                | `#[compio::test]` (compio feature `macros`; `compio-macros` 0.2.2, 219k/90d) — our runtime                                                                                                                                                                                                                                                                            | any tokio/async-std attribute (wrong runtime)                                                                                                                                                                                                                     |
| Fixtures and parameterised cases | `rstest` 0.29.1 (2026-11, 48.3M/90d): `#[fixture]`, `#[case]`, `#[values]`; runtime-agnostic — an attribute whose path ends in `test` is the test attribute; `#[once]` never dropped, not async — no per-case state in it                                                                                                                                             | `test-case` 3.4.1 (15.3M/90d; no fixtures); `test-strategy` 0.4.5 (proptest attribute, 1.7M/90d)                                                                                                                                                                  |
| Snapshot                         | `insta` 1.49.0 (50.7M/90d, a dependency): file and inline snapshots, `cargo insta review`, redactions; for rendered output and recordings, not to pin whatever the code emits                                                                                                                                                                                         | `expect-test` 1.5.1 (11.5M/90d; inline, data-driven `check` driver, rust-analyzer's); `snapbox` 1.2.2 (3.5M/90d; CLI and directory snapshots)                                                                                                                     |
| Property                         | `proptest` 1.12.0 (104M/90d): strategies, `Arbitrary`, shrinking, regressions committed under `proptest-regressions/`                                                                                                                                                                                                                                                 | `quickcheck` 1.1.0 (17.4M/90d); `bolero` 0.13.7 (1.8M/90d)                                                                                                                                                                                                        |
| Fuzzing                          | `libfuzzer-sys` 0.4.13 (27.9M/90d) with `arbitrary` 1.5.0 (66.2M/90d) — `fuzz/`                                                                                                                                                                                                                                                                                       | `afl` 0.19.2 (0.6M/90d)                                                                                                                                                                                                                                           |
| Compile-fail (static gates)      | `trybuild` 1.0.128 (2026-12, 23.8M/90d) — owed, AU32                                                                                                                                                                                                                                                                                                                  | `ui_test` 0.30.7 (0.8M/90d)                                                                                                                                                                                                                                       |
| HTTP record/replay               | `httpmock` 0.9.0 (6.9M/90d), admitted test-only; record and playback                                                                                                                                                                                                                                                                                                  | `wiremock` 0.6.5 (46.1M/90d, last release 2025-08), `mockito` 1.7.2 (11.6M/90d) — all three depend on tokio                                                                                                                                                       |
| Filesystem                       | `vfs` 0.13.0 `MemoryFS`/`OverlayFS` (1.5M/90d; runtimes optional, off) for the seam; `tempfile` 3.27.0 (323M/90d) where real disk is the subject                                                                                                                                                                                                                      | `assert_fs` 1.1.4 (4.2M/90d) — judged in the slice that needs its predicates                                                                                                                                                                                      |
| CLI at the process boundary      | `assert_cmd` 2.2.2 (23.3M/90d) with `predicates` 3.1.4 (54.1M/90d) — judged in the process-boundary slice                                                                                                                                                                                                                                                             | `trycmd` 1.2.1 (2.0M/90d; "a lot of blunt tests")                                                                                                                                                                                                                 |
| Environment                      | a value on the run (owed); no crate                                                                                                                                                                                                                                                                                                                                   | `temp-env` 0.3.6 (last release 2023-09; mutates the process environment); `serial_test` 4.0.1 (serialises cases — isolation by locking, refused)                                                                                                                  |
| Clock                            | a value on the run; `mock_instant` 0.6.1 (5.7M/90d) judged in the clock slice                                                                                                                                                                                                                                                                                         | `fake-clock` 0.3.1 (2020)                                                                                                                                                                                                                                         |
| Concurrency model checking       | judged where a synchronisation primitive of our own is the subject                                                                                                                                                                                                                                                                                                    | `loom` 0.7.3 (25.5M/90d), `shuttle` 0.9.12 (3.5M/90d)                                                                                                                                                                                                             |

**Corroborated practice, read 19 Dec 2026.** Sources: tier 1 — each crate's
docs.rs page, nextest's book; tier 3 — Microsoft Pragmatic Rust Guidelines
(`agents/all.txt`, generated 2026-11-30, MIT), Effective Rust (Drysdale,
2024, CC BY-NC-ND); tier 4 — Hacker News threads with points recorded;
tier 5 — the Rust skills ECC `rust-testing` (MIT), RediSearch
`rust-tests-guidelines`, leonardomso `rust-skills` (MIT, v1.7.0), ck3mp3r
`rust-testing` (MIT, merged 2026-10-14), BeautifulRust (MIT),
joshuadavidthomas `rust` (MIT).

| Practice                                                                                                                                                             | Corroborated by                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            | Here                                                                                             |
| -------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------ |
| I/O and system calls are mockable; no `Default` constructor that does I/O                                                                                            | MS M-MOCKABLE-SYSCALLS; BeautifulRust; ck3mp3r ("Inject every external dependency")                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        | the boundary table's seams                                                                       |
| PREFER A REAL DOUBLE (in-memory implementation, fake clock) over a mock; a mock only when no real double is feasible                                                 | joshuadavidthomas; ck3mp3r; rust-skills `test-mock-traits`; ECC ("Mock everything" is a DON'T); users.rust-lang.org 95132 (CAD97: mocks test how a dependency is used, prefer sans-IO and complete in-memory providers; Khimru: in-memory SQLite)                                                                                                                                                                                                                                                                                                                                                                                                          | the order below: a contract-verified fake first, `mockall` second                                |
| Test utilities behind ONE feature named `test-util`                                                                                                                  | MS M-TEST-UTIL; BeautifulRust; rust-skills `test-utils-feature-gated`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      | `batten-fsio`'s `memory` feature is misnamed — owed (AU34)                                       |
| No statics or shared mutable state between cases                                                                                                                     | MS M-AVOID-STATICS ("statics interfere with unit testing"); ECC; ck3mp3r; joshuadavidthomas                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                | AU26, AU30                                                                                       |
| Keep I/O out of logic ("sans-IO"); accept `impl Read`/`impl Write`                                                                                                   | MS M-IMPL-IO; Firezone "Sans-IO" (Eizinger 2024, read in full; HN 233 points)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              | owed per boundary                                                                                |
| Time is passed in (an `Instant` argument or a clock seam), never read inside logic; tests advance it                                                                 | Firezone "Sans-IO" (`handle_timeout(now)`); S2 "DST for async Rust" (Bhushan 2025, read; HN 107); MS M-MOCKABLE-SYSCALLS                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   | the clock row of the boundary table: `clock` `SLOT` owed to the run                              |
| Every external dependency behind a minimal interface, swappable for an in-memory emulator                                                                            | S2 DST; Firezone; MS M-MOCKABLE-SYSCALLS; ck3mp3r                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          | the boundary table                                                                               |
| Stateful systems tested as a state machine against a small model or fake (`proptest-state-machine`)                                                                  | Stevana, "The sad state of PBT libraries" (2024, HN 208; read in part); Firezone (proptest state-machine tests); Zemanovič, "State machine testing with Proptest" (2023, the crate's author; read in full from the author's repository at `a37a823f8` after the site, the Internet Archive and Common Crawl failed): a `ReferenceStateMachine` model drives a `StateMachineTest` over the system under test, preconditions keep shrunk sequences valid, invariants checked after every transition, shrinking deletes transitions then shrinks each then the initial state, sequential only, "some initial investment" and slower than plain property tests | not used — candidate for the step graph and the store (AU35's neighbour, judged in its slice)    |
| One test per data case, never a loop that stops at the first failure and hides which case failed                                                                     | epage, "Iterating on Testing in Rust" (2023, HN 125, read); `rstest` `#[case]`/`test-case` docs (tier 1)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   | partial: loops over cases remain; judged per case-shape gate                                     |
| A skipped case never reports `ok` (no early `return` when a tool is missing)                                                                                         | epage (read); ECC                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          | in force (`silent_skip` gate)                                                                    |
| Don't mock what you don't own: wrap a third-party API in a thin façade of your own and double the façade                                                             | Hynek, "Don't Mock What You Don't Own" (2022, read; HN 166/114); MS M-MOCKABLE-SYSCALLS; matklad, "How to Test" (2021, read: mocks "not so useful")                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        | the boundary table's seams are our own traits over each external system                          |
| Prefer verified fakes and in-process real components over mock objects                                                                                               | Hynek (verified fakes, an in-process HTTP server); matklad (rust-analyzer's goto-definition test: nothing mocked, 4 ms); pythonspeed, "verified fakes"                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     | in force: contract-proven fakes; httpmock replays recordings in process                          |
| One integration-test binary (`tests/it/`), not one per file                                                                                                          | matklad, "Delete Cargo Integration Tests" (2021, read; TWIR pick: about 3x compile, 5x artefact size on Cargo); Palmieri, Zero To Production's test-suite chapter (read)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   | in force                                                                                         |
| Integrated tests do not scale with branch count: test each piece against a stated collaborator                                                                       | Rainsberger, "Integrated Tests Are A Scam" (2009/2023, read; named by two HN commenters on the trophy threads); matklad (layered tests per layer)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          | the middle runs our real code against contract-proven doubles, never through every real boundary |
| Isolation between cases is a property of the runner AND the fixture                                                                                                  | sunshowers, "Why nextest is process-per-test" (2025, read; TWIR pick); Palmieri (a database and a port per case)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           | nextest per process; a fresh fixture per case; `cargo test` threads must pass too                |
| Test observable behaviour, never restate the code (no tautological tests)                                                                                            | MS M-TAUTOLOGICAL-TESTS; Effective Rust item 30; BeautifulRust; rust-skills; redisearch; ck3mp3r                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           | in force                                                                                         |
| Public-API cases under `tests/`, private internals in `#[cfg(test)]`                                                                                                 | MS M-INTEGRATION-TESTS; Effective Rust item 30; Rust Book 11.3; seven of eight skills                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      | in force (`tests/it/` one binary)                                                                |
| A failing case before a bug fix                                                                                                                                      | Effective Rust item 30; ECC; ck3mp3r; BeautifulRust                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        | in force ("shown able to fail")                                                                  |
| Flaky cases are defects, fixed                                                                                                                                       | Effective Rust item 32; ck3mp3r; ECC                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       | in force (`suite retry refused`)                                                                 |
| Every feature combination built and tested                                                                                                                           | Effective Rust items 30, 32; BeautifulRust; MS M-STATIC-VERIFICATION (`cargo-hack`)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        | not done — owed (AU35)                                                                           |
| Fuzz parsers of untrusted input                                                                                                                                      | Effective Rust item 30; BeautifulRust; joshuadavidthomas                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   | `fuzz/`, `mise` task and workflow                                                                |
| Snapshot diffs fail in CI (`INSTA_UPDATE=no`)                                                                                                                        | insta docs (tier 1, update modes); joshuadavidthomas                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       | set in the lap                                                                                   |
| Lint overrides use `#[expect]`, not `#[allow]`                                                                                                                       | MS M-LINT-OVERRIDE-EXPECT; ck3mp3r ("`#[allow(...)]` is never the fix")                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    | in force                                                                                         |
| Newtypes guard their invariants; the proper `std` type (`PathBuf`, not `String`)                                                                                     | MS M-STRONG-TYPES-GUARD, M-STRONG-TYPES; API Guidelines C-NEWTYPE                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          | in force where read; audited per slice                                                           |
| Parse, don't validate: check input once at the boundary into a type that keeps what was learned; no `Result<()>` validators scattered downstream ("shotgun parsing") | King, 2019 (read in full; HN 642, 398, 389, 321, 252 across five submissions); API Guidelines C-NEWTYPE, C-CUSTOM-TYPE (tier 2); MS M-STRONG-TYPES-GUARD                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   | adopted; the audit of validators returning `()` is AU32                                          |
| Typestate: an operation valid only in some states is a method only on those states' types; a consuming transition returns the next state                             | Yoric, "Typestates in Rust" (2018, read; HN 205); API Guidelines C-BUILDER (tier 2)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        | adopted where a lifecycle has ordered states; audited in AU32                                    |

**Conflicts, recorded with both sides:**

- `mockall`'s `#[automock]` and native `async fn` in traits — rust-skills: handled directly; ck3mp3r: needs `#[async_trait]`. SETTLED by tier 1: mockall 0.15.0's docs.rs page supports native `async fn` in traits.
- Doc tests — Effective Rust and five skills: doc examples are tests, run with `cargo test --doc`, because nextest does not run them (nextest book, tier 1). HERE: runnable doc tests are refused (`no-doctests`, CLOUD-813), because the scheduler runs nextest and an unrun doctest reads as coverage; examples are documentation and assertions live in real cases. A local decision, recorded.
- Coverage percentage gates — ECC: 80% with `--fail-under-lines`; ck3mp3r: "A percent target creates perverse tests". Not adopted: neither is tier 1–4; mutation testing (cargo-mutants) is this repository's adequacy measure.
- Time in async code — Firezone and matklad: pass time in, keep logic sans-IO; Ditto, "Mocking time in async Rust" (read): keep logic async and drive a mock clock. HERE: time is a stated value at the seam, which serves both; Ditto's design rests on thread-local runtime state, which this repository bans.
- Slow tests — matklad: opt in by an environment variable, times printed; Palmieri: accept unavoidable IO; Ditto: remove the waiting. HERE: removed by fakes and flagged at 10 ms by nextest; never opted out by a variable.
- Mocking libraries — LogRocket's survey (2023, read) presents mockall and nine alternatives as the tools; matklad and Hynek disfavour mocks as the main approach. Settled by corroboration: a real double first, mockall only where none is feasible.
- Limits the sources state themselves, kept with their claims: King calls parse-don't-validate "ideals to strive for, not strict requirements" (some invariants are impractical to encode); Firezone: sans-IO's hand-written state machines are tedious for sequential, multi-step work and there is "no silver-bullet"; S2: simulation needs every source of nondeterminism controlled, which took libc overrides and a single-threaded runtime; Stevana: stateful models take training and may grow toward the implementation; Yoric's code is illustrative, not compiled.
- Where unit tests live — ck3mp3r bans `#[cfg(test)]` in `src/`; the other seven sources and the Rust Book put them there. The higher tier wins: `#[cfg(test)]` modules stay.

**Reception of the sources relied on, measured 19 Dec 2026.** Venues and the
route each was reached by: Hacker News (Algolia API; 16 threads' top-level
comments read in full), This Week in Rust (repository read through the git
proxy; an editor's pick is the signal), blessed.rs (page), the Rust RFCs
(repository), r/rust (Pullpush archive and the old-site RSS after the JSON API
and the fetch agent were refused), books (publisher pages, HN threads).
Reply counts stand in for HN comment scores, which the API does not give.

| Source                                                                                          | Signal                                                                                                                    | Confirmed from use                                                                                       | Disputed                                                                                                                                         | Holds here                                                                                                                                                              |
| ----------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Microsoft Pragmatic Rust Guidelines                                                             | HN 3 points, 0 comments; no TWIR pick; no forum thread found                                                              | none found                                                                                               | none found                                                                                                                                       | UNREVIEWED by practitioners: its claims enter only where a second source corroborates (as above)                                                                        |
| Effective Rust (Drysdale)                                                                       | HN 395/204 (2023), 169/166 (2025); TWIR pick 2022                                                                         | idioms reference; "the subset application code needs"                                                    | panic-vs-`Result` guidance (bug vs recoverable, after Duffy's "The Error Model"); a wrong compiler error in ch. 1; C++ framing                   | used only for items 27, 29–32; its error-handling advice not adopted without a second source                                                                            |
| Comprehensive Rust (Google)                                                                     | HN 568/198, 383/72; TWIR pick 2022                                                                                        | none on testing                                                                                          | install advice; overlap with the Rust Book                                                                                                       | no testing claim taken from it                                                                                                                                          |
| Rust API Guidelines                                                                             | HN 82/24 (thin)                                                                                                           | the standard `std` holds itself to                                                                       | "eagerly implement common traits" (Copy on large structs, compile time)                                                                          | tier 2; C-COMMON-TRAITS not adopted wholesale                                                                                                                           |
| Testing trophy (Dodds)                                                                          | HN 362/331, 331/152                                                                                                       | integration over mocks for pass-through code; databases need real integration; bugs live between modules | "mostly integration" vs the pyramid; integration failures slow to localise; "no evidence either way"; Rainsberger, "Integrated Tests Are A Scam" | our middle is in-process integration over verified fakes — the disputed slowness is what the fakes and the 10 ms target answer                                          |
| Sans-IO (Firezone)                                                                              | HN 233/86; TWIR pick 2024; counterpoint "sans-io: meh" (TWIR 2025)                                                        | parsers testable once fed bytes (`push(data)`); OpenSSL, rust-libp2p use it                              | async/await already generates the state machines; hand-written ones are error-prone; prior art (hexagonal, effect systems)                       | adopted for logic over byte streams; not a mandate to hand-write state machines async can express                                                                       |
| Parse, don't validate (King)                                                                    | HN 642/230, 398/219, 389/270, 321/102; TWIR picks 2024, 2026 (Bendersky, being read)                                      | parse-once pipelines; shotgun parsing in weak teams                                                      | blurry for contextual rules ("not yet in the DB"); keep validation for user-facing errors; over-parsing pass-through data                        | adopted at boundaries; contextual checks stay runtime and say so                                                                                                        |
| Typestate (Yoric; Cliffle)                                                                      | HN 205/73; ACM 2026 125/50; TWIR 14 picks                                                                                 | lifecycle guarantees in pipelines; fewer tests needed                                                    | maintenance cost while the state machine is in flux; state explosion (macro "bunkers")                                                           | adopted for settled lifecycles only                                                                                                                                     |
| cargo-nextest                                                                                   | HN 175/52; TWIR 7 picks incl. "Why nextest is process-per-test"; blessed.rs testing                                       | 32.5k-test suites; CI time                                                                               | process-per-test slows suites sharing a pool; doctests not run                                                                                   | in force; shared-resource cost answered by in-memory fakes; doctests refused locally (CLOUD-813)                                                                        |
| insta                                                                                           | blessed.rs testing (with nextest, the only two); TWIR 2021                                                                | —                                                                                                        | —                                                                                                                                                | in force                                                                                                                                                                |
| cargo-mutants                                                                                   | HN 105/17; TWIR 9 mutation-testing picks incl. Pool's RustConf 2024 talk                                                  | found no-op suites; libsecp256k1 five years (HN 2021, other tools)                                       | rebuild per mutant is slow; property tests proposed as the cheaper alternative                                                                   | in force; the reach-keyed sweep answers the cost                                                                                                                        |
| mockall                                                                                         | no HN thread; TWIR pick (LogRocket 2023); users.rust-lang.org "Rust Mock Shootout!" 48 likes (by its author, Alan Somers) | stable, no `unsafe`, widest feature set of its field (Shootout, 2018–19)                                 | IDE support for its attribute macros (users 95132, 11 likes); "mocks signal a design problem" (Khimru, CAD97)                                    | adoption measured on crates.io; second in order behind a real double — its own author layers mocks for units, fakes or the real dependency for functional tests (95132) |
| Property-based testing (proptest)                                                               | HN Hypothesis 231/161, Stevana 208/121; TWIR 11 picks incl. state-machine proptest                                        | finds subtle bugs (FsCheck, schemathesis, Hypothesis users)                                              | oracle problem (re-implementing the logic); generator DSL cost                                                                                   | candidate per slice; model-based state-machine tests first where a fake is the model                                                                                    |
| Deterministic simulation (S2, WarpStream)                                                       | HN 107/10, 203/26 (thin); TWIR: turmoil, S2, Polar Signals                                                                | —                                                                                                        | —                                                                                                                                                | candidate; time as a stated value is adopted, the rest unjudged                                                                                                         |
| Agent skills generally                                                                          | HN 816/427 (Claude Skills), 544/260 (agentskills.io), SkillsBench 364/171                                                 | per-problem loading keeps context small                                                                  | selection by blurb, skipped steps, no evaluation                                                                                                 | tier 5 stays: a skill's claim needs a second, higher-tier source                                                                                                        |
| Rust for Rustaceans (Gjengset, No Starch 2021, 280 pp., reviewer D. Tolnay)                     | HN 47/8; TWIR 26 picks (reading groups)                                                                                   | "intermediate companion" after the Rust Book                                                             | too hard for beginners                                                                                                                           | chapter 6 "Testing" read in full 19 Dec 2026 from a copy the operator supplied (never committed); findings below                                                        |
| Zero To Production in Rust (Palmieri, self-published)                                           | HN 258/193; TWIR 15 picks incl. "Principles for a maintainable test suite" (being read)                                   | —                                                                                                        | —                                                                                                                                                | its test-suite chapter being read                                                                                                                                       |
| Programming Rust (Blandy, Orendorff, Tindall; O'Reilly, 2nd ed. 2021, 3rd ed. 2026-10, 730 pp.) | in the organisation's O'Reilly catalogue (connector, 19 Dec); no review measured yet                                      | —                                                                                                        | —                                                                                                                                                | text owed through the O'Reilly reader (the connector searches only)                                                                                                     |

Rust RFCs on testing, read by title and summary: 3455 (a testing team, T-test),
3558 (libtest JSON output), 2318 (custom test frameworks), 1937 (`?` in tests).
Their bodies are read when a slice touches the runner.

**Peer-reviewed evidence, measured 19 Dec 2026** (Consensus and Scholar
Gateway to find, OpenAlex for citations and `is_retracted`; abstracts read,
full text where marked open):

| Paper                                                                                                  | Measured                       | Finding (from the abstract)                                                                                                                                                                         | Holds here                                                                                   |
| ------------------------------------------------------------------------------------------------------ | ------------------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------- |
| Just et al., "Are mutants a valid substitute for real faults in software testing?" (ESEC/FSE 2014)     | 802 citations, not retracted   | over 357 real faults in 5 programs, mutant detection correlates with real-fault detection independently of code coverage; limits stated                                                             | cargo-mutants, not a coverage percentage, is the adequacy measure                            |
| Petrović et al., "Does Mutation Testing Improve Testing Practices?" (ICSE 2021, Google; open on arXiv) | 104 citations, not retracted   | ~15 million mutants: developers shown mutants write more and better tests; mutants are coupled with real high-priority faults                                                                       | the same; a surviving mutant refutes a green gate (AGENTS.md rule 2)                         |
| Ahmed et al., competent programmer hypothesis through repeated mutations (STVR 2024)                   | 10 citations, not retracted    | real faults reproduced by repeated mutations                                                                                                                                                        | supports mutation as the proxy; read in full before relying on detail                        |
| Spadini et al., "To Mock or Not to Mock?" (MSR 2017; open)                                             | 102 citations, not retracted   | 2,000+ dependencies, 100+ professionals surveyed: keeping a mock's behaviour compatible with the real class is hard, and mocking couples the test to production code; domain classes are not mocked | a contract case is what keeps a double compatible; our own code is never doubled             |
| Freeman et al., "Mock roles, not objects" (OOPSLA Companion 2004)                                      | 115 citations, not retracted   | the inventors of mock objects: less useful for isolating third-party libraries than widely thought; a design technique for roles                                                                    | doubles are of our own seams over external systems (don't mock what you don't own)           |
| Hora et al., "Are Coding Agents Generating Over-Mocked Tests?" (MSR 2026)                              | 23 citations, not retracted    | 1.2M commits: agents add mocks in 36% of their commits against 26% for others; mocked tests are easier to generate but less effective at validating real interactions; agent guidance is called for | this file is that guidance: a verified real double first, a mock only where none is feasible |
| Claessen and Hughes, "QuickCheck" (ICFP 2000)                                                          | 1,434 citations, not retracted | random property testing (proptest's lineage)                                                                                                                                                        | `proptest` strategies vary typed fixtures                                                    |

**Martin Fowler's testing canon, read 19 Dec 2026** (martinfowler.com, nine
pages, all read in full). What it confirms here:

- **Classicist, sociable tests.** Fowler, a self-described classicist ("Mocks
  Aren't Stubs", 2004/2007): "use real objects if possible and a double if
  it's awkward to use the real thing"; mockist tests couple to the
  implementation and break when collaborator calls change. "Unit Test"
  (2014/2017): classicists prefer sociable tests (real collaborators),
  mockists solitary ones. HERE: our own code runs for real together; a
  double stands only at an awkward boundary — the external systems.
- **Narrow integration tests** ("Integration Test", 2018/2021): exercise only
  the code that talks to a separate service, against a double, in the unit
  framework; broad ones need live services and belong to a final smoke test.
  HERE: the integration middle is narrow; the recorders are the broad top.
- **The self-initializing fake** (2009): the first call goes to the real
  service and saves a copy, later calls return the copy, the copy is
  periodically checked against the live service, volatile parameters are
  stripped from lookup keys. HERE: the committed recordings are exactly this
  (httpmock playback; the suite listing); the recorder strips credentials
  and addresses.
- **Contract tests** (2011/2018): the double's answers are checked against
  the real service's, by structure rather than exact data. HERE: one
  contract case per double ("An obvious catch with integration testing
  against a double is whether that double is truly faithful").
- **Eradicating non-determinism** (2011): keep tests isolated so any order
  works; rebuild state rather than clean it up; never a bare sleep — a
  callback or polling; wrap the system clock; catch direct clock calls with
  code analysis; doubles for remote services. HERE: a fresh fixture per
  case, the fake clock, the clippy bans, no `sleep`.
- **Terms first** ("On the Diverse and Fantastical Shapes of Testing", 2021):
  "unit" and "integration" mean different things to different writers, and
  the proportion debate is "a distraction"; what matters is tests that
  "establish clear boundaries, run quickly & reliably, and only fail for
  useful reasons" (quoting Justin Searls). HERE: the layers are defined by
  what they double, in the portfolio above, not by a ratio.

Where Fowler differs, settled:

- **Quarantine.** Fowler quarantines a non-deterministic test in a separate
  suite with a cap. HERE: never — a flaky test is a defect fixed by its
  fixture, and no test is skipped or quarantined to get green (corroborated
  row above; AGENTS.md).
- **Contract tests off the pipeline.** Fowler runs them on their own
  schedule against the live service, a failure not breaking the build.
  HERE: the contract replays committed recordings, so it is fast and
  deterministic and runs in every lap; the live comparison is the recorder,
  run on purpose, whose diff is the "periodic check". Both of Fowler's goals
  hold — no live service in the pipeline, the double checked against the
  real one.
- **The Practical Test Pyramid** (Vocke, on martinfowler.com, 2018; read in
  full from the page downloaded here). Its shape — many solitary unit tests
  — is NOT adopted: the trophy stands (see "The trophy stands" below). Its
  points that hold: the client takes the service's
  address by injection so a test points it at a local fake — HERE: the
  forge address is part of the per-run forge value (AU23 removed the
  hard-coded one); consumer-driven contracts (Pact) where the provider is
  in-house, while a public provider "won't implement a CDC test for us" —
  HERE: GitHub is public, so the consumer records it; end-to-end tests are
  few, flaky and slow, kept to the core user journeys — HERE: the thin top.
- **Randomised tests not as regression tests** (Fowler). `proptest` writes
  each failing seed to a regressions file that replays deterministically,
  which answers the objection; a case found by a property is also kept as a
  named example case.

**Gerard Meszaros, _xUnit Test Patterns_ (2007; 655 citations), read 19 Dec
2026** from the book's companion site (ten pattern pages fetched from this
container after the fetch agent got 503s): Test Double, Test Stub, Test Spy,
Mock Object, Fake Object, Fresh Fixture, Shared Fixture, Erratic Test,
Fragile Test, Creation Method.

- The taxonomy this file uses: a STUB is a control point for the SUT's
  indirect inputs; a SPY is a stub that records the indirect outputs for the
  test to verify afterwards; a MOCK verifies them as they happen; a FAKE "is
  not used as either a control point or a observation point" — a simpler
  working implementation, used because the real component is slow,
  unavailable or has side effects (his persistence layer replaced by
  in-memory hash tables ran the tests "50 times faster"); a DUMMY is a value
  nobody reads.
- "We really should have at least one test that verifies it works without a
  Test Double" — the contract case; "we don't replace the parts of the SUT
  that we are trying to verify" — our own code is never doubled; "excessive
  use of Test Doubles can result in Fragile Tests ... as a result of
  Overspecified Software" — a mock only where the interaction is the
  behaviour.
- **Fresh Fixture** "whenever we want to avoid any interdependencies"
  between tests; where that is too slow, an **Immutable Shared Fixture**
  (read-only reference data shared) with a Fresh Fixture on top for what a
  test changes — never a mutable Shared Fixture, which "invariably leads to
  Interacting Tests and Unrepeatable Tests". HERE: exactly the recorded base
  read-only beneath a per-case writable layer (vfs `OverlayFS`).
- Erratic Test causes: Interacting Tests (a shared fixture; "static
  variables ... should therefore be avoided in both the SUT and the Test
  Automation Framework"; Singletons and Registries named), Lonely Test,
  Resource Leakage, Unrepeatable Test, Test Run War (a globally shared
  fixture across runners). HERE: the AU30 census of process-wide statics is
  this list applied.
- Creation Method: fixtures built through named constructors that hide
  irrelevant detail — the factory of step 3.

**_Software Engineering at Google_ (Winters, Manshreck, Wright, eds.; 133
citations), chapters 11–14, read 19 Dec 2026** at abseil.io in full (the first 40 thousand characters by
a fetch agent, the rest from the pages downloaded to this container):

- Ch. 13, Test Doubles (Trenk, Bly): "our first choice for tests is to use the
  real implementations of the system under test's dependencies", then fakes,
  then stubs or interaction testing; state over interaction testing; mocking
  frameworks gave tests that "required constant effort to maintain while
  rarely finding bugs"; FIDELITY is "how closely the behavior of a test
  double resembles the behavior of the real implementation"; "the team that
  owns the real implementation should write and maintain a fake", and "A
  fake must have its own tests to ensure that it conforms to the API of its
  corresponding real implementation" (contract tests). HERE: our own seam's
  in-memory implementation sits beside the real one in the same crate, with
  its contract case.
- Ch. 12, Unit Testing (Kuefler): test through public APIs; behaviours, not
  methods; "The most common reason for problematic interaction tests is an
  over reliance on mocking frameworks"; real objects "as long as the real
  objects are fast and deterministic".
- Ch. 11, Testing Overview (Bender): test SIZE (one process, one machine,
  anywhere) is separate from SCOPE; small tests are hermetic and may not
  sleep or do I/O; coverage becomes a ceiling, not a floor; "as you approach
  1% flakiness, the tests begin to lose value".
- Ch. 14, Larger Testing (Graves): hermeticity and fidelity are often "in
  direct conflict"; external services through record/replay proxies —
  recorded post-submit, replayed pre-submit. HERE: the recorder and the
  committed recordings.
- Ch. 13 on stubs: a stub hard-codes part of the real contract with no way
  to guarantee fidelity, and holds no state (a save cannot be read back),
  so a fake is preferred even where a stub would do; a stub only to force a
  specific return or error. Interaction testing only as a fallback, and
  then only for STATE-CHANGING calls (side effects such as sending or
  saving), never for queries; verify only the arguments the test is about.
  HERE: a spy or mock checks only side effects leaving the system (a
  publish, a push); reads are answered by a fake and asserted by state.
- Ch. 14: A-A testing (a system against itself) to expose
  nondeterminism; reactive, event-driven tests over timed sleeps; a
  failure message names the case and what was expected against what
  arrived. HERE: no `sleep`; assertions print expected and actual.

Where Google differs, settled: its suggested mix by count (about 80% unit,
15% integration, 5% end-to-end) against the trophy's heavy middle. By
Fowler's "terms first", Google's unit test is sociable and single-process —
its SIZE is small — which is what our in-process integration cases are:
both put the mass of the suite in fast, hermetic, single-process tests of
real collaborators.

**The trophy stands; the pyramid does not overturn it.** The pyramid
sources read here (Google's 80/15/5, Vocke's Practical Test Pyramid, Cohn's
original) are language-neutral and count by the size of the unit, not by
what a case exercises; none brings Rust evidence. The Rust evidence points
the other way: matklad's integration-first essays (an integration binary
over the public API, `tests/it/`), Palmieri's single integration binary,
the Rust Book's `tests/` as the public-API layer, and Gjengset's mocking
through generics or trait objects at the boundary only — each keeps our own
code running for real together. So the middle stays the heaviest layer:
in-process integration cases of the public API over verified doubles of
the external systems. Where a pyramid source's specific point survives — few
end-to-end tests, kept to core journeys; fast, deterministic small tests —
it is already the trophy's thin top and its speed rule. Overturning the
trophy here needs Rust evidence: a measured Rust codebase or a tier 1–3
Rust source arguing for a solitary-unit-heavy suite.

Open rows: Freeman and Pryce, _Growing Object-Oriented
Software_; Feathers, _Working Effectively with Legacy Code_ (seams);
Khorikov, _Unit Testing Principles, Practices, and Patterns_ — the last
three in the organisation's O'Reilly catalogue, text through the reader.

**Jon Gjengset, _Rust for Rustaceans_ (No Starch 2021), chapter 6
"Testing", read in full 19 Dec 2026** from a copy the operator supplied for
this purpose; licensed text is never committed here, only these claims in
our words with short attributed phrases. What it says, and where it lands:

- Mocking in Rust goes through generics or trait objects: code generic over
  what it depends on can be handed a generated double; where a generic
  parameter would leak into the public API, the stateful part is moved into
  a dedicated struct and the real or double version chosen by `cfg(test)` or
  a test-only feature. HERE: the seam is a trait whose implementation the
  run carries as a value — the trait-object route, with no generic leaking.
  He uses "mock" for every kind of double; Meszaros's names are kept here.
- No single mocking library or approach had won; `mockall` the "most
  extensive and thorough" he knew (2021). HERE: corroborates `mockall` as
  the generated double when no real one is feasible.
- `#[cfg(test)]` is for test-only accessors to internal state and for
  test-only bookkeeping held ON THE INSTANCE (his example: a writer counting
  its own write-throughs in a field), never globally. HERE: this is the
  shape AU26's parse counts take — a count on the loader value each case
  owns, not a process static. He notes `cfg(test)` is set only for the
  crate compiled as the test, so an integration test does not see the
  library's `cfg(test)` items — which is why shared test utilities sit
  behind a feature (corroborates the `test-util` row, AU34).
- `compile_fail` doctests are "fairly crude" — they pass on any compile
  error, a missing semicolon included — so fine-grained compile-failure
  checks use `trybuild`. HERE: corroborates `trybuild` for the static gates
  (AU32).
- Clippy's correctness lints belong in CI; `rust_2018_idioms`,
  `missing_docs` and `missing_debug_implementations` are worth enabling.
- Fuzzing (`cargo-fuzz`, `arbitrary` to build structured inputs) finds
  crashes; property testing (`proptest`) checks behaviour, commonly against
  a simple naive implementation known to be right — differential testing;
  sequences of operations are tested by generating a list of an
  `Operation` enum and minimising failures. HERE: corroborates the
  reference-model row (proptest state-machine).
- Nondeterministic failures come from races and undefined behaviour; Miri
  and Loom augment tests for them. HERE: `unsafe` is forbidden, so Miri's
  case is mostly moot; Loom models `std` threads, not compio tasks — judged
  only if a concurrency slice needs it.
- Performance tests: look at the distribution over many runs, not one
  (criterion, hdrhistogram); keep the compiler from optimising the measured
  work away (`std::hint::black_box`); measure nothing but the target —
  printing, random generation, clock reads and config reads dominate a
  loop. HERE: the `perf-assert` ceilings and the profile skill.

**Blandy, Orendorff and Tindall, _Programming Rust_ (O'Reilly, 2nd ed.),
chapter 8 "Tests and Documentation", read in full 19 Dec 2026** from a copy
the operator supplied; licensed text is never committed, only these claims in
our words:

- `cargo test` runs a crate's tests on several threads at once by default;
  one thread is an opt-in flag. HERE: corroborates "isolation must hold under
  `cargo test` threads" — a case that passes only serialised has shared state,
  and serialising it is never the fix (AU26, AU30).
- Integration tests are each compiled as a separate crate linked to the
  library, so they see only its public API, "just as a user would"; large
  input files belong under `tests/`, not `src/`. HERE: corroborates the
  integration middle through the public API and `tests/fixtures/<boundary>/`
  for recorded bases.
- `#[cfg(test)]` code costs nothing in a release build, so test support
  sits in a `cfg(test)` module beside the code. HERE: the instance-held
  bookkeeping row (with Gjengset).

**Flitton and Morton, _Async Rust_ (O'Reilly 2024), chapter 11 "Testing",
read in full 19 Dec 2026** (the supplied copy is O'Reilly's machine
translation into German; claims checked against the English listings it
keeps); our words only:

- Inject what a function depends on through a trait and hand the test a
  generated double (`mockall`), set up arrange, act, assert; the point is a
  test needing no shared external state, re-runnable at once. HERE:
  corroborates the seam-as-trait row and `mockall` for scripted doubles.
- Concurrency defects hide on a single-threaded runtime and surface on a
  multi-threaded one, or wherever a task yields between a read and its
  write. HERE: corroborates running concurrency cases where tasks really
  interleave, and the two-runs-at-once cases (`two_runs_at_once_…`).
- Do not point tests at one shared local server: the tests run concurrently
  and race on its state, and a destructive call cannot be repeated; a mock
  server owned by the test and gone when it ends keeps each case "atomic".
  HERE: corroborates a fresh fixture per case and the per-run forge answerer
  (AU27); our mock server is httpmock, theirs mockito.
- Fine-grained future tests: poll futures by hand to choose the order they
  run in, assert pending or ready at each step, and so test interleavings a
  live system cannot be made to produce (theirs `tokio-test`). HERE: the
  runtime-agnostic form for compio is `futures-test` (companion of
  `futures-util` 0.3.34, already in the build; not yet a dependency) —
  CANDIDATE, judged in the slice that needs an interleaving case.
- CONFLICT: their deadlock and channel-capacity tests bound a real wait with
  a 5-second wall-clock timeout. Settled HERE against it: time is an event
  the case controls and no case waits on a clock (the `wall_clock` gate);
  a deadlock is shown by polling by hand that a future stays
  pending, which their own fine-grained section does.

Open rows: full texts of Spadini, Petrović and Ahmed; the rest of Rust for
Rustaceans where a slice touches it (chapter 10 did not survive the supplied
copy); the rest of Programming Rust and Async Rust where a slice touches it.

The Rust forums, title-restricted search, eight threads read in full or
marked where only summarised (likes are the posts' own like counts):
users 17700 "Rust Mock Shootout!" (2018, 48), users 5622 "Why does Rust test
framework lack fixtures and mocking?" (2016, 31), users 140017 "How to simulate
I/O errors when writing integration tests for a binary crate?" (2026, 21,
accepted answer), internals 6354 "Past, present, and future for Rust testing"
(Gjengset, 2017, 104 posts), internals 6605 "Pre-RFC: Lightweight test
fixtures" (2018), internals 22034 "Testing and mocking based on name
conversion" (2024), users 28997 "Write-up on using typestates" (Biffle, 2019,
30), users 95132 "mockall not well supported by IDEs" (2023, 11). What two or
more posters said, and where it lands here:

- Logic separated from I/O and handed its I/O through a trait or generic
  (killercup, CAD97 twice, throwable-one, MuldeR) — the seam rule; CAD97 names
  it sans-IO.
- A real in-memory provider over a mock; a test that checks how a dependency
  was called couples to it (Khimru, CAD97; Alan Somers layers mocks for units,
  fakes for functional tests) — the real-double-first order.
- Fixtures as values a case asks for, pytest-style with RAII, over JUnit
  setUp/tearDown (matklad twice, epage, vorner, dtolnay, Centril; Alan Somers
  dissents) — `rstest` `#[fixture]`, which internals 6605 records arriving as
  the community's answer.
- I/O failure is driven at the seam first (emy: "stub the I/O layer"); OS
  tricks are brittle and platform-bound (a directory as stdin for EISDIR, a
  closed fd for EBADF, a closed pipe for EPIPE, a removed directory before
  `read_dir` iterates; `LD_PRELOAD`, FUSE, ptrace; permission bits fail on CI
  runners as root) — the in-memory double's overrides are how this repository
  reaches those shapes.
- Isolation matters because the runner is parallel (CAD97; jsgf asks for
  process isolation for global state) — no statics, a fresh fixture per case.
- Property testing (Keean Schupke, Centril twice) — `proptest`.
- Typestate's cost: Biffle, its best-known advocate, later warns against
  over-investing in type-level encoding and falls back to runtime checks when
  states multiply (Hadrien G.) — settled lifecycles only, as adopted.
  Unread tails of 5622, 140017, 6354, 22034, 28997 and 95132 (posts past the
  fetched page) are open rows. Rainsberger, "Integrated Tests Are A Scam" and
  Hynek, "Don't mock what you don't own" are read (corroborated rows above).
  Leads named by two or more practitioners and not yet read: Bernhardt,
  "Boundaries" (functional core, imperative shell);
  Pool's RustConf 2024 cargo-mutants talk; Gjengset's property-testing video.

r/rust, through the Pullpush archive (19 Dec 2026; scores are the posts'
own): "cargo-nextest: a new test runner" (2022, 335/44), "pytest features in
Rust" (2022, 39/10), "Testing in rust: are there any useful crates"
(2022, 46/11), "cargo-mutants 0.2.9" (2022, 60/34) and "The Typestate Pattern in
Rust" (2019, 275/73), read. What they add:

- The built-in runner puts a crate's tests in ONE process on many threads,
  so tests touching process-global state step on each other; the top
  comment (23) asks for a process per test so tests may touch globals and
  restore them; nextest's author (88) confirms it runs each test in its own
  process, "so the shared resource issue is moot". CONFLICT, settled HERE
  against relying on it: a process per test hides shared state rather than
  removing it, and batten runs verbs in process, two runs at once (AU26's
  six cases passed under nextest and failed under `cargo test`). Isolation
  holds under both runners; nextest is the runner, not the isolation.
- Against a real external service, each test leases one resource from a
  pool and a cleanup returns it (nextest's author). HERE: only in a
  recorder or contract case; the middle uses the double.
- Fixtures clean up through RAII — a value whose `Drop` tears down, as
  `tempfile`'s directories do (masklinn, kvece); `rstest` fixtures return
  such values, and its `#[once]` fixtures are never dropped. Parameterised
  cases: `rstest` `#[case]` and `test-case` named most. HERE: corroborates
  the fresh-fixture-per-case row; `rstest` stays a CANDIDATE until its slice.
- cargo-mutants (2022): mutation testing's cost is surviving mutants nobody
  will test, its value that a survivor points at untested behaviour
  (insanitybit); an integration-only suite was flaky and slow because every
  case ran every real component, so a failure named no module (Noctune).
  HERE: consistent with the middle on verified doubles, never on real
  components; cargo-mutants stays the adequacy measure.
- Typestate (2019, 275/73): received well (encode the protocol in types, not
  in a doc warning); one top reply (38) notes the consuming-transition form
  is, strictly, session types. HERE: the corroborated typestate row stands;
  the name is kept as the community uses it.
- Retry rows: the searches for mocking, mockall, test doubles, integration
  tests, snapshot testing, insta and proptest were rate-limited after six
  attempts each — not absences.

### Worked examples (ours)

Written here for this repository, in its own idiom, so no practice above
rests on a listing nobody can read. Names are generic; none is copied from a
source. Each illustrates a rule cited above, not a finished API.

**1. A seam the run carries, its in-memory double, one contract case.** The
boundary is a trait; production holds the real implementation as a value
handed down from the run's entry; the double lives beside it in the same
crate (Google: the owner writes the fake) behind the `test-util` feature.

```rust
/// The boundary: what this crate needs from a key-value store, nothing more.
pub trait Store: Send + Sync {
    fn get(&self, key: &str) -> Result<Option<Vec<u8>>, StoreError>;
    fn put(&self, key: &str, value: &[u8]) -> Result<(), StoreError>;
}

/// The one real implementation, carried by the run (never a static).
pub struct OnDisk { root: std::path::PathBuf }
impl Store for OnDisk { /* reads and writes under `root` */ }

/// The fake: a working implementation with a shortcut (memory, not disk).
#[cfg(any(test, feature = "test-util"))]
#[derive(Default)]
pub struct InMemory { cells: std::sync::Mutex<std::collections::BTreeMap<String, Vec<u8>>> }
#[cfg(any(test, feature = "test-util"))]
impl Store for InMemory { /* the same contract, held in the map */ }

/// The contract: one script, both implementations, transcripts compared.
#[cfg(test)]
#[test]
fn the_memory_store_answers_what_the_disk_store_answers() {
    fn script(store: &dyn Store) -> Vec<String> {
        let mut seen = Vec::new();
        seen.push(format!("{:?}", store.get("absent")));
        seen.push(format!("{:?}", store.put("k", b"v")));
        seen.push(format!("{:?}", store.get("k")));
        seen.push(format!("{:?}", store.put("k", b"w")));
        seen.push(format!("{:?}", store.get("k")));
        seen
    }
    let disk = OnDisk::under(&scratch::fresh());
    assert_eq!(script(&disk), script(&InMemory::default()));
}
```

Mutation check: change `InMemory::put` to keep the first value; the case
must go red. A double with no such case is unproven (Meszaros: at least one
test without the double).

**2. Bookkeeping on the instance, never in a static.** A count a case
asserts belongs to the value the case owns, so two cases in one process
cannot read each other's (Meszaros's Interacting Tests; AU26).

```rust
pub struct Loader<'a> {
    files: &'a dyn Files,
    parses: std::cell::Cell<u32>, // counted on THIS loader only
}

impl Loader<'_> {
    pub fn config(&self, path: &Path) -> Result<Config, LoadError> {
        if let Some(hit) = self.cached(path)? { return Ok(hit); }
        self.parses.set(self.parses.get() + 1);
        self.parse(path)
    }
    #[cfg(any(test, feature = "test-util"))]
    pub fn parses(&self) -> u32 { self.parses.get() }
}

// Wrong: `static PARSES: AtomicU32` — every case in the process moves it.
```

**3. A fresh fixture over an immutable recorded base, varied as a typed
value.** The recording is parsed by production's own parser; the case
changes only what its scenario is about, in the type system.

```rust
fn recorded_repo() -> RepoState {
    // Committed by the recorder; parsed, never hand-typed.
    RepoState::parse(include_bytes!("../fixtures/repo/recorded.json")).unwrap()
}

#[test]
fn a_protected_default_branch_refuses_the_push() {
    let repo = RepoState { default_protected: true, ..recorded_repo() };
    let files = Memory::seeded(&repo);  // read-only base below, writable layer above
    let verdict = push(&files, &repo, Branch::default());
    assert_eq!(verdict, Verdict::Refused(Refusal::Protected));
}
```

**4. A spy only where the interaction is the behaviour.** Queries are
answered by a fake and asserted by state; a spy records only calls that
change the world (Google ch. 13: interaction testing for state-changing
calls).

```rust
#[derive(Default)]
struct Publishes(std::sync::Mutex<Vec<(Ref, Sha)>>); // records, answers Ok

impl Publisher for Publishes {
    fn publish(&self, r: &Ref, sha: &Sha) -> Result<(), PublishError> {
        self.0.lock().unwrap().push((r.clone(), sha.clone()));
        Ok(())
    }
}

#[test]
fn a_green_lap_publishes_its_head_once() {
    let spy = Publishes::default();
    lap(&fake_forge(), &spy).unwrap();
    assert_eq!(*spy.0.lock().unwrap(), vec![(Ref::head(), sha("abc"))]);
}
```

**5. A property checked against a naive model.** The real structure and a
simple version known to be right receive the same generated operations;
any divergence is the failure, shrunk to the shortest sequence.

```rust
#[derive(Debug, Clone)]
enum Op { Put(u8, u8), Remove(u8), Get(u8) }

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        (any::<u8>(), any::<u8>()).prop_map(|(k, v)| Op::Put(k, v)),
        any::<u8>().prop_map(Op::Remove),
        any::<u8>().prop_map(Op::Get),
    ]
}

proptest! {
    #[test]
    fn the_cache_agrees_with_a_plain_map(ops in proptest::collection::vec(op(), 0..64)) {
        let real = Cache::new();
        let mut model = std::collections::BTreeMap::new();
        for op in ops {
            match op {
                Op::Put(k, v) => { real.put(k, v); model.insert(k, v); }
                Op::Remove(k) => { real.remove(k); model.remove(&k); }
                Op::Get(k) => prop_assert_eq!(real.get(k), model.get(&k).copied()),
            }
        }
    }
}
```

**6. A static gate proven by a compile failure.** A sealed trait means only
this crate can implement the seam; `trybuild` shows the banned form fails
with the expected error, not any error.

```rust
// tests/ui/seal.rs — must not compile
struct Mine;
impl batten_fsio::Files for Mine {} // error[E0277]: `Mine: Sealed` is not satisfied

// tests/compile_fail.rs
#[test]
fn only_this_crate_can_implement_the_seams() {
    trybuild::TestCases::new().compile_fail("tests/ui/*.rs");
    // the expected stderr is committed beside it as tests/ui/seal.stderr
}
```

**A crate named anywhere else in this file and absent from these tables is a
CANDIDATE, not a decision**, until its slice reads it and adds its row with
the evidence.

Not yet read (each read in the slice that touches it, never filled from
recall): `regorus`, `toml`/`toml_edit`, `jsonschema`, `schemars`, `json5`,
`yaml-rust2`, `struson`, `ignore`/`globset`, `tar`/`zip`, `sysinfo`, `nix`,
`rustix`, `signal-hook`, `etcetera`, `ra_ap_syntax`, `syn`, `object`, and the
remaining `compio-*` crates.

- Keep `main` thin: logic in the library (`lib.rs` + modules) so it's testable.
  The binary only parses args, calls `run`, and maps the result to an exit status.
- Library code obeys the workspace lints: no `unwrap`/`expect`/`panic` on
  reachable paths, no stray `print*!` (the binary boundary is the one sanctioned
  place to write stderr), `unsafe` forbidden.
- Every behavioral change ships with a test, and a test must be **shown able to
  fail**: where the environment cannot produce the failing condition — this
  sandbox runs as root, so permission bits never bite — extract the decision and
  test it directly (`markers::scannable`) rather than asserting a conclusion over
  a precondition that was never created. A test that still depends on such a
  condition asserts its own premise before its conclusion; `tests/primitives.rs`'s
  `every_permission_drop_asserts_its_own_premise` is the gate (CLOUD-249).
- **The test portfolio is the testing trophy, mapped onto Rust's own test
  layers; every layer earns its place, the middle is the largest** (Kent C.
  Dodds, "The Testing Trophy and Testing Classifications"; The Rust Book
  ch. 11.3 "Test Organization"):

  1. **Static — the base.** A rule a type or a lint can hold is never left to a
     test; a value that cannot be constructed needs no case. The authority is
     the **Rust API Guidelines**, read 19 Dec 2026 at
     `rust-lang.github.io/api-guidelines` (checklist and type-safety pages).
     Items read and adopted as defaults:
     - **Type safety:** C-NEWTYPE (newtypes provide static distinctions — a
       digest, a branch, a pin, a repo-relative path are distinct types);
       C-CUSTOM-TYPE (arguments convey meaning through types, not `bool` or
       `Option`); C-BITFLAG; C-BUILDER (builders enable construction of
       complex values).
     - **Dependability:** C-VALIDATE (functions validate their arguments);
       C-DTOR-FAIL (destructors never fail); C-DTOR-BLOCK.
     - **Future proofing:** C-SEALED (sealed traits protect against downstream
       implementations — a seam's implementers are its real one and its
       double); C-STRUCT-PRIVATE; C-NEWTYPE-HIDE; C-STRUCT-BOUNDS.
     - **Predictability and debuggability:** C-CTOR, C-METHOD, C-NO-OUT,
       C-DEREF, C-CONV-SPECIFIC, C-OVERLOAD, C-SMART-PTR; C-DEBUG,
       C-DEBUG-NONEMPTY.

     **Lints and tools in force (read in the workspace, 19 Dec):**
     `unsafe_code = "forbid"`, clippy `pedantic` under `-D warnings` in the
     lap, `unwrap_used`, `disallowed-methods`/`disallowed-types` gates,
     rustfmt, `cargo-deny`, `cargo-semver-checks`.

     **Not yet read, so not yet doctrine (each read before it is relied on):**
     the guidelines' interoperability, macros, documentation, flexibility,
     naming and necessities sections (C-GOOD-ERR, C-COMMON-TRAITS, C-CONV and
     the rest); exhaustive matching via `clippy::wildcard_enum_match_arm`;
     `trybuild` compile-fail cases as the proof a static gate holds; `const`
     assertions. Each is a hypothesis until its source is read and recorded
     here; AU32 reads them first. ("Parse, don't validate" and typestate were
     read since and are corroborated rows in the practice table above.)

  2. **Unit — `#[cfg(test)] mod tests` beside the code.** Private decision
     functions tested directly, without the I/O around them (`markers::scannable`
     above). Invariants over an input space are `proptest` properties, not a
     handful of picked examples. A public item's example is a doc test, which
     rustdoc compiles and runs, so the documentation cannot drift from the API.
  3. **Integration — the heavy middle, where most cases live.** `tests/it/`, one
     crate (one link) calling the library's PUBLIC interface in process over
     fixtures. Our own code runs for real; every external boundary is its
     verified double (below), never the real system. Cases are data-driven: one driver, many typed
     inputs (`rstest` `#[case]`); `insta`/`expect-test` only where a rendered
     output IS the specification (a message's wording), never to pin whatever
     the code emits today.
  4. **End-to-end — the thin top.** The compiled binary only where the process
     boundary is the subject (below); the real external system only in a
     recorder, run on purpose, whose recording feeds the middle.

  **Test values are typed values of the interface's own types.** A recording is
  read through PRODUCTION'S OWN PARSER (`schema::listing`, the forge reply
  decoder, the config loader), so a case's base is the very value production
  would hold, proven to be one the real system produced. A case varies it in the
  type system — struct update `Answer { status: 404, ..recorded() }`, a builder,
  a constructor, a `proptest` strategy over the type — so the compiler checks
  every override, a value the type cannot represent cannot be written, and an
  interface change breaks the cases built on it at compile time instead of
  leaving them testing a shape that no longer exists. Never a hand-edited copy
  of a recording's bytes; never an untyped string or map standing in for a type.

  **Test doubles are named by what they do** (Meszaros, via Fowler's
  "TestDouble"): a _dummy_ is passed and never used; a _stub_ returns canned
  answers; a _spy_ is a stub that records how it was called; a _mock_ is set
  with expectations it verifies; a _fake_ is a working, simplified
  implementation. WHERE A DOUBLE GOES is decided by the boundary, never by
  cost:
  - **Inside the process, our own code runs for real:** the library's modules,
    parsers, decisions and in-memory stores are never doubled against each
    other — a double between two of our own types tests the double.
  - **At an external boundary, the verified double, always:** the filesystem,
    processes and their byte streams, the clock, the environment, the network
    and forge, the suite tools, MCP servers. The real system appears ONLY in
    that double's contract case (the "verified fake": the same cases run
    against the real implementation and the double) and its recorder. An
    integration or unit case that reaches a real external boundary is a
    defect, whatever it would prove — that is e2e cost in the middle.
  - **Which double:** the seam's real in-memory double first — a working
    implementation that also records what it was asked, so one double serves
    as fake, stub and spy, proven once by its contract case (corroborated:
    joshuadavidthomas, ck3mp3r, rust-skills, MS M-MOCKABLE-SYSCALLS). A
    `mockall` mock only where no real double is feasible, or where the
    interaction itself is the behaviour, since a mock couples a case to how
    the code calls, not what it produces.

  **Each case owns a fresh fixture** (Meszaros's "fresh fixture"): built by a
  factory (`rstest` `#[fixture]`) per case, never a process-wide counter, slot,
  directory or memo another case can move. Isolation never depends on the
  runner: nextest runs each case in its own process, `cargo test` runs them as
  threads of one, and a case must pass under both. A recording on disk is a
  shared IMMUTABLE fixture, read-only by construction; writes go to the case's
  own layer above it.

  **Adequacy is measured, not assumed.** cargo-mutants is the mutation harness:
  a surviving mutant is a behaviour no case pins. A parser of untrusted input is
  fuzzed (`fuzz/`). Coverage is a pointer to unexamined code, never a target.

  Within that portfolio:
  An integration case calls the library's public interface IN-PROCESS over a
  fixture. Spawn the compiled binary only at the process boundary, one case
  per boundary behaviour (`crates/batten/tests/it/cli.rs`): where the subject is
  the process boundary itself — argv parsing, exit codes,
  signal handling, stdout framing — and mark that call `// PROCESS-BOUNDARY:
<reason>`; any other spawn is a defect `binary_spawn_ratchet` counts and
  ratchets down (CLOUD-2904).

- **Every true external boundary is a seam a case swaps for an in-memory
  form; a case never pays for the real one unless the boundary IS its subject
  (CLOUD-3135).** Each boundary is worked as ONE THIN VERTICAL SLICE, carried
  through all six steps — and its cases moved — before the next is started:

  1. **Seam.** A trait whose one real implementation the RUN carries as a value
     (`Entry::with_suite`, `with_forge`, `with_files`). Never a process-wide
     slot, never `thread_local!`: two runs in one process each see their own.
  2. **Recorded base.** A recorder case (`#[ignore]`, run on purpose) captures
     the real system's own answer once — its JSON, its HTTP exchange, the tree
     it leaves on disk — committed under `tests/fixtures/<boundary>/`. This is
     the trophy's thin top: e2e made fast and repeatable, re-recorded when the
     dependency moves so the diff says what moved.
  3. **Factory = the recording, parsed to its type, then typed overrides.**
     Every case asks a factory for a FRESH fixture: the recording read through
     production's parser into the interface's own type, then changed in the
     type system (struct update, builder, constructor, `proptest` strategy)
     into only what its scenario needs — the error, the empty listing, the huge
     file, the refusal, the clock past a deadline, the shapes e2e can never
     reach. Never a hand-edited copy of the recording's bytes, never shared
     between cases. A re-record that moves the base turns the cases built on it
     red, for a reason the diff names; an interface change breaks them at
     compile time.
  4. **Double from the ecosystem, never hand-rolled.** Before any code, the
     slice's task note names what the dependency under test ships for testing
     (its test-utility crate, its in-memory or mock backend, its documented
     test pattern), then the ecosystem's idiomatic tool for that kind of double.
     Only what neither provides is written here, with the reason at the code.
     The choices and their evidence are the catalogue above.
  5. **Contract.** One case runs the real implementation and the double over
     the recorded base and compares what each answered; shown red with a
     planted defect before it is trusted; listed in `binary_spawn_ratchet.rs`
     `FAKES` (`every_fake_is_proven_against_what_it_fakes`).
  6. **Gates — the whole stack, one per way the slice can regress.** A slice is
     closed only when each regression below has its gate, the strongest that
     can hold it:
     - **The type system:** the trait's real implementation and its double are
       the only implementers, constructors private, so a case cannot reach the
       boundary another way — it does not compile.
     - **clippy** `disallowed-methods`/`disallowed-types`: the direct form
       (`std::fs`, `temp_dir()`, `env::set_var`, a process-wide `static`)
       banned outside the seam.
     - **The hook's rego policy:** the edit that writes the banned form is
       refused before it reaches clippy.
     - **A standing `[[codemod]]` recipe:** `doctor` reports any regrowth as
       pending rewrites.
     - **Ratchet cases:** spawns (`binary_spawn_ratchet`, `real_tool_count`),
       `PROCESS-BOUNDARY` marks, `FAKES` with its contract and `RECORDINGS`,
       `UNRECORDED` only shrinking, the modules ratchet for coupling.
     - **cargo-mutants:** a surviving mutant in the seam or the double is a
       behaviour its contract does not pin.
     - **The runner:** the suite passes under nextest (a process per case) and
       `cargo test` (threads), so shared state fails one of them; nextest
       flags a case over the 10 ms target; the `trophy` profile kills at it.
     - **The case-shape gates:** `wall_clock.rs`, `silent_skip.rs`,
       `cfg-gated-test`, and `ambient_authority.rs` over the shipped closure.
     - **hk pre-commit and the lap's `verify`** run the stack, so a commit and
       a landing both face it.

  The boundaries, and what each slice is built from (the ecosystem column is
  confirmed by each slice's own search, never assumed from this table):

  | Boundary             | Seam on the run                                                            | Recorded base                                          | Double (ecosystem)                                                          | Real disk/process only where                                         | Never                                                                          |
  | -------------------- | -------------------------------------------------------------------------- | ------------------------------------------------------ | --------------------------------------------------------------------------- | -------------------------------------------------------------------- | ------------------------------------------------------------------------------ |
  | the filesystem       | `fsio::files::Files` (`Entry::with_files`)                                 | a real run's tree, `tests/fixtures/files/<scenario>/`  | `vfs` `MemoryFS`; factory `Memory::seeded` = `vfs` `OverlayFS` over it      | git through gix, durability, spawned children: `assert_fs` `TempDir` | `std::fs` or `temp_dir()` in a case; a hand-rolled tree copy or scratch helper |
  | the engine           | the library in process (`common::run_in`, `wired_in_process`)              | —                                                      | —                                                                           | the process boundary is the subject                                  | `common::batten()` for a lap a case does not kill                              |
  | the host environment | stated per run (`host::with_env` / `lap_env::with_env`, owed onto the run) | each harness's recorded environment                    | `temp-env` where a scope is the subject                                     | —                                                                    | `std::env::set_var`; a process-wide slot                                       |
  | git                  | gix in process                                                             | a `gix-testtools` scripted fixture, built once         | `gix-testtools`                                                             | the git CLI is the subject                                           | `git add` + `git commit` per case (1,797 `git` calls measured)                 |
  | HTTP / the forge     | `rest::Fixture` + `fetch::Answering` on the run                            | httpmock recordings per harness and route              | httpmock playback                                                           | the recorder                                                         | a hand-typed response body; a hand-built TLS server                            |
  | byte streams         | `exec` child output                                                        | a real child's streams                                 | compio's own in-memory impls (`&[u8]`, `Cursor<Vec<u8>>`, `null`, `repeat`) | the pipe is the subject                                              | a pipe or a file standing in for bytes                                         |
  | the suite tool       | `mutate::schema::Suite` / `LapSuite` on the run                            | the tools' own `--list --json` / message-format output | the recording replayed through production's parser                          | the contract                                                         | a fixture crate built per case (117 measured); an argv-matched canned answer   |
  | time                 | a clock value on the run                                                   | —                                                      | `mock_instant`, or an event the case controls                               | —                                                                    | `sleep N`; a process-wide clock slot                                           |

  **Measured, 19 Dec, why this table is the rule and not a list of fixes:**
  every double on the branch but one (the redb in-memory unit store) was
  hand-written, and of `rstest`, `tempfile`, `assert_fs`, `temp-env`,
  `mock_instant`, `mockall` and `autospy` none was a dependency. Boundaries
  were fixed one red at a time, so the filesystem had no seam at all (848
  `common::write` and 574 `std::fs::write` in integration cases, 938 in
  library tests) and parse counters were shared by every case in the process.
  The same day a recorded tree was copied into memory by a hand-rolled walk
  while `vfs`'s own `OverlayFS` is documented for exactly base-plus-overrides.

  **The engine side holds the seam, so the case can use it.** A host read goes
  through `host::var` (clippy bans `std::env::var`/`var_os`): a
  direct read skips the scope, so an in-process lap read the real host —
  measured, `MUTANT_PHASE` read straight from the process left an in-process
  seed with no reach phase. A child's environment takes the stated scope
  (`exec::spawn_child`, `capture::on_runtime`), so what a case states reaches
  what the engine spawns. A slow case is a missing seam, never a load
  problem: 2.5–9.5 s per conformance case alone, with its suites running in
  0.08–0.5 s, was cold builds, git setup and spawned laps.

  **EVERY FAKE HAS ONE CONTRACT CASE: the trophy's e2e tier.** The same scenario
  run once through the real boundary and once through the fake, its observable
  results compared (exit, streams, what the store or journal holds). That case
  is the only one at the boundary that pays the real tool, and it is what lets
  every other case trust the fake. A fake without it is an assumption, and a
  case green on it proves nothing (16 Dec: the in-process engine builder
  differed from the spawn five ways, the in-memory store answered one thread,
  and each surfaced as a red elsewhere rather than in a case of its own).

  **A slow or red case is fixed by its fixture, in this order, before any other
  move:** name the case's subject; route everything that is not the subject
  through the seam above; keep a real process only where the subject is that
  process. Never: profile or speed up the real setup, cache a real run as a
  template, write a shell fixture script, match argv strings, or raise a
  timeout. Measured on N2 (16 Dec): 9.35 s of 11.9 was a real reach seed its
  subject (the kill) never needed; through the `Suite` fake it is 0.3 s.

- **A platform split inside a case is `cfg!`, never `#[cfg]` over it**, and
  `cfg-gated-test` is the gate rather than this bullet. An attribute deletes the
  case on every other target, so `cross-check` type-checks only the arm the local
  host admits and the next edit to the other one is discovered by CI; `cfg!` keeps
  both compiled and states the off-platform contract where a reader sees it.
  Measured on CLOUD-1148: `scratch.rs`'s reaper case asserted collection
  unconditionally, the `windows` job reddened alone, and the first fix put
  `#[cfg(unix)]` over it — which turned the leg green while leaving one arm never
  compiled where it is authored.
  The rule is a RATCHET over the diff, not a state check: a case whose SUBJECT
  does not exist off the platform is a different thing, ~40 of those are in this
  tree, and the class declares an `override` route whose precondition is exactly
  that — the case reaches a symbol the other target does not have, so a `cfg!` arm
  would not type-check. Red is not the precondition.
- **Time is an input to a case, never what it asserts**, and `wall_clock.rs` is
  the gate. A bound the case imposes and a deadline its poll gives up at are
  inputs. A ceiling or floor on elapsed time is an assertion about the scheduler,
  so assert the outcome it stands in for: the kill line, the recorded escalation,
  or the timeout the code names. Measured on CLOUD-2059: eight clock assertions
  were replaced by their records, and one had been vacuous. Its group emptied on
  its own inside the ceiling, so it passed with no escalation at all.
- **A missing tool is a failure, and a missing subject is a `cfg!` arm.**
  `silent_skip.rs` is the gate: no case returns before it asserts unless an
  `if cfg!(…)` holds the `return`. A case that probes for a tool and returns
  when it finds none passes, so the leg that lacks the tool reports coverage it
  does not have. A pinned tool is `common::require_tool`, which fails when the
  tool does not resolve. Measured on CLOUD-2059: 37 such cases, including every
  `pkl` case on the three legs that never installed `pkl`. A deliberate skip is
  `#[ignore]` in whatever form, and `test skip refused` counts every form.
- **Flakes are fixed, never retried.** `suite retry refused` in
  `policy/nextest-slow.rego` refuses `retries` in the runner config. An
  override that schedules one case apart (`threads-required`, `test-group`)
  owes a tracker row directly above it, as a slow-timeout override does.
- Branch on the named `ExitCode` variants in `crates/batten-base/src/exit.rs`, never
  integer literals. One table, no per-verb exception: `2` is the policy verdict
  everywhere — a `check` violation and a `hook` deny alike — and `1`/`3` are the
  only codes a Batten failure produces, so no failure path can block a call.

## The spawn census: on a deny, resolve names — never grep

`clippy::disallowed_types` refuses `std::process::Command`, and each site carries
its verdict in the `#[expect(..., reason = "...")]` on the line it describes.
There is no census table and no count to maintain: `#[expect]` rather than
`#[allow]` means a **deleted** spawn with a stale annotation is red too, so the
inventory self-cleans in both directions (CLOUD-743, the mechanism CLOUD-320
shipped without). **A new spawn is refused**: `spawn add other` denies any
escape added under `crates/batten/src` against `origin/main`, with no override
route. The annotation records why an EXISTING site stays; it never admits one —
an author writing their own reason is the judged party answering the gate. A
spawn the crate can replace in process is a defect, not an inventory row
(CLOUD-2255 removed `sed` and `git` from the mutation runner on that ground).

**MUTATION OF RUST IS CARGO-MUTANTS, AND ONLY CARGO-MUTANTS** (CLOUD-2253). No
`#MUTANT` row ever mutates a Rust source, and none is written to: the only
`#MUTANT` text in a `.rs` file is fixture data inside the row runner's own
tests (`tests/it/mutate.rs`), describing toy rego, shell and TOML sources.
`MUTANT_RUNNERS` hands every Rust source to cargo-mutants, and
`mutation_markers.rs` refuses a hand-rolled Rust marker at build time. A row is the
non-Rust fallback, for the rego, YAML and TOML sources cargo-mutants cannot
mutate (`rules/policy-modules.md`). Read <https://mutants.rs/> before changing
how it runs.

**On a deny, find the related sites with Serena's `find_referencing_symbols` over
`std::process::Command` — not `grep`.** rust-analyzer is live here and does true
name resolution; a string scan does not. That is not a preference: `surface.rs`
imports `clap::Command` bare, so the token names two different types in this
crate. Counting the sites with `grep` gave 14; a syntax-only matcher gives 11,
because a call expression looks the same whichever type it names. The answer is
neither, and reaching for a scanner is what produced both of the wrong turns
CLOUD-743 records. This is the one case, not the general rule: which instrument
answers which class of whole-tree question is `rules/scanning.md`. The
same applies to reading a deny message that
points at somebody else's remedy (CLOUD-437).

## Governing principles: lazy evaluation everywhere, async stream processing

**The owner's ruling (2026-12-12), and it outranks every "stays" verdict below.**
Two principles govern the engine:

- **Lazy evaluation everywhere.** Nothing is computed until something reads it,
  and nothing is computed twice in one call. A fact, a projection, a render or
  a parse is acquired on first read and shared through the call. No
  per-thread content cache stands in for passing the one value down.
- **100% async stream processing, on one IO stack: compio** (CLOUD-3135,
  superseding CLOUD-2692's split by IO class). Input is consumed as a stream,
  not read whole — a file, a pipe and a response body alike; a body is never
  collected to a `Vec` before its consumer reads it. Concurrency is async
  tasks, not a thread per pipe. Files, children and the network run on compio
  (io_uring on Linux with a polling fallback, IOCP on Windows, a pool on
  macOS): the socket, the CONNECT tunnel and the TLS session are tasks of the
  call's runtime, hyper riding them through `cyper-core`'s adapter. **Tokio
  is refused**: `tests/ambient_authority.rs` keeps it, `hyper-util`,
  `hyper-rustls` and `tokio-rustls` out of the shipped closure, so a second
  IO stack is a red gate, not a review comment.
- **A thread has two owners and no other home (CLOUD-3135), and clippy bans
  every spelling** (`thread::spawn`, `thread::scope`, `Builder::spawn`,
  `Builder::spawn_scoped`). A wait — on a child, a pipe, a file, a pidfd, a
  clock — is a task on `batten_fsio::stream::runtime()`, bounded by
  `pr_watch::clock::within`, and a watcher of a child is a future `capture::drive`
  polls beside it (`Watching`). Compute is `batten_fsio::stream::fan_out` /
  `fan_out_arriving`; work no caller waits on is `stream::off_clock`, the
  runtime's own blocking pool. A process-lifetime watch (a parent, an owner, a
  starter) is `exec::lifeline`, one listener over every pidfd; a background
  pass beside a synchronous caller is `exec::Coalesced`. Only those sites carry
  an `#[expect]` naming their owner; any other names the conversion it owes.
  A case whose SUBJECT is threads — racing creators of one file, a second
  thread waiting on a held lock — keeps them, with the `#[expect]` on its
  function saying so; a case that spawns a thread to get something else done
  has missed its seam.

The table below records CLOUD-747's older verdicts: "threads stay, async confined
to the network row" because "nothing measured asks otherwise". **Those verdicts
are superseded.** Each row there now owes its conversion. A "stays" verdict
needs a measured reason the principle cannot hold. "Nothing asks otherwise" is
no longer a reason. **Measured violations at `90cfa3e69` (CLOUD-2904):** eager
all-facts projection at `hook.rs:9800` and `rules.rs:5655`; eager fact
acquisition in `Facts`; `program_reach` recomputed five times per call; 627
whole-file reads in 103 files, with CLOUD-1525's `disallowed-methods` ban never
landed; `async fn` in 5 files. **The gate is five `batten.toml` ratchet rows**
against `origin/main`, judged at the call and in `enforce-tree`: `source read
ahead` (`read_to_string(`, `read_to_end(`, `.lines().collect`, `fsio` included), `path read ahead`
(`fs::read(` and `fsio::read(`), `fact read loose` (`in Fact::ALL`), `spawn
add ahead` (`thread::spawn(`, `thread::scope(`) and `input bind ahead`
(`thread_local!`: a thread-scoped seam is ambient state, and wrong once an async
task resumes on another thread). A count may only fall. The `fsio` migration is
neutral to them; a new whole-file read, eager projection, thread or thread-scoped
value is a rise. The rows that bring each count down are CLOUD-1525 (reads),
CLOUD-3134 (fact acquisition) and CLOUD-3135 (threads and thread-scoped seams). A whole-tree count is a gate, never a test case (the 10 ms
trophy). A groom checks each row against these
principles (`skills/groom/SKILL.md`, check 8).

## Concurrency posture — one authority, a verdict per row

CLOUD-747. This stance was re-derived independently in five places, each with its
own local reason and none pointing at the others; two of them argued partly on
**dependency cost**, a premise that dies the moment CLOUD-745 vendors an HTTP
client. This section is the one authority — the five sites cite it now instead of
each re-deriving it, and that consolidation is the deliverable.

Concurrency here is **OS threads**, and that is a statement about the crate's own
work rather than about the whole closure. **The sentence that used to follow it —
"`tokio` appears nowhere in `Cargo.lock`, and there is no `async fn` and no
`.await`" — went false when CLOUD-745 vendored hyper, and is corrected rather than
quietly dropped**: `tokio` is a declared dependency, `fetch.rs` is `async`
throughout, and the runtime it builds is bounded by the row below rather than by
its absence. `tests/ambient_authority.rs` is the gate on which clients may be in
the closure at all, and `clippy.toml` on the runtime's shape; neither is this
paragraph.

| Row                                    | Today                          | Verdict                                                      |
| -------------------------------------- | ------------------------------ | ------------------------------------------------------------ |
| `exec.rs` drain threads (one per pipe) | OS threads                     | **stays, because nothing measured asks otherwise**           |
| `exec.rs --jobs` bundle                | `std::thread::scope`, in waves | **stays, because nothing measured asks otherwise**           |
| the `ignore` tree walk                 | serial                         | **stays, because nothing measured asks otherwise**           |
| `capture`/`journal` lock               | std `File` advisory            | **stays**, on a reason that outlives the dependency premise  |
| `batten hook` runtime                  | none                           | **at most one, and never multi-thread**                      |
| mediated-call fact PROJECTION          | eager: every fact, every call  | **owed lazy, keyed by the module's `reads` (CLOUD-2904)**    |
| tree-surface fact ACQUISITION          | shared, resolved once per run  | **stays serial — measured at ~5.4 µs per declared document** |

**Both conditional rows have now been met, and by different measurements.**
Projection was CLOUD-834's, below; acquisition was CLOUD-935's, further down. The
two are stated separately on purpose — collapsing them is the exact error the
section after next records, where a verdict about projection was read as a claim
about resolution in general. CLOUD-834's row read
_"stays serial until the document is wide"_, and CLOUD-834 widened it: the policy
input carries the whole `Surface::Hook` fact set — receipts, keys, stop, waivers,
agent-sourced records — instead of four envelope fields. CLOUD-834's own body
predicted this needed a tokio runtime, on the premise that a wide document is
unaffordable resolved serially. **Measured, that premise is false**, because the
premise mistook _projection_ for _acquisition_: those facts were already resolved
at the boundary for the typed rule table, so widening the document serializes
what is in hand and acquires nothing. `perf-pair` against the merge base, one
machine, back to back:

| path          | base   | head   | ratio |
| ------------- | ------ | ------ | ----- |
| `noop`        | 3.0 ms | 2.9 ms | 0.990 |
| `passthrough` | 2.8 ms | 2.8 ms | 1.030 |
| `check`       | 3.7 ms | 3.7 ms | 0.999 |
| `hook`        | 3.3 ms | 3.4 ms | 1.027 |
| `wired`       | 7.6 ms | 7.5 ms | 0.985 |

Every path inside the 0.966–1.102 spread a null comparison of one identical
binary produces, and `passthrough` still sits **below** `noop` — the reading the
section below calls load-bearing, and the one a wide document was supposed to
destroy. So that verdict stands: **no runtime was bought, `tokio` stays absent
from `Cargo.lock`, and `ambient_authority.rs`'s `AMBIENT_CRATES` is untouched.**

**AND ITS SCOPE IS THE MEDIATED PATH'S PROJECTION, WHICH IS NOT THE WHOLE
QUESTION** (CLOUD-850). The table above measures `batten hook` — a wide document
built from facts the boundary had ALREADY RESOLVED for the typed rule table.
CLOUD-834's own closing line says so: _"To move it now, bring a number showing
resolution — not projection — is the cost."_ It was then written into this table
as an unconditional verdict, which reads as a claim about fact resolution in
general and is not one.

Tree-surface **acquisition** is the other half, and #620 measured nothing about
it: a migrated gate must CAUSE a file to be opened, because the bash task it
replaces opened it. Its scale is different too — 82 gates, 27 of which open more
than five files, on `Surface::Check`, which `perf-assert` deliberately budgets no
ceiling for. That row was stated separately and conditionally, and **CLOUD-935
has now met the condition CLOUD-834 named**: a number about acquisition rather
than about projection.

`mise run acquisition-bench`, this container, 100 runs per arm. ONE rule, ONE
module, and only the row's `documents` array grows — a rule per document would
have added a bundle, a module compile and an evaluation at every step, so the
curve would price four things and get reported as one.
`document_read_count.rs::one_row_declaring_n_paths_acquires_n_documents` pins
that the engine acquires once per declared path under exactly that shape, because
a sweep over a variable the engine ignored would still draw a tidy curve.

| declared documents | p50     | ratio to N=1 |
| ------------------ | ------- | ------------ |
| 1                  | 4.75 ms | —            |
| 16                 | 4.81 ms | 1.014        |
| 64                 | 5.17 ms | 1.088        |
| 256                | 6.12 ms | 1.289        |

The null is five identical pairs at N=256 and spreads **0.958–1.022**, so N=16 is
not distinguishable from noise, N=64 is barely outside it, and N=256 is real. The
term is linear and it is **~5.4 µs per declared document**.

**So the verdict is "stays serial", and now it says at what point it would stop
being true.** Against the ~5 ms process floor, acquisition needs roughly **900
declared documents** to double what `batten check` costs — and CLOUD-843's whole
campaign is 82 gates, of which 27 open more than five files, so a few hundred at
the end of it. Parallelising a 5.4 µs read would also have to buy back §6
byte-stability with a deterministic merge, which is the same bill the parallel
walker cannot pay. Bring a number over ~900 documents and this row moves.

`documents_acquired` is still the counter, and still for the reason it was: a
per-path read is well inside the noise of a process start, which is why the clock
arm has to reach 256 before it can see anything at all.

**The series stamp is `acquisition-wall-clock`, never `wall-clock`.** The
invocation series above and this one share a unit and nothing else, so a reader
plotting one stamp would put a 256-document sweep arm beside a `--help`
invocation and read the gap as a step change. `perf-record` takes the stamp from
`BENCH_METRIC`, and `crates/batten/tests/it/acquisition_metric.rs` asserts the task
sets it rather than trusting that it does.

**"Because nothing measured asks otherwise" is the literal wording, and it is the
point.** CLOUD-320's discipline is a verdict backed by a measurement rather than
an argument, and the failure it names is the next reader re-running an experiment
somebody already ran. To move one of those rows, bring a number.

### The measurements (this container, 2026-08-21)

`mise run perf`, 100 runs per path. The README publishes a series from a quieter
machine and those are the numbers to quote; these are ~2.5x slower across the
board, so read the **ratios and the headroom**, which hold in either reading.

| path                                            | p50      | p95      |
| ----------------------------------------------- | -------- | -------- |
| `noop` (process start, no config, no git)       | 5.08 ms  | 11.65 ms |
| `passthrough` (a call no rule selects)          | 4.41 ms  | 7.65 ms  |
| `check` (one-rule fixture repo)                 | 6.33 ms  | 16.55 ms |
| `hook`                                          | 8.93 ms  | 16.54 ms |
| `wired` (as `.claude/settings.json` invokes it) | 21.31 ms | 32.58 ms |

Plus one this repository's own tree, which is the reading the `ignore` row needs
and which `perf`'s fixture is too small to give: `batten check` over **654
tracked files** is **p50 8.67 ms, p95 12.6 ms** (hyperfine, 60 runs). Against the
5.08 ms floor, the whole of config load, trust resolution, the serial walk and
every static rule is **~3.6 ms** — on a 100 ms budget. The parallel walker would
have to buy back §6 byte-stability with a deterministic merge, and there is
nothing here for it to buy that back **with**.

`passthrough` sitting **below** `noop` is the other load-bearing reading: a call
no row selects for does less work than `--help`. That is not an accident, it is
the design — `required_checks_for` narrows to declared rows, `key_base_for` to
`requires_key` rows, an empty waiver table skips the clock, and `stop_facts` runs
only on the Stop event. **There is no serial fan-out on the mediated path to
parallelise**, which is why that row's verdict is "stays" rather than a refusal
of concurrency.

### `batten hook` builds at most one runtime, and never a multi-thread one

The blanket "builds no runtime" is retired, because it **collapsed two very
different answers** and the cheaper one is the one the fact model needs. Measured
out of tree (a scratch crate whose only dependency is tokio, so measuring this
did not vendor the thing being decided; hyperfine, 200 runs, against a floor arm
that constructs nothing):

| arm                  | p50     | p95     | over the floor (p50) |
| -------------------- | ------- | ------- | -------------------- |
| no runtime           | 2.01 ms | 3.24 ms | —                    |
| `new_current_thread` | 2.15 ms | 3.96 ms | **+0.14 ms**         |
| `new_multi_thread`   | 3.69 ms | 7.80 ms | **+1.68 ms**         |

A current-thread runtime is **noise** against the 100 ms ceiling. The
multi-thread arm's overhead is **twelve times** that — worse again at the tail,
and it grows a worker per core, for a workload that is one call's IO where there
is nothing to steal. So the bound is the shape, not the abstinence: **at most one
runtime per invocation, current-thread**. That is what CLOUD-757's `Surface` axis
should cite as the where-resolved boundary; it is a statement about the runtime's
shape, never about what a fact costs.

Both halves ship with a mechanism rather than as a sentence here (non-negotiable
rule 2): `clippy.toml` bans `tokio::signal::*` — signals stay `signal-hook`'s one
registry, so both ends of the pgroup protocol share semantics — and
`tokio::runtime::Builder::new_multi_thread`. Both are **inert today**, because
tokio resolves to nothing, and both go live the day an HTTP client arrives, which
is the day somebody would otherwise have had to remember them.

### Concurrency must not cost byte-stability

If the mediated fact set ever does resolve concurrently — the open row, which
CLOUD-834 is the consumer for — findings stay byte-stable under `-J`. That means
a deterministic merge over concurrently-resolved facts, which is the same
obligation the parallel walker carries and the same one that keeps it unbought.
Assert it with a counter and a repeat-run comparison, never with wall clock: a
timing assertion discriminates nothing here.

### The lock stays an OS advisory lock (std `File::try_lock`, ex-`fs4`), on the reason that survives

An OS advisory lock is **released by the kernel when its holder dies**. No
in-process primitive offers that, so a supervisor `SIGKILL`ed mid-write leaves a
reader a defined prefix instead of a lock nobody can release. That argument never
depended on the dependency count, which is why the conclusion is unchanged while
two of the comments stating it were not.

## Layout

The per-module map — every `src/*.rs` file, what it owns, and where its
rationale doc comment lives — is `mem:engineering/module-map`, kept current instead of a tree
restated here.
