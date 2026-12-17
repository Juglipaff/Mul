mod common;
use ethabi::{Token, encode};
use sha3::{Digest, Keccak256};

#[allow(dead_code)]
#[path = "m12/chain.rs"]
mod chain;
#[path = "codegen/runtime.rs"]
mod runtime;

mod m19_benchmark {
    include!("../benches/m13/main.rs");

    pub(super) fn run() { main(); }

    mod measurements {
        include!("m19/measurements.rs");
    }

    mod reports {
        include!("m19/reports.rs");
    }
}

#[path = "m19/dependencies.rs"]
mod m19_dependencies;
#[path = "m19/backends.rs"]
mod m19_backends;
