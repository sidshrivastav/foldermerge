//! Scanning, planning, and additions for trusted, quiescent directory trees.

mod comparator;
mod executor;
mod planner;
mod scanner;
mod worker_pool;

pub use executor::{merge_additions, merge_with_conflicts, merge_with_threads};
pub use planner::{plan_merge, plan_with_threads};
