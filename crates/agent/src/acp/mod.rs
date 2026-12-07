mod prompter;
mod server;
mod session;
mod wire;

pub use server::serve;

use crate::cli::{Args, Deps};
use notchling_engine::tools::acp::UntilPeerCloses;
use std::path::Path;

pub fn serve_stdio(args: &Args, deps: &mut Deps, location: Option<(&Path, &Path)>) -> i32 {
    serve(
        deps,
        args,
        location,
        UntilPeerCloses(std::io::stdin()),
        std::io::stdout(),
    )
}
