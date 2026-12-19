use clap::Parser;
use rand::RngExt;
use std::fs::File;
use std::io::Write;

use fleet_route_planner::{Route, RoutesFile, Stop, Vehicle, VehiclesFile};

#[derive(Parser)]
pub struct Args {
    #[arg(short = 'r', default_value_t = 50_000)]
    n_routes: u32,

    #[arg(short = 'v', default_value_t = 200)]
    n_vehicles: u32,

    #[arg(short = 'o', default_value = "routes_big.json")]
    routes_file: String,

    #[arg(short = 'f', default_value = "vehicles_big.json")]
    vehicles_file: String,
}

// ------- id scheme ---------------------------------------

/// The disjoint route/vehicle id scheme: routes get an `r-` namespace, vehicles a
/// `v-` namespace, both zero-padded to 5 digits so the two can never be confused
/// and each set sorts lexicographically the same as numerically.
fn gen_ids(n_routes: u32, n_vehicles: u32) -> (Vec<String>, Vec<String>) {
    let route_ids = (1..=n_routes).map(|i| format!("r-{:05}", i)).collect();
    let vehicle_ids = (1..=n_vehicles).map(|i| format!("v-{:05}", i)).collect();
    (route_ids, vehicle_ids)
}

// ------- main --------------------------------------------

fn main() {
    let args = Args::parse();
    let mut rng = rand::rng();

    let (route_ids, vehicle_ids) = gen_ids(args.n_routes, args.n_vehicles);

    // ------- generate routes -----------------------------
    let routes: Vec<Route> = route_ids
        .into_iter()
        .enumerate()
        .map(|(i, route_id)| {
            // random 3–10 stops per route
            let n_stops = rng.random_range(3..=10) as u32;
            let stops: Vec<Stop> = (0..n_stops)
                .map(|j| Stop {
                    stop_id: format!("s{:02}{:02}", i + 1, j + 1),
                    distance_km: (rng.random_range(0.5_f64..=8.0) * 10.0).round() / 10.0,
                })
                .collect();

            Route { route_id, stops }
        })
        .collect();

    // ------- generate vehicles ---------------------------
    let vehicles: Vec<Vehicle> = vehicle_ids
        .into_iter()
        .map(|id| Vehicle {
            id,
            capacity_kwh: rng.random_range(50.0_f64..=150.0),
            kwh_per_100_km: rng.random_range(12.0_f64..=22.0_f64),
        })
        .collect();

    // ------- write files ---------------------------------
    let routes_data = serde_json::to_vec_pretty(&RoutesFile { routes }).unwrap();
    let vehicles_data = serde_json::to_vec_pretty(&VehiclesFile { vehicles }).unwrap();

    File::create(&args.routes_file)
        .unwrap()
        .write_all(&routes_data)
        .unwrap();
    File::create(&args.vehicles_file)
        .unwrap()
        .write_all(&vehicles_data)
        .unwrap();

    eprintln!("wrote {} routes   → {}", args.n_routes, args.routes_file);
    eprintln!(
        "wrote {} vehicles → {}",
        args.n_vehicles, args.vehicles_file
    );
}

// ------- Tests -------------------------------------------

#[cfg(test)]
mod tests {
    use super::gen_ids;

    /// The numeric index trailing the `p-NNNNN` prefix of an id.
    fn numeric_index(id: &str) -> u64 {
        id.split('-').nth(1).unwrap().parse().unwrap()
    }

    #[test]
    fn gen_ids_are_disjoint_and_ordered() {
        let (route_ids, vehicle_ids) = gen_ids(200, 200);
        assert_eq!(route_ids.len(), 200);
        assert_eq!(vehicle_ids.len(), 200);

        // disjoint namespaces: routes get 'r-', vehicles get 'v-'
        assert!(route_ids.iter().all(|id| id.starts_with("r-")));
        assert!(vehicle_ids.iter().all(|id| id.starts_with("v-")));

        // lexicographic order == numeric order (the property {:02}/{:03} break past 99)
        let mut by_lex = route_ids.clone();
        by_lex.sort();
        let mut by_num = route_ids.clone();
        by_num.sort_by_key(|id| numeric_index(id));
        assert_eq!(
            by_lex, by_num,
            "route ids must sort lexicographically the same as numerically"
        );
    }
}
