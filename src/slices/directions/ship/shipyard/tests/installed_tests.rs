use super::*;

fn joint(parent: &str, gap: f64) -> Joint {
    Joint {
        id: 10,
        parent: parent.into(),
        entry: "10.0".into(),
        gap,
        w: None,
        d: None,
        station: None,
        closed: Vec::new(),
        connections: Vec::new(),
    }
}

#[test]
fn an_empty_yard_does_not_issue_the_demonstration_ship() {
    assert_eq!(installed(&[]).unwrap(), json!({"rooms":[], "links":[]}));
}

#[test]
fn a_zero_gap_includes_the_sleeves_and_a_full_gap_adds_five_metres() {
    for gap in [0., 5.] {
        let plan = installed(&[joint("1.0", gap)]).unwrap();
        let room = &plan["rooms"][0];
        let link = &plan["links"][0];
        assert_eq!(room["id"], 10);
        assert_eq!(link["a"], 1);
        assert_eq!(link["b"], 10);
        assert!((link["start"][0].as_f64().unwrap() + 1.8155).abs() < 1e-5);
        assert!((link["end"][0].as_f64().unwrap() + 2.5355 + gap).abs() < 1e-5);
    }
}

#[test]
fn unknown_sockets_and_absent_parents_do_not_create_passages() {
    assert!(installed(&[joint("1.99", 1.)]).is_err());
    assert!(installed(&[joint("10.0", 0.)]).is_err());
    assert!(installed(&[joint("1.1", 1.)]).is_ok());
}

#[test]
fn every_saved_yard_graph_keeps_its_doors_and_installed_rooms() {
    let fixture: Vec<Value> = serde_json::from_str(include_str!("../contract/fits.json")).unwrap();
    for row in fixture {
        let joints: Vec<Joint> = serde_json::from_value(row["joints"].clone()).unwrap();
        let all = installed(&joints).unwrap();
        let rooms = all["rooms"].as_array().unwrap();
        let links = all["links"].as_array().unwrap();
        assert_eq!(rooms.len(), joints.len());
        assert_eq!(
            links.len(),
            joints
                .iter()
                .map(|j| j.connections.len() + 1)
                .sum::<usize>()
        );
        for i in 1..joints.len() {
            let prefix = installed(&joints[..i]).unwrap();
            assert_eq!(&rooms[..i], prefix["rooms"].as_array().unwrap());
            assert!(links.starts_with(prefix["links"].as_array().unwrap()));
        }
    }
}

#[test]
fn two_hatches_on_the_same_wall_keep_the_cabin_clear() {
    let steps: Vec<Joint> = serde_json::from_value(json!([
        {"id":26,"parent":"1.0","entry":"26.31","gap":0},
        {"id":6,"parent":"1.1","entry":"6.29","gap":0},
        {"id":2,"parent":"26.32","entry":"2.11","gap":0}
    ]))
    .unwrap();
    let before = installed(&steps[..2]).unwrap();
    let after = installed(&steps).unwrap();
    assert_eq!(after["rooms"][0], before["rooms"][0]);
    let extra = &after["rooms"][2];
    assert!(extra["y"].as_f64().unwrap() - extra["d"].as_f64().unwrap() / 2. >= 0.0299);
}
