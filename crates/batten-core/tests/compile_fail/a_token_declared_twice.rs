//! Two variants under one token: a refusal naming it could be either's.

batten_facts::token_enum! {
    #[derive(Clone, Copy)]
    pub enum Gate by as_str {
        First => "gate run twice",
        Second => "gate run twice",
    }
}

fn main() {}
