use super::*;

fn extend(ship: &Value, id: u8, depth: f64, port: bool) -> Value {
    let mut request = ship.clone();
    let parent = if !port {
        "30.s".into()
    } else if id == 2 {
        "29.p".into()
    } else {
        format!("{}.1", id - 1)
    };
    let inlet = if port { 3 } else { 1 };
    let mut joint =
        json!({"id":id,"parent":parent,"entry":format!("{id}.{inlet}"),"gap":0,"w":6,"d":depth});
    if id == 2 || !port {
        joint["station"] = json!(49.51);
    }
    request["job"] = json!({"id":id,"duration":RULES.duration,"elapsed":0,"joint":joint});
    request
}

#[test]
fn long_branches_obey_the_combined_walkable_span_before_charging() {
    let mut ship = json!({"ids":[1],"joints":[]});
    // The eighth extension already reaches beyond 500 m on one side. All thirteen fit.
    for id in 2..=14 {
        let request = extend(&ship, id, 70., true);
        let paid = save_for(&captain(), &ship, request, true).unwrap();
        assert!(paid.cost > 0);
        let built = advance(&paid.value, whole()).unwrap();
        ship = save_for(&clock(), &paid.value, built, true).unwrap().value;
    }
    assert_eq!(ship["ids"].as_array().unwrap().len(), 14);
    // The floors span 953.03 m including the far path. Its outer edge limits another port extension.
    // A starboard order instead has to count the existing port rooms all the way out to the last wall.
    for (port, limit) in [(true, 46.25), (false, 45.78)] {
        for depth in [limit, limit + 0.00004] {
            let request = extend(&ship, 15, depth, port);
            let paid = save_for(&captain(), &ship, request, true).unwrap();
            assert!(paid.cost > 0);
        }
        for depth in [limit + 0.00006, limit + 0.0001, 70.] {
            let request = extend(&ship, 15, depth, port);
            assert!(
                save_for(&captain(), &ship, request, true).is_err(),
                "port={port} d={depth}"
            );
        }
    }
    assert!(ship.get("job").is_none());
}
