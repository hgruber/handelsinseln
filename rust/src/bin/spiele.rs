//! Übersicht aller Spiele auf einem Datenverzeichnis: Lobby, laufend, pausiert, beendet.
//!
//! Aufruf: `spiele [--alle]`
//! Datenverzeichnis wie beim Server über `DATA_DIR`, Standard `/tmp/handelsinseln-dev` (= `npm run dev`).
//! Liest nur (`state.json` und `partien.jsonl`); ein laufender Server wird nicht angefasst.
//! Beendete Partien kommen aus den Abschlussberichten; ohne `--alle` die letzten 20.
#![allow(non_snake_case)]

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use handelsinseln::http::iso_time;
use serde_json::Value;

const MAX_BEENDET: usize = 20;

fn main() {
    let mut alle = false;
    for a in std::env::args().skip(1) {
        match a.as_str() {
            "--alle" => alle = true,
            "-h" | "--help" => {
                println!("Aufruf: spiele [--alle]");
                println!("Zeigt Lobby, laufende, pausierte und beendete Partien des Datenverzeichnisses.");
                println!("Datenverzeichnis: DATA_DIR, Standard /tmp/handelsinseln-dev. --alle zeigt alle Berichte.");
                return;
            }
            other => {
                eprintln!("Unbekanntes Argument: {other}");
                eprintln!("Aufruf: spiele [--alle]");
                std::process::exit(2);
            }
        }
    }

    let dir = match std::env::var("DATA_DIR") {
        Ok(v) if !v.trim().is_empty() => PathBuf::from(v),
        _ => PathBuf::from("/tmp/handelsinseln-dev"),
    };
    let dir = if dir.is_absolute() {
        dir
    } else {
        std::env::current_dir().map(|c| c.join(&dir)).unwrap_or(dir)
    };
    let dir = fs::canonicalize(&dir).unwrap_or(dir);

    // state.json (Räume) und partien.jsonl (Abschlussberichte) – beide dürfen fehlen.
    let mut stand = None;
    let state = match fs::read_to_string(dir.join("state.json")) {
        Ok(s) => {
            stand = fs::metadata(dir.join("state.json"))
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as i64);
            serde_json::from_str::<Value>(&s).ok()
        }
        Err(_) => None,
    };
    let berichte = lese_berichte(&dir);
    let rooms: Vec<Value> = state
        .as_ref()
        .and_then(|s| s.get("rooms"))
        .and_then(|r| r.as_array())
        .cloned()
        .unwrap_or_default();

    if state.is_none() && berichte.is_empty() {
        eprintln!(
            "Keine Spieldaten in {} – läuft der Server mit diesem Datenverzeichnis? (DATA_DIR)",
            dir.display()
        );
        std::process::exit(1);
    }

    let now = now_ms();
    let mut aus: Vec<String> = Vec::new();
    aus.push(format!("Datenverzeichnis: {}", dir.display()));
    match stand {
        Some(t) => {
            let hinweis = if now - t > 5 * 60_000 {
                " – vermutlich läuft gerade kein Server mit diesem Verzeichnis"
            } else {
                ""
            };
            aus.push(format!("Stand: {} ({}){}", zeitpunkt(t), vor(t), hinweis));
        }
        None => aus.push("state.json fehlt – laufende und pausierte Spiele sind unbekannt.".into()),
    }
    aus.push("Zeiten in UTC.".into());
    aus.push(String::new());

    let pausiert = |r: &Value| r.get("pausedAt").map(|v| !v.is_null()).unwrap_or(false);
    let phase = |r: &Value| get_str(r, "S", "phase");

    let lobby: Vec<&Value> = rooms
        .iter()
        .filter(|r| phase(r) == "lobby" && !pausiert(r))
        .collect();
    let mut laufend: Vec<&Value> = rooms
        .iter()
        .filter(|r| (phase(r) == "setup" || phase(r) == "main") && !pausiert(r))
        .collect();
    laufend.sort_by_key(|r| get_i64(r, "S", "stats.startedAt"));
    let mut pausiert_liste: Vec<&Value> = rooms.iter().filter(|r| pausiert(r)).collect();
    pausiert_liste.sort_by_key(|r| r.get("pausedAt").and_then(|v| v.as_i64()).unwrap_or(0));

    // Lobby
    aus.push(format!("Lobby ({})", lobby.len()));
    let zeilen: Vec<Vec<String>> = lobby
        .iter()
        .map(|r| {
            let S = sub(r, "S");
            let geplant = S
                .get("settings")
                .and_then(|s| s.get("plannedPlayers"))
                .map(|v| v.to_string())
                .unwrap_or_else(|| "?".into());
            vec![
                get_str(r, "", "id"),
                raum_name(r),
                spieler(&S, false),
                format!("{geplant} geplant"),
            ]
        })
        .collect();
    ausgabe(&["ID", "Spiel", "Spieler", "Größe"], &zeilen, &mut aus);
    aus.push(String::new());

    // Laufend
    aus.push(format!("Laufend ({})", laufend.len()));
    let zeilen: Vec<Vec<String>> = laufend
        .iter()
        .map(|r| {
            let S = sub(r, "S");
            vec![
                get_str(r, "", "id"),
                raum_name(r),
                match get_str(r, "S", "phase").as_str() {
                    "setup" => "Aufbau".to_string(),
                    "main" => "Hauptspiel".to_string(),
                    other => other.to_string(),
                },
                format!("{} Runden", runden(&S)),
                spieler(&S, true),
            ]
        })
        .collect();
    ausgabe(&["ID", "Spiel", "Phase", "Runde", "Spieler"], &zeilen, &mut aus);
    aus.push(String::new());

    // Pausiert
    aus.push(format!("Pausiert ({})", pausiert_liste.len()));
    let zeilen: Vec<Vec<String>> = pausiert_liste
        .iter()
        .map(|r| {
            let t = r.get("pausedAt").and_then(|v| v.as_i64()).unwrap_or(0);
            vec![
                get_str(r, "", "id"),
                raum_name(r),
                format!("{} ({})", zeitpunkt(t), vor(t)),
                spieler(&sub(r, "S"), false),
            ]
        })
        .collect();
    ausgabe(&["ID", "Spiel", "pausiert seit", "Spieler"], &zeilen, &mut aus);
    aus.push(String::new());

    // Beendet: Berichte (neueste zuerst), danach beendete Räume ohne Bericht.
    let arch_ids: Vec<String> = berichte.iter().map(|v| get_str(v, "", "room")).collect();
    let mut zeilen: Vec<Vec<String>> = berichte
        .iter()
        .map(|v| {
            vec![
                nz(get_str(v, "", "room")),
                nz(get_str(v, "", "result")),
                nz(get_str(v, "", "winner")),
                v.get("rounds").map(|x| x.to_string()).unwrap_or_else(|| "–".into()),
                v.get("minutes").map(|x| format!("{x} min")).unwrap_or_else(|| "–".into()),
                kurz_zeit(&get_str(v, "", "endedAt")),
                bericht_spieler(v),
            ]
        })
        .collect();
    for r in rooms
        .iter()
        .filter(|r| phase(r) == "ended" && !arch_ids.contains(&get_str(r, "", "id")))
    {
        let S = sub(r, "S");
        let stats = S.get("stats");
        let anfang = stats.and_then(|s| s.get("startedAt")).and_then(|v| v.as_i64());
        let ende = stats.and_then(|s| s.get("endedAt")).and_then(|v| v.as_i64());
        zeilen.push(vec![
            get_str(r, "", "id"),
            "beendet".into(),
            "–".into(),
            runden(&S).to_string(),
            match (anfang, ende) {
                (Some(a), Some(b)) => format!("{} min", (b - a).div_euclid(60_000)),
                _ => "–".into(),
            },
            ende.map(zeitpunkt).unwrap_or_else(|| "–".into()),
            spieler(&S, false),
        ]);
    }
    let gesamt = zeilen.len();
    let gekuerzt = !alle && gesamt > MAX_BEENDET;
    if gekuerzt {
        zeilen.truncate(MAX_BEENDET);
    }
    aus.push(format!("Beendet ({gesamt})"));
    ausgabe(&["ID", "Ergebnis", "Sieger", "Runden", "Dauer", "beendet", "Spieler"], &zeilen, &mut aus);
    if gekuerzt {
        aus.push(format!(
            "  … {} ältere Partien nicht gezeigt (--alle zeigt alle)",
            gesamt - MAX_BEENDET
        ));
    }

    drucken(&aus);
}

/// Gesammelt ausgeben; ein geschlossener Ausgabekanal (z. B. `spiele | head`) beendet still.
fn drucken(zeilen: &[String]) {
    let so = std::io::stdout();
    let mut o = so.lock();
    for z in zeilen {
        if writeln!(o, "{z}").is_err() {
            std::process::exit(0);
        }
    }
}

fn ausgabe(kopf: &[&str], zeilen: &[Vec<String>], aus: &mut Vec<String>) {
    if zeilen.is_empty() {
        aus.push("  – keine –".into());
        return;
    }
    aus.extend(tabelle(kopf, zeilen));
}

// ---------- Berichte ----------

fn lese_berichte(dir: &PathBuf) -> Vec<Value> {
    let s = match fs::read_to_string(dir.join("partien.jsonl")) {
        Ok(s) => s,
        Err(_) => return Vec::new(),
    };
    let mut out: Vec<Value> = s
        .lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|v| v.get("players").is_some())
        .collect();
    out.sort_by(|a, b| get_str(b, "", "endedAt").cmp(&get_str(a, "", "endedAt")));
    out
}

fn bericht_spieler(v: &Value) -> String {
    let empty = Vec::new();
    let ps = v.get("players").and_then(|p| p.as_array()).unwrap_or(&empty);
    let out: Vec<String> = ps
        .iter()
        .map(|p| {
            let mut marks = Vec::new();
            if get_str(p, "", "kind").starts_with("bot") {
                marks.push("Bot");
            }
            if p.get("left").and_then(|x| x.as_bool()) == Some(true) {
                marks.push("verlassen");
            }
            let vp = match p.get("vp").and_then(|x| x.as_i64()) {
                Some(n) => format!(" {n} VP"),
                None => String::new(),
            };
            let mut s = format!("{}{vp}", get_str(p, "", "name"));
            if !marks.is_empty() {
                s.push_str(&format!(" ({})", marks.join(", ")));
            }
            s
        })
        .collect();
    if out.is_empty() {
        "–".into()
    } else {
        out.join(", ")
    }
}

// ---------- Räume ----------

/// Name wie in der Spieleliste (hub::summary): eigener Name, sonst „Spiel von …“.
fn raum_name(room: &Value) -> String {
    let name = get_str(room, "meta", "name");
    let default = get_str(room, "meta", "default");
    if !name.is_empty() && name != default {
        return name;
    }
    let S = sub(room, "S");
    let empty = Vec::new();
    let ps = S.get("players").and_then(|p| p.as_array()).unwrap_or(&empty);
    let host = S.get("host").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
    let hname = ps
        .get(host)
        .or_else(|| ps.first())
        .map(|p| get_str(p, "", "name"))
        .unwrap_or_default();
    if hname.is_empty() {
        if name.is_empty() { "Spiel".into() } else { name }
    } else {
        format!("Spiel von {hname}")
    }
}

fn spieler(S: &Value, live: bool) -> String {
    let empty = Vec::new();
    let ps = S.get("players").and_then(|p| p.as_array()).unwrap_or(&empty);
    let out: Vec<String> = ps
        .iter()
        .filter(|p| p.get("left").and_then(|x| x.as_bool()) != Some(true))
        .map(|p| {
            let mut marks = Vec::new();
            if p.get("bot").map(|b| !b.is_null()).unwrap_or(false) {
                marks.push("Bot");
            }
            if p.get("tableGuest").and_then(|x| x.as_bool()) == Some(true) {
                marks.push("Tisch");
            }
            if live && p.get("auto").and_then(|x| x.as_bool()) == Some(true) {
                marks.push("Auto");
            }
            if live && p.get("connected").and_then(|x| x.as_bool()) == Some(false) {
                marks.push("abwesend");
            }
            let mut s = get_str(p, "", "name");
            if !marks.is_empty() {
                s.push_str(&format!(" ({})", marks.join(", ")));
            }
            s
        })
        .collect();
    if out.is_empty() {
        "–".into()
    } else {
        out.join(", ")
    }
}

fn runden(S: &Value) -> usize {
    let Some(h) = S.get("stats").and_then(|s| s.get("history")).and_then(|h| h.as_array()) else {
        return 0;
    };
    h.iter()
        .filter(|e| e.get("end").and_then(|x| x.as_bool()) != Some(true))
        .count()
}

// ---------- Hilfen ----------

fn get_str(v: &Value, a: &str, b: &str) -> String {
    let x = if a.is_empty() { Some(v) } else { v.get(a) };
    x.and_then(|x| x.get(b))
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string()
}

fn get_i64(v: &Value, a: &str, b: &str) -> i64 {
    let mut x = if a.is_empty() { Some(v) } else { v.get(a) };
    for part in b.split('.') {
        x = x.and_then(|x| x.get(part));
    }
    x.and_then(|x| x.as_i64()).unwrap_or(0)
}

/// Wert eines Feldes als eigener Wert, damit keine Lebensdauer an Provisorien hängt.
fn sub(v: &Value, k: &str) -> Value {
    v.get(k).cloned().unwrap_or(Value::Null)
}

fn nz(s: String) -> String {
    if s.is_empty() {
        "–".into()
    } else {
        s
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// „2026-11-28 01:22“ aus einem Zeitstempel in ms (UTC).
fn zeitpunkt(ms: i64) -> String {
    kurz_zeit(&iso_time(ms))
}

fn kurz_zeit(iso: &str) -> String {
    if iso.len() >= 16 {
        iso[..16].replace('T', " ")
    } else if iso.is_empty() {
        "–".into()
    } else {
        iso.into()
    }
}

fn vor(ms: i64) -> String {
    let s = (now_ms() - ms).max(0) / 1000;
    if s < 60 {
        "gerade eben".into()
    } else if s < 3600 {
        format!("vor {} Min.", (s / 60).max(1))
    } else if s < 86_400 {
        format!("vor {} Std.", s / 3600)
    } else if s < 172_800 {
        "vor 1 Tag".into()
    } else {
        format!("vor {} Tagen", s / 86_400)
    }
}

/// Spaltentabelle mit zwei Leerzeichen Abstand; die letzte Spalte bleibt ohne Auffüllung.
fn tabelle(kopf: &[&str], zeilen: &[Vec<String>]) -> Vec<String> {
    if zeilen.is_empty() {
        return Vec::new();
    }
    let breite = |s: &str| s.chars().count();
    let mut w: Vec<usize> = kopf.iter().map(|h| breite(h)).collect();
    for z in zeilen {
        for (i, c) in z.iter().enumerate().take(w.len()) {
            w[i] = w[i].max(breite(c));
        }
    }
    let zeile = |z: &[String]| -> String {
        z.iter()
            .enumerate()
            .map(|(i, c)| {
                if i + 1 == z.len() {
                    c.clone()
                } else {
                    format!("{c}{}", " ".repeat(w[i] - breite(c)))
                }
            })
            .collect::<Vec<_>>()
            .join("  ")
    };
    let mut out = vec![
        zeile(&kopf.iter().map(|s| s.to_string()).collect::<Vec<_>>()),
        zeile(&w.iter().map(|n| "─".repeat(*n)).collect::<Vec<_>>()),
    ];
    out.extend(zeilen.iter().map(|z| zeile(z)));
    out
}
