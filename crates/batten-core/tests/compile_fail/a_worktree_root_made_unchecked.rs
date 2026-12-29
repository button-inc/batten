//! A path nothing resolved, claimed as the working tree a run judges.

fn main() {
    let _ = batten_core::git::WorktreeRoot(std::path::PathBuf::from("/anywhere"));
}
