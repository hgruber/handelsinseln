//! Spielerpässe für die Verwaltung freischalten (Seite `/verwaltung.html`).
//!
//! Aufruf:
//!   admin liste
//!   admin hinzu "<vier Wörter>" [Notiz]
//!   admin entfernen "<vier Wörter>"
//!
//! Datenverzeichnis wie beim Server über `DATA_DIR`, Standard `/tmp/handelsinseln-dev`. Aus Pass und
//! `serverId` (`server.json`) wird die Personen-ID berechnet und in `admins.json` eingetragen; der Pass
//! selbst wird nicht gespeichert. Der laufende Server liest `admins.json` bei jeder Anfrage neu.

use std::path::PathBuf;

use handelsinseln::admin::{admins_laden, admins_speichern, pass_normalisieren, person_id};
use handelsinseln::http::iso_time;
use serde_json::{json, Value};

const HILFE: &str = "Aufruf:
  admin liste                              Freigeschaltete Spielerpässe zeigen
  admin hinzu \"<vier Wörter>\" [Notiz]      Spielerpass für die Verwaltung freischalten
  admin entfernen \"<vier Wörter>\"          Freischaltung zurücknehmen
Datenverzeichnis: DATA_DIR, Standard /tmp/handelsinseln-dev (braucht server.json des Servers).";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dir = match std::env::var("DATA_DIR") {
        Ok(v) if !v.trim().is_empty() => PathBuf::from(v),
        _ => PathBuf::from("/tmp/handelsinseln-dev"),
    };
    match args.first().map(|s| s.as_str()) {
        Some("liste") if args.len() == 1 => liste(&dir),
        Some("hinzu") if args.len() >= 2 => {
            let notiz = args[2..].join(" ");
            let id = id_aus_pass(&dir, &args[1]);
            let mut admins = admins_laden(&dir);
            if admins.iter().any(|a| a.get("id").and_then(|x| x.as_str()) == Some(id.as_str())) {
                println!("Dieser Spielerpass ist schon freigeschaltet ({}…).", &id[..12]);
                return;
            }
            admins.push(json!({"id": id, "notiz": notiz, "seit": iso_time(now_ms())}));
            speichern(&dir, &admins);
            println!("Freigeschaltet: {}… {}", &id[..12], notiz);
        }
        Some("entfernen") if args.len() == 2 => {
            let id = id_aus_pass(&dir, &args[1]);
            let mut admins = admins_laden(&dir);
            let vorher = admins.len();
            admins.retain(|a| a.get("id").and_then(|x| x.as_str()) != Some(id.as_str()));
            if admins.len() == vorher {
                println!("Dieser Spielerpass war nicht freigeschaltet.");
                return;
            }
            speichern(&dir, &admins);
            println!("Freischaltung entfernt: {}…", &id[..12]);
        }
        Some("-h") | Some("--help") | Some("hilfe") => println!("{HILFE}"),
        _ => {
            eprintln!("{HILFE}");
            std::process::exit(2);
        }
    }
}

fn liste(dir: &std::path::Path) {
    let admins = admins_laden(dir);
    if admins.is_empty() {
        println!("Kein Spielerpass freigeschaltet ({}).", dir.join("admins.json").display());
        return;
    }
    for a in &admins {
        let s = |k: &str| a.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
        println!("{}…  seit {}  {}", &s("id")[..12], s("seit"), s("notiz"));
    }
}

fn id_aus_pass(dir: &std::path::Path, pass: &str) -> String {
    let pass = pass_normalisieren(pass);
    if pass.split(' ').count() != 4 {
        eprintln!("Ein Spielerpass besteht aus vier Wörtern (in Anführungszeichen angeben).");
        std::process::exit(2);
    }
    let sid = std::fs::read_to_string(dir.join("server.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.get("serverId").and_then(|x| x.as_str()).map(|s| s.to_string()))
        .filter(|s| !s.is_empty());
    match sid {
        Some(sid) => person_id(&pass, &sid),
        None => {
            eprintln!(
                "Keine serverId in {} – ist DATA_DIR das Datenverzeichnis des Servers?",
                dir.join("server.json").display()
            );
            std::process::exit(1);
        }
    }
}

fn speichern(dir: &std::path::Path, admins: &[Value]) {
    if let Err(e) = admins_speichern(dir, admins) {
        eprintln!("admins.json ließ sich nicht schreiben: {e}");
        std::process::exit(1);
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
