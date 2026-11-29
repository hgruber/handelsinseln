//! Bot-Arena: Partien nur mit Bots, ohne Server, zum Messen der Spielstärke.
//!
//! Aufruf: `arena [--partien N] [--seed S] [--spieler a,b,c] [--regeln JSON]`
//! Spielertypen: `baumeister`, `haendler`, `ritter` (Strategie-Bots), `test` (einfacher Testspieler aus bot.rs)
//! und `auto` (Auto-Modus wie bei Abwesenden: nur Pflichten). `typ/stufe` setzt die Bot-Stärke
//! (leicht, mittel, stark) nur für diesen Platz, z. B. `ritter/leicht`; sonst gilt `botLevel` aus `--regeln`.
//! Die Sitzreihenfolge rotiert von Partie zu Partie, damit kein Typ dauerhaft beginnt.
//! `--regeln` ist ein Einstellungs-Patch wie in der Lobby, z. B. '{"variant":"nebel"}'.
#![allow(non_snake_case)]

use std::sync::{Arc, Mutex};

use handelsinseln::bot::bot_act;
use handelsinseln::botplay::bot_play;
use handelsinseln::game::Game;
use handelsinseln::rng::Rng;
use indexmap::IndexMap;
use serde_json::Value;

const COLORS: [&str; 6] = ["rot", "blau", "orange", "weiss", "gruen", "violett"];
const MAX_AKTIONEN: u32 = 30_000;
const TAKT_MS: i64 = 800;

#[derive(Default)]
struct Wertung {
    partien: u32,
    siege: u32,
    punkte: u64,
}

struct Ergebnis {
    sieger: Option<usize>,
    punkte: Vec<i64>,
    zuege: u64,
}

/// Spielertyp `typ[/stufe]`: Strategie-Bot, `test` (Testspieler) oder `auto` (Auto-Modus).
struct Typ {
    base: String,
    stufe: Option<String>,
}

fn typ(k: &str) -> Typ {
    let mut it = k.splitn(2, '/');
    Typ { base: it.next().unwrap_or("").to_string(), stufe: it.next().map(|x| x.to_string()) }
}

fn partie(kinds: &[String], seed: u32, regeln: &Value) -> Result<Ergebnis, String> {
    let rnd = Arc::new(Mutex::new(Rng::seeded(seed)));
    let mut g = Game::new(rnd.clone(), "arena", "Arena");
    g.join("Arena", COLORS[0], None, None).map_err(|e| e.0)?;
    for i in 1..kinds.len() {
        let p = g.new_player(&format!("Bot{i}"), COLORS[i], "biber", None);
        g.S.players.push(p);
    }
    let typen: Vec<Typ> = kinds.iter().map(|k| typ(k)).collect();
    for (i, t) in typen.iter().enumerate() {
        let p = &mut g.S.players[i];
        p.name = format!("P{i}");
        match t.base.as_str() {
            "auto" => p.auto = true,
            "test" => p.bot = None,
            b => p.bot = Some(b.to_string()),
        }
    }
    g.S.settings.planned_players = kinds.len() as u32;
    g.regen();
    if regeln.as_object().map(|o| !o.is_empty()).unwrap_or(false) {
        g.set_settings(0, regeln).map_err(|e| e.0)?;
    }
    let stufe = g.S.settings.bot_level.clone();
    g.start(0).map_err(|e| e.0)?;

    let mut now: i64 = 1_000_000;
    let mut aktionen = 0u32;
    let mut leer = 0u32;
    while g.S.phase != "ended" {
        let mut changed = false;
        for (pid, t) in typen.iter().enumerate() {
            if g.S.phase == "ended" {
                break;
            }
            // Auto-Modus: der Server erledigt die Pflichten selbst (wie bei Abwesenden).
            let r = match t.base.as_str() {
                "auto" => Ok(false),
                "test" => bot_act(&mut g, pid, &rnd, false),
                _ => {
                    g.S.settings.bot_level = t.stufe.clone().unwrap_or_else(|| stufe.clone());
                    let r = bot_play(&mut g, pid, None, &rnd, now);
                    g.S.settings.bot_level = stufe.clone();
                    match r {
                        Err(_) => bot_act(&mut g, pid, &rnd, true),
                        ok => ok,
                    }
                }
            };
            if let Ok(true) = r {
                changed = true;
                aktionen += 1;
            }
        }
        now += TAKT_MS;
        if changed {
            leer = 0;
        } else {
            leer += 1;
            if leer > 200 {
                return Err(format!("Stillstand in Schritt {:?}", g.S.phase));
            }
        }
        if aktionen > MAX_AKTIONEN {
            return Err("zu viele Aktionen".into());
        }
    }
    Ok(Ergebnis {
        sieger: g.S.winner,
        punkte: (0..kinds.len()).map(|p| g.vp(p)).collect(),
        zuege: g.S.turn_no,
    })
}

fn main() {
    let mut partien = 300u32;
    let mut seed = 1u32;
    let mut spieler = "baumeister,haendler,ritter".to_string();
    let mut regeln = Value::Object(Default::default());
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    let wert = |i: usize| -> String {
        args.get(i + 1).cloned().unwrap_or_else(|| {
            eprintln!("Wert fehlt nach {}", args[i]);
            std::process::exit(2)
        })
    };
    while i < args.len() {
        match args[i].as_str() {
            "--partien" => partien = wert(i).parse().expect("--partien: Zahl erwartet"),
            "--seed" => seed = wert(i).parse().expect("--seed: Zahl erwartet"),
            "--spieler" => spieler = wert(i),
            "--regeln" => regeln = serde_json::from_str(&wert(i)).expect("--regeln: JSON erwartet"),
            "-h" | "--help" => {
                println!("Aufruf: arena [--partien N] [--seed S] [--spieler a,b,c] [--regeln JSON]");
                println!("Typen: baumeister, haendler, ritter, test, auto; Stärke je Platz mit typ/stufe (leicht, mittel, stark).");
                println!("Ein Typ darf mehrfach vorkommen.");
                return;
            }
            other => {
                eprintln!("Unbekanntes Argument: {other}");
                std::process::exit(2);
            }
        }
        i += if args[i].starts_with("--") { 2 } else { 1 };
    }
    let basis: Vec<String> = spieler.split(',').map(|s| s.trim().to_string()).collect();
    if basis.len() < 2 || basis.len() > 6 {
        eprintln!("--spieler: 2 bis 6 Typen angeben");
        std::process::exit(2);
    }

    let mut wertung: IndexMap<String, Wertung> = IndexMap::new();
    for k in &basis {
        wertung.entry(k.clone()).or_default();
    }
    let jobs = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1).min(partien.max(1) as usize);
    let naechste = Arc::new(Mutex::new(0u32));
    let laeufe: Vec<_> = (0..jobs)
        .map(|_| {
            let (basis, regeln, naechste) = (basis.clone(), regeln.clone(), naechste.clone());
            std::thread::spawn(move || {
                let mut out = Vec::new();
                loop {
                    let n = {
                        let mut z = naechste.lock().unwrap();
                        if *z >= partien {
                            break;
                        }
                        *z += 1;
                        *z - 1
                    };
                    let mut kinds = basis.clone();
                    kinds.rotate_left(n as usize % basis.len());
                    out.push((n, kinds.clone(), partie(&kinds, seed.wrapping_add(n), &regeln)));
                }
                out
            })
        })
        .collect();
    let mut alle: Vec<_> = laeufe.into_iter().flat_map(|h| h.join().unwrap()).collect();
    alle.sort_by_key(|x| x.0);

    let (mut fehler, mut ohne, mut zuege) = (0u32, 0u32, 0u64);
    let mut fertig = 0u32;
    for (n, kinds, r) in alle {
        match r {
            Ok(e) => {
                fertig += 1;
                zuege += e.zuege;
                if e.sieger.is_none() {
                    ohne += 1;
                }
                for (pid, k) in kinds.iter().enumerate() {
                    let w = wertung.get_mut(k).unwrap();
                    w.partien += 1;
                    w.punkte += e.punkte[pid].max(0) as u64;
                    if e.sieger == Some(pid) {
                        w.siege += 1;
                    }
                }
            }
            Err(m) => {
                fehler += 1;
                eprintln!("Partie {} (Seed {}): {}", n, seed.wrapping_add(n), m);
            }
        }
    }

    println!("Partien: {fertig} beendet, {fehler} abgebrochen, {ohne} ohne Sieger");
    if fertig > 0 {
        println!("Züge je Partie: {:.1}", zuege as f64 / fertig as f64);
    }
    println!("{:<12} {:>8} {:>7} {:>8} {:>10}", "Typ", "Plätze", "Siege", "Quote", "Ø Punkte");
    for (k, w) in &wertung {
        let q = if w.partien > 0 { 100.0 * w.siege as f64 / w.partien as f64 } else { 0.0 };
        let p = if w.partien > 0 { w.punkte as f64 / w.partien as f64 } else { 0.0 };
        println!("{:<12} {:>8} {:>7} {:>7.1}% {:>10.2}", k, w.partien, w.siege, q, p);
    }
}
