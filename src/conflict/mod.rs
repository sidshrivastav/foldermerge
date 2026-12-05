//! Per-file replacement decisions and an injectable terminal resolver.

mod resolver;

pub use resolver::{Conflict, Decision, resolve};
