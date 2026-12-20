use std::cmp::Ordering;
use std::collections::HashSet;

use serde::{Deserialize, Serialize};

pub mod solver;

// ------- Data Structures ---------------------------------

#[derive(Serialize, Deserialize, Debug)]
pub struct Stop {
    pub stop_id: String,
    pub distance_km: f64,
}

#[derive(Serialize, Deserialize, Debug)]
pub struct Route {
    pub route_id: String,
    pub stops: Vec<Stop>,
}

#[derive(Serialize, Deserialize)]
pub struct RoutesFile {
    pub routes: Vec<Route>,
}

#[derive(Serialize, Deserialize, Debug)]
pub struct Vehicle {
    pub id: String,
    pub capacity_kwh: f64,
    pub kwh_per_100_km: f64,
}

#[derive(Serialize, Deserialize)]
pub struct VehiclesFile {
    pub vehicles: Vec<Vehicle>,
}

/// Outcome of an assignment: the (route, vehicle) pairs, their total energy,
/// and the set of vehicles that went unused.
#[derive(Clone, Debug, Default)]
pub struct Assignment {
    /// (route_id, vehicle_id, distance_km, energy_kwh), in the solver's order.
    pub pairs: Vec<(String, String, f64, f64)>,
    /// Sum of the energy of all assigned pairs.
    pub total_energy: f64,
    /// Ids of vehicles that were not assigned to any route.
    pub unused: Vec<String>,
}

// ------- Helpers -----------------------------------------

pub fn route_distance(route: &Route) -> f64 {
    route.stops.iter().map(|s| s.distance_km).sum()
}

/// Maximum km the vehicle can travel on a full charge.
pub fn vehicle_range(v: &Vehicle) -> f64 {
    v.capacity_kwh * 100.0 / v.kwh_per_100_km
}

/// Energy (kWh) to complete a route of `dist` km with vehicle `v`.
pub fn energy(dist: f64, v: &Vehicle) -> f64 {
    dist * v.kwh_per_100_km / 100.0
}

/// The least efficient vehicle (highest `kwh_per_100_km`), or an error on an empty fleet.
pub fn least_efficient(vehicles: &[Vehicle]) -> Result<&Vehicle, anyhow::Error> {
    vehicles
        .iter()
        .max_by(|a, b| {
            a.kwh_per_100_km
                .partial_cmp(&b.kwh_per_100_km)
                .unwrap_or(Ordering::Equal)
        })
        .ok_or_else(|| anyhow::anyhow!("no vehicles to evaluate"))
}

pub fn greedy_first_fit(routes: &[Route], vehicles: &[Vehicle]) -> Assignment {
    // routes: longest first (distance cached — route_distance is pure)
    let mut routes_sorted: Vec<(&Route, f64)> =
        routes.iter().map(|r| (r, route_distance(r))).collect();
    routes_sorted.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(Ordering::Equal));

    // vehicles: most efficient first (range cached for the fit test)
    let mut vehicles_sorted: Vec<(&Vehicle, f64)> =
        vehicles.iter().map(|v| (v, vehicle_range(v))).collect();
    vehicles_sorted.sort_by(|a, b| {
        a.0.kwh_per_100_km
            .partial_cmp(&b.0.kwh_per_100_km)
            .unwrap_or(Ordering::Equal)
    });

    let mut used: HashSet<&str> = HashSet::with_capacity(vehicles.len());
    let mut pairs: Vec<(String, String, f64, f64)> =
        Vec::with_capacity(routes_sorted.len().min(vehicles_sorted.len()));
    let mut total_energy: f64 = 0.0;

    for &(route, d) in &routes_sorted {
        for &(v, v_range) in &vehicles_sorted {
            if used.contains(v.id.as_str()) {
                continue;
            }
            if v_range >= d {
                used.insert(v.id.as_str());
                let e = energy(d, v);
                total_energy += e;
                pairs.push((route.route_id.clone(), v.id.clone(), d, e));
                break;
            }
        }
    }

    let unused: Vec<String> = vehicles_sorted
        .into_iter()
        .filter_map(|(v, _)| {
            if used.contains(v.id.as_str()) {
                None
            } else {
                Some(v.id.clone())
            }
        })
        .collect();

    Assignment {
        pairs,
        total_energy,
        unused,
    }
}

// ------- Printing Helpers --------------------------------

pub fn print_worst_case(vehicle: &Vehicle, total_distance: f64, worst_case: f64) {
    println!("=== Worst case ===");
    println!(
        "Least efficient vehicle : {} ({} kWh/100km)",
        vehicle.id, vehicle.kwh_per_100_km
    );
    println!("Total distance          : {:.1} km", total_distance);
    println!("Worst-case energy       : {:.3} kWh\n", worst_case);
}

pub fn print_optimal_assignment(a: &Assignment) {
    println!("=== Optimal assignment ===");
    println!(
        "{:<12} {:<8} {:>10} {:>13}",
        "Route", "Vehicle", "Dist (km)", "Energy (kWh)"
    );
    println!("{}", "-".repeat(45));
    for (rid, vid, dist, e) in &a.pairs {
        println!("{:<12} {:<8} {:>10.1} {:>13.3}", rid, vid, dist, e);
    }

    if !a.unused.is_empty() {
        println!("\nUnused vehicles       : {}", a.unused.join(", "));
    }
    println!("\nOptimal total energy  : {:.3} kWh\n", a.total_energy);
}

pub fn print_comparison(worst_case: f64, total_optimal: f64) {
    let savings = worst_case - total_optimal;
    let pct = savings / worst_case * 100.0;

    println!("=== Comparison ===");
    println!("Worst case : {:.3} kWh", worst_case);
    println!("Optimal : {:.3} kWh", total_optimal);
    println!("Energy saved : {:.3} kWh  ({:.1} %)", savings, pct);
}

// ------- Tests -------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture_paths() -> (String, String) {
        let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        (
            base.join("routes.json").to_string_lossy().into_owned(),
            base.join("vehicles.json").to_string_lossy().into_owned(),
        )
    }

    fn run_on_fixture() -> Assignment {
        let (routes_path, vehicles_path) = fixture_paths();
        let routes: RoutesFile =
            serde_json::from_str(&std::fs::read_to_string(&routes_path).unwrap()).unwrap();
        let vehicles: VehiclesFile =
            serde_json::from_str(&std::fs::read_to_string(&vehicles_path).unwrap()).unwrap();
        greedy_first_fit(&routes.routes, &vehicles.vehicles)
    }

    #[test]
    fn route_distance_sums_the_stops() {
        let route = Route {
            route_id: "rT".to_string(),
            stops: vec![
                Stop {
                    stop_id: "a".to_string(),
                    distance_km: 1.8,
                },
                Stop {
                    stop_id: "b".to_string(),
                    distance_km: 5.3,
                },
                Stop {
                    stop_id: "c".to_string(),
                    distance_km: 3.1,
                },
                Stop {
                    stop_id: "d".to_string(),
                    distance_km: 2.6,
                },
                Stop {
                    stop_id: "e".to_string(),
                    distance_km: 0.7,
                },
            ],
        };
        // 1.8 + 5.3 + 3.1 + 2.6 + 0.7 == 13.5
        assert!((route_distance(&route) - 13.5).abs() < 1e-6);
    }

    #[test]
    fn vehicle_range_is_capacity_over_consumption() {
        let v = Vehicle {
            id: "vT".to_string(),
            capacity_kwh: 15.0,
            kwh_per_100_km: 12.0,
        };
        // 15.0 * 100.0 / 12.0 == 125.0
        assert!((vehicle_range(&v) - 125.0).abs() < 1e-6);
    }

    #[test]
    fn energy_is_distance_times_consumption_over_100() {
        let v = Vehicle {
            id: "vT".to_string(),
            capacity_kwh: 50.0,
            kwh_per_100_km: 12.0,
        };
        // 100.0 * 12.0 / 100.0 == 12.0
        assert!((energy(100.0, &v) - 12.0).abs() < 1e-6);
    }

    #[test]
    fn greedy_on_fixture_matches_golden() {
        let assignment = run_on_fixture();
        assert!(
            (assignment.total_energy - 42.332).abs() < 1e-6,
            "greedy total on the fixture drifted from the pinned golden 42.332 kWh: got {}",
            assignment.total_energy
        );
    }

    #[test]
    fn greedy_leaves_the_short_vehicle_unused() {
        let assignment = run_on_fixture();
        // v-00003 (2 kWh, range ~11 km) covers no route, so it stays unused
        assert!(
            assignment.unused.iter().any(|id| id == "v-00003"),
            "the 2 kWh vehicle should be unused, got unused = {:?}",
            assignment.unused
        );
    }

    #[test]
    fn empty_fleet_is_a_clean_error() {
        let err = least_efficient(&[]);
        assert!(
            err.is_err(),
            "an empty fleet should return a clean error, not panic"
        );
        assert!(
            err.unwrap_err()
                .to_string()
                .contains("no vehicles to evaluate")
        );
    }
}
