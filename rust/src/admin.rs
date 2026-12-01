//! Verwaltung: Übersicht über alle Partien, Abschlussberichte und Spielerpässe, mit Löschen und
//! Zusammenlegen von Spielerpässen.
//!
//! Zugang haben nur Spielerpässe, deren Personen-ID in `DATA_DIR/admins.json` steht. Die Datei
//! pflegt das Hilfsprogramm `admin` (`rust/src/bin/admin.rs`); der Server liest sie bei jeder
//! Anfrage, ein Neustart ist nicht nötig. Der Pass selbst erreicht den Server auch hier nie.
//!
//! Fremde Personen-IDs gehen nur gekürzt an den Browser: Mit der vollen ID könnte die Verwaltung
//! über `/api/person` die Sitzungstokens dieses Passes abholen.
#![allow(non_snake_case)]

use std::path::Path;

use serde_json::{json, Value};

use crate::game::now_ms;
use crate::log;
use crate::server::{bericht_person, drop_room, norm_person, passe_entfernen, passe_zusammenlegen, Inner};

/// Länge der gekürzten Personen-ID, mit der die Verwaltung einen Pass anspricht.
pub const KURZ: usize = 12;

/// Einträge der Verwaltung aus `admins.json` (`{"admins": [{"id", "notiz", "seit"}]}`).
pub fn admins_laden(data_dir: &Path) -> Vec<Value> {
    std::fs::read_to_string(data_dir.join("admins.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.get("admins").and_then(|a| a.as_array()).cloned())
        .unwrap_or_default()
        .into_iter()
        .filter(|a| a.get("id").and_then(|x| x.as_str()).and_then(norm_person).is_some())
        .collect()
}

/// `admins.json` atomar schreiben (für das Hilfsprogramm).
pub fn admins_speichern(data_dir: &Path, admins: &[Value]) -> std::io::Result<()> {
    std::fs::create_dir_all(data_dir)?;
    let tmp = data_dir.join("admins.json.tmp");
    let data = serde_json::to_string_pretty(&json!({ "admins": admins }))?;
    std::fs::write(&tmp, data)?;
    std::fs::rename(&tmp, data_dir.join("admins.json"))
}

pub fn ist_admin(data_dir: &Path, id: &str) -> bool {
    admins_laden(data_dir)
        .iter()
        .any(|a| a.get("id").and_then(|x| x.as_str()) == Some(id))
}

/// Personen-ID wie im Browser: HMAC-SHA256(Schlüssel = Pass, Nachricht = serverId), hex.
pub fn person_id(pass: &str, server_id: &str) -> String {
    let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, pass.as_bytes());
    let tag = ring::hmac::sign(&key, server_id.as_bytes());
    tag.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

/// Pass so normalisieren wie `person.js` (`normalize`): nur a–z, Wörter durch ein Leerzeichen.
pub fn pass_normalisieren(p: &str) -> String {
    p.to_lowercase()
        .split(|c: char| !c.is_ascii_lowercase())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn kurz(id: &str) -> String {
    id.chars().take(KURZ).collect()
}

/// Einstieg für `/api/admin`, `/api/admin/loeschen` und `/api/admin/zusammenlegen`; liefert Statuscode und Antwort.
pub fn handle(inner: &mut Inner, path: &str, b: &Value) -> (u16, Value) {
    let id = match b.get("personId").and_then(|v| v.as_str()).and_then(norm_person) {
        Some(x) => x,
        None => return (400, json!({"error": "Ungültige Personen-ID."})),
    };
    if !ist_admin(&inner.data_dir, &id) {
        log::info("verwaltung_abgelehnt", &[]);
        return (403, json!({"error": "Dieser Spielerpass hat keinen Zugang zur Verwaltung."}));
    }
    match path {
        "/api/admin" => (200, uebersicht(inner, &id)),
        "/api/admin/loeschen" => loeschen(inner, &id, b),
        "/api/admin/zusammenlegen" => zusammenlegen(inner, b),
        _ => (404, json!({"error": "Unbekannt."})),
    }
}

/// Alle Personen-IDs, die der Server kennt: Register, Plätze und Abschlussberichte.
fn bekannte_passe(inner: &Inner, archiv: &[Value]) -> Vec<String> {
    let mut ids: Vec<String> = inner.personen.keys().cloned().collect();
    let mut add = |x: &str| {
        if norm_person(x).is_some() && !ids.iter().any(|i| i == x) {
            ids.push(x.to_string());
        }
    };
    for room in inner.hub.rooms.values() {
        for p in &room.game.S.players {
            for x in p.person_ids.iter().chain(p.person_id.iter()) {
                add(x);
            }
        }
    }
    for v in archiv {
        for p in v.get("players").and_then(|x| x.as_array()).into_iter().flatten() {
            for x in p.get("personIds").and_then(|x| x.as_array()).into_iter().flatten() {
                if let Some(s) = x.as_str() {
                    add(s);
                }
            }
            if let Some(s) = p.get("personId").and_then(|x| x.as_str()) {
                add(s);
            }
        }
    }
    ids
}

fn archiv_lesen(data_dir: &Path) -> Vec<Value> {
    std::fs::read_to_string(data_dir.join("partien.jsonl"))
        .map(|s| s.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).collect())
        .unwrap_or_default()
}

/// Schlüssel eines Abschlussberichts: Raum-ID und Endzeit (Raum-IDs können sich wiederholen).
fn bericht_schluessel(v: &Value) -> String {
    format!(
        "{}|{}",
        v.get("room").and_then(|x| x.as_str()).unwrap_or(""),
        v.get("endedAt").and_then(|x| x.as_str()).unwrap_or("")
    )
}

fn uebersicht(inner: &Inner, ich: &str) -> Value {
    let archiv = archiv_lesen(&inner.data_dir);
    let admins = admins_laden(&inner.data_dir);
    let ist_adm = |id: &str| admins.iter().any(|a| a.get("id").and_then(|x| x.as_str()) == Some(id));

    let partien: Vec<Value> = inner
        .hub
        .rooms
        .values()
        .map(|room| {
            let S = &room.game.S;
            let mut v = inner.hub.summary(room);
            let players: Vec<Value> = S
                .players
                .iter()
                .map(|p| {
                    json!({
                        "name": p.name, "color": p.color, "avatar": p.avatar,
                        "bot": p.bot.is_some(), "left": p.left, "connected": p.connected,
                        "pass": !p.person_ids.is_empty() || p.person_id.is_some(),
                    })
                })
                .collect();
            if let Some(o) = v.as_object_mut() {
                o.insert("players".into(), json!(players));
                o.insert("paused".into(), json!(room.paused_at.is_some()));
                o.insert("pausedAt".into(), json!(room.paused_at));
                o.insert("createdAt".into(), json!(room.created_at));
                o.insert("startedAt".into(), json!(S.stats.as_ref().map(|s| s.started_at)));
                o.insert("watchers".into(), json!(room.watchers.len()));
                o.insert(
                    "rounds".into(),
                    json!(S.stats.as_ref().map(|s| s.history.iter().filter(|h| h.end != Some(true)).count())),
                );
            }
            v
        })
        .collect();

    let berichte: Vec<Value> = archiv
        .iter()
        .rev()
        .map(|v| {
            let players: Vec<Value> = v
                .get("players")
                .and_then(|x| x.as_array())
                .map(|ps| {
                    ps.iter()
                        .map(|q| {
                            let pass = q.get("personIds").and_then(|x| x.as_array()).map(|a| !a.is_empty()).unwrap_or(false)
                                || q.get("personId").map(|x| !x.is_null()).unwrap_or(false);
                            json!({
                                "name": q.get("name"), "color": q.get("color"), "kind": q.get("kind"),
                                "vp": q.get("vp"), "pass": pass,
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            json!({
                "key": bericht_schluessel(v), "game": v.get("room"),
                "startedAt": v.get("startedAt"), "endedAt": v.get("endedAt"),
                "result": v.get("result"), "reason": v.get("reason"), "winner": v.get("winner"),
                "rounds": v.get("rounds"), "minutes": v.get("minutes"),
                "variant": v.get("settings").and_then(|s| s.get("variant")),
                "players": players,
            })
        })
        .collect();

    let passe: Vec<Value> = bekannte_passe(inner, &archiv)
        .iter()
        .map(|id| {
            let reg = inner.personen.get(id);
            let (erst, zuletzt) = (reg.map(|p| p.erst), reg.map(|p| p.zuletzt));
            let mut namen: Vec<String> = Vec::new();
            let mut laufend = 0;
            let mut pausiert = 0;
            for room in inner.hub.rooms.values() {
                for p in room.game.S.players.iter().filter(|p| p.person_hat(id)) {
                    if room.paused_at.is_some() {
                        pausiert += 1;
                    } else {
                        laufend += 1;
                    }
                    if !namen.contains(&p.name) {
                        namen.push(p.name.clone());
                    }
                }
            }
            // Profil für die Liste: Name und Avatar vom jüngsten Platz, Farbe = am häufigsten gespielte.
            // Laufende Partien zählen als jünger als jeder Abschlussbericht.
            let mut farben: Vec<(String, usize)> = Vec::new();
            let mut zaehle = |c: &str| match farben.iter_mut().find(|(f, _)| f == c) {
                Some(x) => x.1 += 1,
                None => farben.push((c.to_string(), 1)),
            };
            let mut profil_name: Option<String> = None;
            let mut profil_avatar: Option<String> = None;
            let mut juengste_farbe: Option<String> = None;
            let mut raeume: Vec<_> = inner.hub.rooms.values().collect();
            raeume.sort_by_key(|r| std::cmp::Reverse(r.created_at));
            for room in &raeume {
                for p in room.game.S.players.iter().filter(|p| p.person_hat(id)) {
                    zaehle(&p.color);
                    profil_name.get_or_insert_with(|| p.name.clone());
                    juengste_farbe.get_or_insert_with(|| p.color.clone());
                    if profil_avatar.is_none() && !p.avatar.is_empty() {
                        profil_avatar = Some(p.avatar.clone());
                    }
                }
            }
            for v in archiv.iter().rev() {
                for p in v.get("players").and_then(|x| x.as_array()).into_iter().flatten() {
                    if bericht_person(p, id) {
                        if let Some(c) = p.get("color").and_then(|x| x.as_str()) {
                            zaehle(c);
                            juengste_farbe.get_or_insert_with(|| c.to_string());
                        }
                        if profil_name.is_none() {
                            profil_name = p.get("name").and_then(|x| x.as_str()).map(|s| s.to_string());
                        }
                        if profil_avatar.is_none() {
                            profil_avatar = p.get("avatar").and_then(|x| x.as_str()).filter(|s| !s.is_empty()).map(|s| s.to_string());
                        }
                    }
                }
            }
            // Das gespeicherte Profil des Passes geht vor; abgeleitet wird nur, was dort fehlt (ältere Pässe).
            if let Some(r) = reg {
                profil_name = r.name.clone().or(profil_name);
                profil_avatar = r.avatar.clone().or(profil_avatar);
            }
            let max = farben.iter().map(|(_, n)| *n).max().unwrap_or(0);
            let farbe = reg.and_then(|r| r.color.clone()).or_else(|| match &juengste_farbe {
                Some(j) if farben.iter().any(|(f, n)| f == j && *n == max) => Some(j.clone()),
                _ => farben.iter().find(|(_, n)| *n == max).map(|(f, _)| f.clone()),
            });
            let mut beendet = 0;
            for v in &archiv {
                for p in v.get("players").and_then(|x| x.as_array()).into_iter().flatten() {
                    if bericht_person(p, id) {
                        beendet += 1;
                        if let Some(n) = p.get("name").and_then(|x| x.as_str()) {
                            if !namen.iter().any(|x| x == n) {
                                namen.push(n.to_string());
                            }
                        }
                    }
                }
            }
            json!({
                "id": kurz(id), "erst": erst, "zuletzt": zuletzt,
                "bis": zuletzt.map(|z| z + inner.pass_ms),
                "name": profil_name, "color": farbe, "avatar": profil_avatar,
                "namen": namen, "laufend": laufend, "pausiert": pausiert, "beendet": beendet,
                "admin": ist_adm(id), "du": id == ich,
            })
        })
        .collect();

    json!({ "partien": partien, "berichte": berichte, "passe": passe, "jetzt": now_ms() })
}

fn loeschen(inner: &mut Inner, ich: &str, b: &Value) -> (u16, Value) {
    let art = b.get("art").and_then(|v| v.as_str()).unwrap_or("");
    let ziel = b.get("ziel").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    if ziel.is_empty() {
        return (400, json!({"error": "Kein Ziel angegeben."}));
    }
    match art {
        "partie" => {
            let room = match inner.hub.rooms.get_mut(&ziel) {
                Some(r) => r,
                None => return (400, json!({"error": "Diese Partie gibt es nicht mehr."})),
            };
            room.removed_why = Some("von der Verwaltung gelöscht".into());
            // Ohne Abschlussbericht: Gelöscht heißt weg. Die Geräte verlieren ihre Verbindung.
            drop_room(inner, &ziel);
            log::info("verwaltung_geloescht", &[("art", "partie".into()), ("raum", ziel)]);
            (200, json!({"ok": true}))
        }
        "bericht" => match bericht_loeschen(&inner.data_dir, &ziel, inner.no_save) {
            Ok(0) => (400, json!({"error": "Diesen Abschlussbericht gibt es nicht mehr."})),
            Ok(_) => {
                log::info("verwaltung_geloescht", &[("art", "bericht".into())]);
                (200, json!({"ok": true}))
            }
            Err(e) => {
                log::error("bericht_fehler", &[("fehler", e.to_string())]);
                (500, json!({"error": "Der Abschlussbericht ließ sich nicht löschen."}))
            }
        },
        "pass" => {
            let treffer = match pass_finden(inner, &ziel) {
                Ok(id) => vec![id],
                Err(e) => return e,
            };
            if treffer[0] == ich || ist_admin(&inner.data_dir, &treffer[0]) {
                return (
                    400,
                    json!({"error": "Pässe der Verwaltung lassen sich nur mit dem Hilfsprogramm entfernen."}),
                );
            }
            let partien = passe_entfernen(inner, &treffer, "Spielerpass von der Verwaltung gelöscht");
            log::info(
                "verwaltung_geloescht",
                &[("art", "pass".into()), ("partien", partien.to_string())],
            );
            (200, json!({"ok": true, "partien": partien}))
        }
        _ => (400, json!({"error": "Unbekannte Art."})),
    }
}

/// Volle Personen-ID zu einer gekürzten, die der Server kennt.
fn pass_finden(inner: &Inner, kurz: &str) -> Result<String, (u16, Value)> {
    let kurz = kurz.trim().to_ascii_lowercase();
    if kurz.len() != KURZ {
        return Err((400, json!({"error": "Ungültige Pass-Kennung."})));
    }
    let archiv = archiv_lesen(&inner.data_dir);
    let treffer: Vec<String> = bekannte_passe(inner, &archiv)
        .into_iter()
        .filter(|id| id.starts_with(&kurz))
        .collect();
    match <[String; 1]>::try_from(treffer) {
        Ok([id]) => Ok(id),
        Err(_) => Err((400, json!({"error": "Diesen Spielerpass gibt es nicht (mehr)."}))),
    }
}

/// Partien eines alten Passes (`von`) dem neuen (`nach`) zuordnen; der alte Pass verschwindet.
/// Pässe der Verwaltung gehen so nicht verloren: Sie lassen sich nur als Ziel wählen.
fn zusammenlegen(inner: &mut Inner, b: &Value) -> (u16, Value) {
    let feld = |k: &str| b.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
    let von = match pass_finden(inner, &feld("von")) {
        Ok(id) => id,
        Err(e) => return e,
    };
    let nach = match pass_finden(inner, &feld("nach")) {
        Ok(id) => id,
        Err(e) => return e,
    };
    if von == nach {
        return (400, json!({"error": "Ein Spielerpass lässt sich nicht mit sich selbst zusammenlegen."}));
    }
    if ist_admin(&inner.data_dir, &von) {
        return (
            400,
            json!({"error": "Ein Pass der Verwaltung kann nur das Ziel sein, nicht der alte Pass."}),
        );
    }
    let (plaetze, berichte) = passe_zusammenlegen(inner, &von, &nach);
    log::info(
        "verwaltung_zusammengelegt",
        &[("plaetze", plaetze.to_string()), ("berichte", berichte.to_string())],
    );
    (200, json!({"ok": true, "plaetze": plaetze, "berichte": berichte}))
}

/// Abschlussberichte mit diesem Schlüssel aus `partien.jsonl` entfernen; liefert die Anzahl.
fn bericht_loeschen(data_dir: &Path, key: &str, no_save: bool) -> std::io::Result<usize> {
    let path = data_dir.join("partien.jsonl");
    let s = match std::fs::read_to_string(&path) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(e),
    };
    let mut out = String::new();
    let mut weg = 0;
    for line in s.lines() {
        let hit = serde_json::from_str::<Value>(line)
            .map(|v| bericht_schluessel(&v) == key)
            .unwrap_or(false);
        if hit {
            weg += 1;
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    if weg > 0 && !no_save {
        let tmp = data_dir.join("partien.jsonl.tmp");
        std::fs::write(&tmp, out)?;
        std::fs::rename(&tmp, &path)?;
    }
    Ok(weg)
}
