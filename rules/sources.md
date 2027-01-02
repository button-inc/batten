---
batten:
  governs:
    paths: ["**"]
---

# Sources: proudly found elsewhere, on evidence

Decide on evidence, never recall: before a pattern, double, fixture or helper,
find what is already proven. A rule whose reason lives elsewhere is one the next
session argues itself out of, so a rule document states what only this
repository measured or read, and names in a line what any reader already knows.

**Three questions, three kinds of source — never one standing in for another.**

- **What to build (the principle):** proven, language-agnostic engineering —
  the practitioners' canon and peer-reviewed work (King, Minsky, Fowler, Beck,
  Meszaros, Feathers, Freeman and Pryce, Winters). The best inspiration is not
  tied to a language.
- **How to build it in this language (the implementation):** that language's
  grounded expertise — its project's books and guidelines and its recognised
  practitioners. A principle reaches code through these, never through a guess
  at how the language "probably" does it.
- **What to depend on, and how to use it:** choose great dependencies and read
  each at its pin for its own API and what it ships for testing. A dependency's
  internals show how its authors solved their problem; they are never evidence
  for a principle, and copying them is cargo cult.

**Method.**

1. **Source tiers, the higher settling a conflict within a question:** (1) the
   dependency at its pinned version, for how to use THAT dependency only, with
   its companion packages; (2) the language project's books and guidelines;
   (3) maintained guideline sets; (4) measured communities and literature, each
   counted only with its signal recorded — recognised practitioners in their
   own canon, citations with the paper not retracted, books by publisher and
   independent review, Hacker News points, forum likes, subreddit scores,
   lobste.rs, curated newsletters, RFC and conference acceptance; (5) published
   agent skills — leads; (6) unmeasured posts — leads.
2. **Hacker News has two roles:** a signal (Algolia, `numericFilters=points>100`),
   and the practitioners' review of every tier 2–5 source relied on — looked up
   by URL and title, its threads read, what was confirmed, disputed and pointed
   to recorded. A disputed point becomes a conflict row. A language question
   starts at the venues that language's community names, then general ones.
3. **Corroboration:** tier 1–2 alone; otherwise two independent tier 3–5
   sources, one with a tier 3–4 signal. One skill, one post, or recall is a
   hypothesis.
4. **Download counts judge a dependency, never a pattern.** A pattern is proven
   by its principle's sources and its implementation's sources; a popular
   package, or a dependency's internals, implementing a pattern is evidence only
   for adopting that package.
5. **A source that will not load is recovered, never dropped.** A denial is
   temporary; agents run on least privilege; absence from this agent's search
   is not absence — the organisation holds licences, connectors and assets no
   session sees. The ladder, in order: a copy already held; public recordings
   (Internet Archive, Common Crawl); the origin; a browser; a reader service;
   the organisation's connectors; the owner; purchase last, counted as a
   failure. A paper is fetched by its DOI. A parse finding nothing is this
   session's defect first. A rung this session cannot run is an open row on the
   ticket. Routes from this container: Reddit through the Pullpush archive or
   old-site RSS; Discourse forums through `/search.json?q=… order:likes`;
   repositories outside the session through the git proxy; lib.rs refuses.
6. **Licensed text supplied for reading stays in the scratchpad**; only claims
   in our words are committed. Nothing private to the organisation is written
   into a public repository.
7. **Keeping current:** a tabled dependency whose version moves in the lockfile
   is re-read; a guideline set when its changelog moves; each boundary slice
   opens with this search and extends the tables. `mise run research:crate
<crate> <alternative>…` prints what a dependency is judged on. Owed (AU33):
   a gate failing where an evidence table entry is behind the lockfile.
