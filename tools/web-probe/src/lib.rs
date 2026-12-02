//! What the probe's binaries share. `slice-stats` writes what a streamed
//! chunk of the template's settlement costs to spawn, and `budgets` holds it
//! to its ceilings; both read and write it through [`chunk_work`].
//! `world-frames` counts the scatter a view draws through [`scatter_census`].
pub mod chunk_work;
pub mod scatter_census;
