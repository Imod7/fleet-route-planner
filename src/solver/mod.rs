//! Optimal route→vehicle assignment solvers.
//!
//! The problem (minimum total energy): assign each delivery route to a *distinct*
//! vehicle so `range(v) >= dist(r)` for every pair, minimizing the sum of
//! `energy(dist(r), v)`. We build an energy cost matrix `C[r][v]`, mark infeasible
//! cells with `BIG_M`, pad the short side to a square with zero-cost dummies, and
//! hand it to a matching solver. Surplus rows/columns and `BIG_M` cells are dropped
//! on read-back, leaving the real (route, vehicle) pairs in a shared `Assignment`.

pub mod hungarian;

/// Penalty far above any reachable route energy; marks an infeasible `(route,
/// vehicle)` cell so a matching solver avoids it and a dummy absorbs the slack.
/// Kept in `f64::MAX / 1024` so it stays finite under the O(n³) arithmetic.
pub const BIG_M: f64 = f64::MAX / 1024.0;
