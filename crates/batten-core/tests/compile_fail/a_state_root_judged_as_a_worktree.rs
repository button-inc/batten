//! The owner checkout, handed over where the tree under test is wanted.

fn judged(_: &batten_core::git::WorktreeRoot) {}

fn main() {
    if let Ok(state) = batten_core::git::StateRoot::at(std::path::Path::new(".")) {
        judged(&state);
    }
}
