//! One case per policy row (CLOUD-2904).
//!
//! A case that looped over every committed policy row compiled every bundle
//! in one process and ran past nextest's ten-second kill. [`per_row!`] expands
//! to one `#[test]` per SLOT, each judging the row at its index alone, so
//! nextest runs them in parallel and each compiles only its own bundle. A slot
//! past the last row judges nothing; [`hold_slots`], called by each caller's
//! `every_row_has_a_slot`, keeps the row count within [`SLOTS`], so a row added
//! past it fails there rather than going unjudged.

use batten::config_model::{Rule, RuleKind};
use batten::loader::resolve::Resolved;
use batten::policy::Vocabulary;

/// How many slots [`per_row!`] expands to.
pub(crate) const SLOTS: usize = 160;

/// This repository's resolved config, and its root.
pub(crate) fn resolved() -> (std::path::PathBuf, Resolved) {
    crate::common::scratch_state_root();
    let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let resolved = batten::loader::resolve::resolve(
        &batten::loader::config::ParseCache::off(),
        &repo,
        &batten::loader::resolve::Overrides::default(),
    )
    .expect("this repository's config resolves");
    (repo, resolved)
}

/// The resolved config's vocabulary, as every repository load reads it.
pub(crate) fn vocabulary(resolved: &Resolved) -> Vocabulary<'_> {
    Vocabulary {
        patterns: &resolved.patterns,
        verdicts: &resolved.verdicts,
        words: (!resolved.vocabulary.is_empty()).then_some(&resolved.vocabulary),
        recorders: &resolved.recorders,
        registers: &resolved.registers,
        traversals: &resolved.traversals,
        records: &resolved.records,
    }
}

/// Every `kind = "policy"` row, in declaration order: what slot `n` judges.
pub(crate) fn rows(resolved: &Resolved) -> Vec<&Rule> {
    resolved
        .rules
        .iter()
        .filter(|rule| rule.kind == RuleKind::Policy)
        .collect()
}

/// Fail when `count` rows would leave some without a slot.
pub(crate) fn hold_slots(count: usize, what: &str) {
    assert!(
        count <= SLOTS,
        "{count} {what} outgrow the {SLOTS} slots `per_row!` expands to; raise `SLOTS` and \
         add the slots"
    );
}

/// One `#[test]` per slot, each calling `$body(index)`.
macro_rules! per_row {
    ($body:path) => {
        $crate::policy_rows::per_row!(@ $body;
            r000 0, r001 1, r002 2, r003 3, r004 4, r005 5, r006 6, r007 7,
            r008 8, r009 9, r010 10, r011 11, r012 12, r013 13, r014 14, r015 15,
            r016 16, r017 17, r018 18, r019 19, r020 20, r021 21, r022 22, r023 23,
            r024 24, r025 25, r026 26, r027 27, r028 28, r029 29, r030 30, r031 31,
            r032 32, r033 33, r034 34, r035 35, r036 36, r037 37, r038 38, r039 39,
            r040 40, r041 41, r042 42, r043 43, r044 44, r045 45, r046 46, r047 47,
            r048 48, r049 49, r050 50, r051 51, r052 52, r053 53, r054 54, r055 55,
            r056 56, r057 57, r058 58, r059 59, r060 60, r061 61, r062 62, r063 63,
            r064 64, r065 65, r066 66, r067 67, r068 68, r069 69, r070 70, r071 71,
            r072 72, r073 73, r074 74, r075 75, r076 76, r077 77, r078 78, r079 79,
            r080 80, r081 81, r082 82, r083 83, r084 84, r085 85, r086 86, r087 87,
            r088 88, r089 89, r090 90, r091 91, r092 92, r093 93, r094 94, r095 95,
            r096 96, r097 97, r098 98, r099 99, r100 100, r101 101, r102 102, r103 103,
            r104 104, r105 105, r106 106, r107 107, r108 108, r109 109, r110 110, r111 111,
            r112 112, r113 113, r114 114, r115 115, r116 116, r117 117, r118 118, r119 119,
            r120 120, r121 121, r122 122, r123 123, r124 124, r125 125, r126 126, r127 127,
            r128 128, r129 129, r130 130, r131 131, r132 132, r133 133, r134 134, r135 135,
            r136 136, r137 137, r138 138, r139 139, r140 140, r141 141, r142 142, r143 143,
            r144 144, r145 145, r146 146, r147 147, r148 148, r149 149, r150 150, r151 151,
            r152 152, r153 153, r154 154, r155 155, r156 156, r157 157, r158 158, r159 159,
        );
    };
    (@ $body:path; $($slot:ident $index:literal),* $(,)?) => {
        $(
            #[test]
            fn $slot() {
                $body($index);
            }
        )*
    };
}
pub(crate) use per_row;

/// [`per_row!`]'s slots, each `#[ignore]`d out of the suite and run by the
/// `tree-gates` step (CLOUD-2904): for a per-row body that reads the committed
/// config and so cannot meet the trophy's 10 ms.
macro_rules! per_row_ignored {
    ($body:path) => {
        $crate::policy_rows::per_row_ignored!(@ $body;
            r000 0, r001 1, r002 2, r003 3, r004 4, r005 5, r006 6, r007 7,
            r008 8, r009 9, r010 10, r011 11, r012 12, r013 13, r014 14, r015 15,
            r016 16, r017 17, r018 18, r019 19, r020 20, r021 21, r022 22, r023 23,
            r024 24, r025 25, r026 26, r027 27, r028 28, r029 29, r030 30, r031 31,
            r032 32, r033 33, r034 34, r035 35, r036 36, r037 37, r038 38, r039 39,
            r040 40, r041 41, r042 42, r043 43, r044 44, r045 45, r046 46, r047 47,
            r048 48, r049 49, r050 50, r051 51, r052 52, r053 53, r054 54, r055 55,
            r056 56, r057 57, r058 58, r059 59, r060 60, r061 61, r062 62, r063 63,
            r064 64, r065 65, r066 66, r067 67, r068 68, r069 69, r070 70, r071 71,
            r072 72, r073 73, r074 74, r075 75, r076 76, r077 77, r078 78, r079 79,
            r080 80, r081 81, r082 82, r083 83, r084 84, r085 85, r086 86, r087 87,
            r088 88, r089 89, r090 90, r091 91, r092 92, r093 93, r094 94, r095 95,
            r096 96, r097 97, r098 98, r099 99, r100 100, r101 101, r102 102, r103 103,
            r104 104, r105 105, r106 106, r107 107, r108 108, r109 109, r110 110, r111 111,
            r112 112, r113 113, r114 114, r115 115, r116 116, r117 117, r118 118, r119 119,
            r120 120, r121 121, r122 122, r123 123, r124 124, r125 125, r126 126, r127 127,
            r128 128, r129 129, r130 130, r131 131, r132 132, r133 133, r134 134, r135 135,
            r136 136, r137 137, r138 138, r139 139, r140 140, r141 141, r142 142, r143 143,
            r144 144, r145 145, r146 146, r147 147, r148 148, r149 149, r150 150, r151 151,
            r152 152, r153 153, r154 154, r155 155, r156 156, r157 157, r158 158, r159 159,
        );
    };
    (@ $body:path; $($slot:ident $index:literal),* $(,)?) => {
        $(
            #[test]
            #[ignore = "the committed config's half, run by the `tree-gates` step"]
            fn $slot() {
                $body($index);
            }
        )*
    };
}
pub(crate) use per_row_ignored;
