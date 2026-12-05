//! Runs bounded read-only file jobs and returns results in discovery order.

use std::{collections::VecDeque, io};

use rayon::{ThreadPool, ThreadPoolBuilder, prelude::*};

use crate::{
    constants::{COMPARISON_JOBS_PER_WORKER, MAX_WORKER_THREADS, SEQUENTIAL_THREADS},
    error::PlanError,
};

use super::comparator::Comparator;

/// Reuses comparison buffers for inline work and optional parallel batches.
pub(super) struct WorkerPool {
    /// The baseline comparison state, also used when replaying invalidated work.
    inline: Comparator,
    /// A private Rayon pool created only for explicit parallel runs.
    parallel: Option<ParallelPool>,
}

/// Holds one reusable comparator for each independently scheduled batch partition.
struct ParallelPool {
    /// Limits simultaneous comparison jobs to the requested number of workers.
    threads: ThreadPool,
    /// Each active partition exclusively borrows one comparator without locking.
    buffers: Vec<Comparator>,
}

impl WorkerPool {
    /// Validates a requested worker count and creates a pool if more than one is requested.
    ///
    /// Invalid counts and thread-creation failures are reported before traversal.
    pub(super) fn new(threads: u16) -> Result<Self, PlanError> {
        if !(SEQUENTIAL_THREADS..=MAX_WORKER_THREADS).contains(&threads) {
            return Err(PlanError::Workers(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "thread count must be between {SEQUENTIAL_THREADS} and {MAX_WORKER_THREADS}"
                ),
            )));
        }
        let parallel = if threads == SEQUENTIAL_THREADS {
            None
        } else {
            let count = usize::from(threads);
            let threads = ThreadPoolBuilder::new()
                .num_threads(count)
                .build()
                .map_err(|error| PlanError::Workers(io::Error::other(error)))?;
            let buffers = (0..count).map(|_| Comparator::default()).collect();
            Some(ParallelPool { threads, buffers })
        };
        Ok(Self {
            inline: Comparator::default(),
            parallel,
        })
    }

    /// Returns the maximum input and result records held by a parallel batch.
    ///
    /// Zero selects the unbuffered baseline.
    pub(super) fn window_size(&self) -> usize {
        self.parallel
            .as_ref()
            .map_or(0, |pool| pool.buffers.len() * COMPARISON_JOBS_PER_WORKER)
    }

    /// Borrows the coordinator's reusable comparator for baseline or replay reads.
    pub(super) fn inline(&mut self) -> &mut Comparator {
        &mut self.inline
    }

    /// Completes a bounded, nonempty batch and pairs results with input order.
    ///
    /// The caller supplies at most `window_size()` jobs and invokes this only
    /// in parallel mode. Jobs must be read-only. All work is joined before
    /// returning, so a later prompt cannot hold up workers or a result queue.
    pub(super) fn run_window<T: Send, R: Send>(
        &mut self,
        jobs: Vec<T>,
        read: impl Fn(&mut Comparator, &T) -> R + Sync,
    ) -> VecDeque<(T, R)> {
        assert!(!jobs.is_empty() && jobs.len() <= self.window_size());
        let pool = self
            .parallel
            .as_mut()
            .expect("a nonempty window requires parallel mode");
        let jobs_per_partition = jobs.len().div_ceil(pool.buffers.len());
        let mut slots: Vec<_> = jobs.into_iter().map(|job| (job, None)).collect();

        // Indexed partitions write into disjoint slots. Neither scheduling order
        // nor work stealing changes the order in which the coordinator reads them.
        pool.threads.install(|| {
            pool.buffers
                .par_iter_mut()
                .zip(slots.par_chunks_mut(jobs_per_partition))
                .for_each(|(buffer, partition)| {
                    for (job, result) in partition {
                        *result = Some(read(buffer, job));
                    }
                });
        });
        slots
            .into_iter()
            .map(|(job, result)| (job, result.expect("worker completed the result slot")))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    //! Checks configured batch limits and ordered assembly in the private pool.

    use super::*;

    /// Runs a full comparison window and checks that results keep input order.
    #[test]
    fn window_uses_the_requested_pool_and_delivers_in_order() {
        let threads = 8;
        let mut pool = WorkerPool::new(threads).unwrap();
        assert_eq!(
            pool.window_size(),
            usize::from(threads) * COMPARISON_JOBS_PER_WORKER
        );
        let jobs: Vec<_> = (0..pool.window_size()).rev().collect();
        let results = pool.run_window(jobs.clone(), |_, job| {
            assert_eq!(rayon::current_num_threads(), usize::from(threads));
            job * job
        });
        assert!(
            results
                .into_iter()
                .eq(jobs.into_iter().map(|job| (job, job * job)))
        );
    }
}
