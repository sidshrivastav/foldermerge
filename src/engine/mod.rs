//! Scanning, planning, and additions for trusted, quiescent directory trees.

mod comparator;
mod executor;
mod planner;
mod scanner;

pub use executor::{merge_additions, merge_with_conflicts};
pub use planner::plan_merge;
