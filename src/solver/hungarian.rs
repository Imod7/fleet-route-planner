//! Kuhn–Munkres (Hungarian) optimal assignment via the `munkres` crate.
//!
//! Energy cost matrix + Big-M penalty + zero-cost padding → square solve → read
//! the matching back into a `crate::Assignment`, dropping dummy and infeasible
//! (`BIG_M`) cells.

use munkres::{Position, WeightMatrix, solve_assignment};

use crate::solver::BIG_M;
use crate::{Assignment, Route, Vehicle, energy, route_distance, vehicle_range};

/// Side length of the square the solver needs: pad the shorter side out.
fn square_pad(rows: usize, cols: usize) -> usize {
    rows.max(cols)
}

/// Rectangular energy cost matrix `C[r][v]`: `energy(dist(r), v)` when the
/// vehicle's range covers the route, `BIG_M` otherwise.
pub fn cost_matrix(routes: &[Route], vehicles: &[Vehicle]) -> Vec<Vec<f64>> {
    routes
        .iter()
        .map(|route| {
            let d = route_distance(route);
            vehicles
                .iter()
                .map(|v| {
                    if vehicle_range(v) >= d {
                        energy(d, v)
                    } else {
                        BIG_M
                    }
                })
                .collect()
        })
        .collect()
}

/// Minimum-energy assignment by the Hungarian method, or a zero-pair assignment
/// when there is nothing to assign (no routes or no vehicles).
pub fn hungarian(routes: &[Route], vehicles: &[Vehicle]) -> Assignment {
    if routes.is_empty() || vehicles.is_empty() {
        return Assignment {
            pairs: Vec::new(),
            total_energy: 0.0,
            unused: vehicles.iter().map(|v| v.id.clone()).collect(),
        };
    }

    let n = square_pad(routes.len(), vehicles.len());
    let cost = cost_matrix(routes, vehicles);

    // Flatten the rectangular matrix into a row-major square buffer: real cells
    // keep their energy (or BIG_M), padding cells stay 0.0 so the solver parks
    // the surplus rows/columns there for free.
    let mut flat = vec![0.0_f64; n * n];
    for r in 0..routes.len() {
        for c in 0..vehicles.len() {
            flat[r * n + c] = cost[r][c];
        }
    }

    let mut weights = WeightMatrix::from_row_vec(n, flat);
    // A square, finite matrix is always solvable, so the only way this errs is a
    // bug in the build above.
    let matching = solve_assignment(&mut weights)
        .expect("cost matrix is square and finite, so it is solvable");

    let n_routes = routes.len();
    let mut used = vec![false; vehicles.len()];
    let mut pairs = Vec::new();
    let mut total_energy = 0.0;

    for &Position { row, column } in &matching {
        // Drop padding and infeasible cells: a real route parked on a dummy
        // column, or any cell that is not actually feasible, is not a real pair.
        if row >= n_routes || column >= vehicles.len() || cost[row][column] == BIG_M {
            continue;
        }
        let route = &routes[row];
        let vehicle = &vehicles[column];
        used[column] = true;
        let d = route_distance(route);
        let e = energy(d, vehicle);
        total_energy += e;
        pairs.push((route.route_id.clone(), vehicle.id.clone(), d, e));
    }

    let unused = vehicles
        .iter()
        .enumerate()
        .filter(|(i, _)| !used[*i])
        .map(|(_, v)| v.id.clone())
        .collect();

    Assignment {
        pairs,
        total_energy,
        unused,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{RoutesFile, Stop, VehiclesFile};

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

    #[test]
    fn hungarian_2x2_is_the_cleared_optimum() {
        // r1 = 100 km, r2 = 10 km.
        // v1: range 100 000 km, 1 kWh/100km → energy 100→1.0, 10→0.1
        // v2: range 10 km, 100 kWh/100km → covers r2 only; energy 10→10.0
        // The only feasible perfect matching is r1→v1, r2→v2 = 1.0 + 10.0 = 11.0.
        let routes = [make_route("r1", 100.0), make_route("r2", 10.0)];
        let vehicles = [
            make_vehicle("v1", 1000.0, 1.0),
            make_vehicle("v2", 10.0, 100.0),
        ];

        let a = hungarian(&routes, &vehicles);

        assert_eq!(a.pairs.len(), 2, "both routes must be served");
        assert!(
            a.total_energy - 11.0 < 1e-6 && a.total_energy - 11.0 > -1e-6,
            "total should be 11.0 kWh, got {}",
            a.total_energy
        );
        let got: Vec<(&str, &str)> = a
            .pairs
            .iter()
            .map(|(r, v, _, _)| (r.as_str(), v.as_str()))
            .collect();
        assert!(got.contains(&("r1", "v1")), "r1 must map to v1: {got:?}");
        assert!(got.contains(&("r2", "v2")), "r2 must map to v2: {got:?}");
        assert!(a.unused.is_empty());
    }

    #[test]
    fn hungarian_optimality_beats_greedy() {
        let (routes_path, vehicles_path) = fixture_paths();
        let routes =
            serde_json::from_str::<RoutesFile>(&std::fs::read_to_string(&routes_path).unwrap())
                .unwrap()
                .routes;
        let vehicles =
            serde_json::from_str::<VehiclesFile>(&std::fs::read_to_string(&vehicles_path).unwrap())
                .unwrap()
                .vehicles;

        let greedy = crate::greedy_first_fit(&routes, &vehicles);
        let optimal = hungarian(&routes, &vehicles);

        // Greedy is an upper bound: the optimum is no worse (tiny fp slack).
        assert!(
            optimal.total_energy <= greedy.total_energy + 1e-9,
            "optimal {} > greedy {}",
            optimal.total_energy,
            greedy.total_energy
        );
        assert!(optimal.total_energy >= 0.0, "energy is non-negative");

        // Every surviving pair must be real: feasible and not a BIG_M leak.
        for (_, vid, dist, e) in &optimal.pairs {
            let v = vehicles.iter().find(|v| &v.id == vid).unwrap();
            let label = v.id.clone();
            let is_feasible = vehicle_range(v) >= *dist;
            assert!(
                is_feasible,
                "pair {vid} on vehicle {label} infeasible (range < dist {dist})"
            );
            assert!(*e < BIG_M, "a BIG_M cell leaked into the pairs");
        }
    }

    #[test]
    fn hungarian_pads_and_drops_dummies() {
        let (routes_path, vehicles_path) = fixture_paths();
        let routes =
            serde_json::from_str::<RoutesFile>(&std::fs::read_to_string(&routes_path).unwrap())
                .unwrap()
                .routes;
        let vehicles =
            serde_json::from_str::<VehiclesFile>(&std::fs::read_to_string(&vehicles_path).unwrap())
                .unwrap()
                .vehicles;

        // 8 routes × 9 vehicles → 8 real pairs, 1 vehicle left unused, and no
        // dummy/BIG_M cell survives read-back.
        assert_eq!(routes.len(), 8);
        assert_eq!(vehicles.len(), 9);

        let a = hungarian(&routes, &vehicles);

        assert_eq!(a.pairs.len(), 8, "8 routes → 8 real pairs");
        assert_eq!(a.unused.len(), 1, "9 vehicles, 8 used → 1 unused");
        for (_, _, dist, e) in &a.pairs {
            assert!(*e < BIG_M, "a BIG_M cell survived read-back");
            assert!(*dist < BIG_M, "a padded/dummy dist survived read-back");
        }
    }

    fn fixture_paths() -> (String, String) {
        let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        (
            base.join("routes.json").to_string_lossy().into_owned(),
            base.join("vehicles.json").to_string_lossy().into_owned(),
        )
    }
}
