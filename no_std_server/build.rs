use anyhow::Result;
use vergen_gitcl::{Emitter, Gitcl, Rustc};

pub fn main() -> Result<()> {
    Emitter::default()
        .add_instructions(&Gitcl::all_git())?
        .add_instructions(&Rustc::all_rustc())?
        .emit()
}
