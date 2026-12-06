#[cfg(feature = "manifold-rust")]
#[path = "boolean_rust.rs"]
mod backend;
#[cfg(not(feature = "manifold-rust"))]
#[path = "boolean_cpp.rs"]
mod backend;

pub use backend::*;
