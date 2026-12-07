//! Parität zwischen dem trainierten Value-Net (JSON) und der Rust-Inferenz.
use std::sync::{Arc, Mutex};

use handelsinseln::game::Game;
use handelsinseln::rng::Rng;
use handelsinseln::strategie::ZUSATZ;
use handelsinseln::value_net::{features, features_mit_strategie, Netz, BASIS};

const COLORS: [&str; 6] = ["rot", "blau", "orange", "weiss", "gruen", "violett"];

#[test]
fn merkmalszahl_bleibt_183() {
    let mut g = Game::new(Arc::new(Mutex::new(Rng::seeded(3))), "test", "Test");
    for i in 0..4 {
        g.join(&format!("P{i}"), COLORS[i], None, None).unwrap();
    }
    g.S.settings.planned_players = 4;
    g.regen();
    g.start(0).unwrap();
    g.wissen_vorbereiten();
    let v = g.view(Some(0));
    assert_eq!(features(&g, &v, 0).len(), BASIS);
    assert_eq!(BASIS, 183);
    assert_eq!(features_mit_strategie(&g, &v, 0).len(), BASIS + ZUSATZ);
}

fn pruefe_paritaet(text: &str, tol: f64) {
    let net = Netz::aus_json(text).expect("Modell muss gültig sein");
    let v: serde_json::Value = serde_json::from_str(text).unwrap();
    let probe = v.get("probe").expect("probe fehlt");
    let rows = probe["rows"].as_array().unwrap();
    let soll = probe["p"].as_array().unwrap();
    assert!(!rows.is_empty());
    for (row, want) in rows.iter().zip(soll) {
        let f: Vec<f64> = row.as_array().unwrap().iter().map(|x| x.as_f64().unwrap()).collect();
        let got = net.wert(&f);
        let want = want.as_f64().unwrap();
        assert!((got - want).abs() < tol, "Rust {got} != Python {want}");
    }
}

#[test]
fn paritaet_mit_probe() {
    pruefe_paritaet(include_str!("fixtures/value-net.json"), 1e-9);
}

/// Prüft ein echtes, frisch exportiertes Modell, wenn `VALUE_NET_JSON` gesetzt ist.
/// PyTorch rechnet in float32, Rust in float64; die Abweichung bleibt weit unter 1e-5.
#[test]
fn paritaet_mit_exportiertem_modell() {
    let Ok(pfad) = std::env::var("VALUE_NET_JSON") else {
        return;
    };
    let text = std::fs::read_to_string(pfad).expect("VALUE_NET_JSON lesbar");
    pruefe_paritaet(&text, 1e-5);
}

#[test]
fn falsche_merkmalszahl_wird_abgelehnt() {
    let text = include_str!("fixtures/value-net.json");
    let mut v: serde_json::Value = serde_json::from_str(text).unwrap();
    v["features"] = serde_json::json!(v["features"].as_u64().unwrap() + 1);
    assert!(Netz::aus_json(&v.to_string()).is_err());
}
