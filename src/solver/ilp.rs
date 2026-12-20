//! ILP assignment via `good_lp` (default Coin-OR CBC backend) — an *independent*
//! cross-check of the Hungarian optimum.
//!
//! Infeasible `(route, vehicle)` cells are forbidden ILP-natively: they get *no*
//! binary variable at all, instead of a `BIG_M` penalty. Because the assignment
//! matrix is totally-unimodular, its LP relaxation is integral, so this optimum
//! must agree with the Hungarian's within a tolerance.

use good_lp::{
    constraint, default_solver, variable, variables, Constraint, Expression, SolverModel, Solution, Variable,
};

use crate::solver::SolverError;
use crate::{energy, route_distance, vehicle_range, Assignment, Route, Vehicle};

/// Minimum-energy assignment by ILP. One binary variable `x[r][v]` per *feasible*
/// cell, `minimize Σ energy(r,v)·x[r,v]`, s.t. each route uses exactly one
/// vehicle and each vehicle at most one. Returns `SolverError::Infeasible` when a
/// route fits no vehicle.
pub fn ilp(routes: &[Route], vehicles: &[Vehicle]) -> Result<Assignment, SolverError> {
    if routes.is_empty() {
        return Ok(Assignment::default());
    }

    let dists: Vec<f64> = routes.iter().map(route_distance).collect();
    let ranges: Vec<f64> = vehicles.iter().map(vehicle_range).collect();

    // A route whose vehicles all fall short of its distance has no feasible cell,
    // so its "exactly one vehicle" constraint is void of variables — report it.
    for (r, route) in routes.iter().enumerate() {
        if !vehicles.iter().enumerate().any(|(v, _)| ranges[v] >= dists[r]) {
            return Err(SolverError::Infeasible(route.route_id.clone()));
        }
    }

    // One binary variable per *feasible* cell; infeasible cells keep `None`.
    let mut vars = variables!();
    let mut objective: Expression = 0.into();
    let mut xs: Vec<Vec<Option<Variable>>> = Vec::with_capacity(routes.len());
    for &d in &dists {
        let mut row: Vec<Option<Variable>> = Vec::with_capacity(vehicles.len());
        for (v, vehicle) in vehicles.iter().enumerate() {
            if ranges[v] >= d {
                let x = vars.add(variable().binary());
                objective += x * energy(d, vehicle);
                row.push(Some(x));
            } else {
                row.push(None);
            }
        }
        xs.push(row);
    }

    // "Exactly one vehicle per route" = Σ_v x[r,v] = 1, split as `>= 1` and
    // `<= 1`; "at most one route per vehicle" = Σ_r x[r,v] <= 1. Each feasible
    // cell contributes its variable; `None` cells are absent.
    let mut constraints: Vec<Constraint> =
        Vec::with_capacity(routes.len() + vehicles.len());
    for row in &xs {
        let row_sum: Expression = row.iter().copied().flatten().sum();
        constraints.push(constraint!(row_sum == 1.0));
    }
    for v in 0..vehicles.len() {
        let col_sum: Expression = xs.iter().filter_map(|row| row[v].as_ref().copied()).sum();
        constraints.push(constraint!(col_sum <= 1.0));
    }

    let solution = vars
        .minimise(objective)
        .using(default_solver)
        .with_all(constraints)
        .solve()
        .map_err(|e| SolverError::Unsolved(e.to_string()))?;

    // Read back the chosen cells: a binary variable solves to ~0 or ~1.
    let mut pairs = Vec::with_capacity(routes.len());
    let mut total_energy = 0.0_f64;
    let mut used = vec![false; vehicles.len()];
    for (r, row) in xs.iter().enumerate() {
        for (v, cell) in row.iter().copied().enumerate() {
            if let Some(x) = cell && solution.value(x) > 0.5 {
                let d = dists[r];
                let e = energy(d, &vehicles[v]);
                total_energy += e;
                used[v] = true;
                pairs.push((routes[r].route_id.clone(), vehicles[v].id.clone(), d, e));
            }
        }
    }

    // Each route's `= 1` constraint forces one pair; a shortfall means the model
    // came back infeasible/aborted beyond the up-front check.
    if pairs.len() != routes.len() {
        return Err(SolverError::Unsolved("incomplete optimal assignment".into()));
    }

    let unused = vehicles
        .iter()
        .enumerate()
        .filter(|(i, _)| !used[*i])
        .map(|(_, v)| v.id.clone())
        .collect();

    Ok(Assignment {
        pairs,
        total_energy,
        unused,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{RoutesFile, Stop, Vehicle, VehiclesFile};
    use crate::solver::hungarian::hungarian;

    fn make_route(id: &str, dist: f64) -> Route {
        Route {
            route_id: id.to_string(),
            stops: vec![Stop {
                stop_id: format!("{id}-s"),
                distance_km: dist,
            }],
        }
    }

    fn make_vehicle(id: &str, capacity_kwh: f64, kwh_per_100_km: f64) -> Vehicle {
        Vehicle {
            id: id.to_string(),
            capacity_kwh,
            kwh_per_100_km,
        }
    }

    fn load_fixture() -> (Vec<Route>, Vec<Vehicle>) {
        let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let routes =
            serde_json::from_str::<RoutesFile>(&std::fs::read_to_string(base.join("routes.json")).unwrap())
                .unwrap()
                .routes;
        let vehicles =
            serde_json::from_str::<VehiclesFile>(&std::fs::read_to_string(base.join("vehicles.json")).unwrap())
                .unwrap()
                .vehicles;
        (routes, vehicles)
    }

    #[test]
    fn ilp_matches_hungarian_on_fixture() {
        let (routes, vehicles) = load_fixture();
        let ilp = ilp(&routes, &vehicles).expect("the fixture is feasible");
        let hung = hungarian(&routes, &vehicles);
        assert!(
            (ilp.total_energy - hung.total_energy).abs() < 1e-6,
            "ilp {} vs hungarian {}",
            ilp.total_energy,
            hung.total_energy
        );
    }

    #[test]
    fn ilp_reports_infeasible() {
        // A 100 km route, a 0.01 km-range vehicle (capacity 0.1, 1000 kWh/100km):
        // no feasible cell — the "one vehicle per route" constraint is void.
        let routes = [make_route("r-uncovered", 100.0)];
        let vehicles = [make_vehicle("v-tiny", 0.1, 1000.0)];
        let err = ilp(&routes, &vehicles).unwrap_err();
        assert!(
            matches!(err, SolverError::Infeasible(ref s) if s.as_str() == "r-uncovered"),
            "expected Infeasible(r-uncovered), got {err:?}"
        );
    }

    #[test]
    fn ilp_matches_hungarian_random() {
        use rand::{rngs::StdRng, RngExt, SeedableRng};
        let mut rng = StdRng::seed_from_u64(0xC0FFEE_u64);
        for _ in 0..12 {
            let n_routes = 2 + rng.random_range(1..6_u32);
            let n_small = rng.random_range(0..4_u32);
            let routes: Vec<_> = (0..n_routes)
                .map(|i| make_route(&format!("r{i}"), 10.0 + rng.random_range(0.0_f64..1.0_f64) * 200.0))
                .collect();
            // `n_small` small vehicles (some too small to cover long routes) plus
            // `n_routes` oversized vehicles, so every route is always coverable and
            // the model stays feasible — but the small ones exercise the infeasible
            // cell / unused-vehicle paths.
            let mut vehicles: Vec<_> = (0..n_small)
                .map(|i| {
                    make_vehicle(
                        &format!("v{i}"),
                        1.0 + rng.random_range(0.0_f64..1.0_f64) * 30.0,
                        1.0 + rng.random_range(0.0_f64..1.0_f64) * 12.0,
                    )
                })
                .collect();
            for i in 0..n_routes {
                vehicles.push(make_vehicle(&format!("big{i}"), 10_000.0, 1.0));
            }
            let a = ilp(&routes, &vehicles).expect("random instance is feasible");
            let h = hungarian(&routes, &vehicles);
            assert!(
                (a.total_energy - h.total_energy).abs() < 1e-6,
                "n_routes={n_routes} vehicles={} : ilp {} vs hungarian {}",
                vehicles.len(),
                a.total_energy,
                h.total_energy
            );
        }
    }
}
