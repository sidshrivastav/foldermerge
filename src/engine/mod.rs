//! Read-only scanning and planning for trusted, quiescent directory trees.

mod comparator;
mod planner;
mod scanner;

pub use planner::plan_merge;
