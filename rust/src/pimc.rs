//! Wertgeführter Bot (PIMC-Lite) für die Arena.
//!
//! Der normale Strategie-Bot wählt wie gewohnt eine Aktion. Ist es eine vergleichbare
//! Entscheidung (Bau, Startaufstellung, Räuber/Pirat), werden die Alternativen mit dem
//! Value-Net verglichen: Für jede Aktion werden mehrere plausible Welten aus dem öffentlichen
//! Kartenwissen gezogen, die Aktion angewendet und die Partie bis zum nächsten Zugbeginn
//! des Spielers weitergespielt. Bewertet wird dort mit dem Value-Net. Alle Ziele (`win`,
//! `vp`, `rang`) sind so definiert, dass ein höherer Wert besser ist; der beste Kandidat gewinnt.
//!
//! Grenzen: Nur Bauplätze werden verglichen (die Entscheidung „bauen oder nicht“ bleibt beim
//! Strategie-Bot), Entwicklungskarten der Gegner werden nicht neu gezogen, und das Netz
//! kennt nur Zustände zu Zugbeginn. Ohne Value-Net oder mit weniger als zwei Kandidaten
//! verhält sich der Bot wie der normale Strategie-Bot.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::Value;

use crate::botplay::{
    bot_play_with, draw_style, erfasse_naechste_aktion, nimm_letzte_aktion, BotParams,
};
use crate::game::{Game, GameError};
use crate::model::Hand;
use crate::rng::Rng;
use crate::rules::RES;
use crate::value_net::{merkmale, Netz, BASIS};

/// Stellschrauben des wertgeführten Spiels.
#[derive(Clone, Debug)]
pub struct Konfig {
    /// Zahl der gezogenen Welten je Kandidat.
    pub welten: usize,
    /// Höchstens so viele Bauplätze werden verglichen (der Bot-Zug ist immer dabei);
    /// 0 oder 1 schaltet den Vergleich ab (nur der normale Bot-Zug wird ausgeführt).
    pub kandidaten: usize,
    /// Obergrenze an Aktionen je Rollout (Schutz vor zähen Partien).
    pub max_aktionen: u32,
    /// Welche Bauarten verglichen werden.
    pub bauten: Bauten,
    /// Ohne Rollouts: Kandidaten direkt nach der Aktion mit dem Netz bewerten.
    pub direkt: bool,
    /// Nur Bauentscheidungen (Siedlung, Stadt, Straße, Schiff) direkt bewerten; die
    /// übrigen Vergleichsarten weiter über Rollouts. Der Hybrid-Weg.
    pub direkt_bauten: bool,
    /// Voller Regelraum: alle legalen Aktionen statt nur der Orte der Bot-Aktion.
    pub alle: bool,
    /// Aktionen, die `alle` nicht anbietet (z. B. `buy_dev`, `end_turn`).
    pub ohne: Vec<String>,
}

impl Default for Konfig {
    fn default() -> Self {
        Konfig {
            welten: 4,
            kandidaten: 6,
            max_aktionen: 200,
            bauten: Bauten::ALLE,
            direkt: false,
            direkt_bauten: false,
            alle: false,
            ohne: Vec::new(),
        }
    }
}

/// Ein Trainingsbeispiel der Suche: die Merkmale nach einer Kandidaten-Aktion und der
/// PIMC-Wert, den die Suche diesem Kandidaten zuweist (Distillation).
#[derive(Clone, Debug)]
pub struct KandidatSample {
    pub pid: usize,
    pub turn: u64,
    pub art: usize,
    pub kandidat: u32,
    pub wert: f64,
    pub merkmale: Vec<f64>,
}

/// Auswahl der Bauarten für den Platzvergleich.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bauten(u8);

impl Bauten {
    /// Die vier Bauarten der Hauptphase (bisheriger Standard).
    pub const ALLE: Bauten = Bauten(0b1111);
    const AUFBAU: u8 = 0b1_0000;
    const RAEUBER: u8 = 0b10_0000;
    const STEHLEN: u8 = 0b100_0000;

    pub fn aus_text(s: &str) -> Result<Bauten, String> {
        let mut m = 0u8;
        for teil in s.split(',') {
            match teil.trim() {
                "" => {}
                "siedlung" => m |= 1,
                "stadt" => m |= 2,
                "strasse" => m |= 4,
                "schiff" => m |= 8,
                "aufbau" => m |= Self::AUFBAU,
                "raeuber" => m |= Self::RAEUBER,
                "stehlen" => m |= Self::STEHLEN,
                other => {
                    return Err(format!(
                        "--pimc-bauten: unbekannt {other} (siedlung, stadt, strasse, schiff, aufbau, raeuber, stehlen)"
                    ))
                }
            }
        }
        if m == 0 {
            return Err("--pimc-bauten: keine Bauart angegeben".into());
        }
        Ok(Bauten(m))
    }

    pub fn erlaubt(&self, typ: &str) -> bool {
        let bit = match typ {
            "build_settlement" => 1,
            "build_city" => 2,
            "build_road" => 4,
            "build_ship" => 8,
            "place_settlement" | "place_road" | "place_ship" => Self::AUFBAU,
            "move_robber" | "move_pirate" => Self::RAEUBER,
            "steal" => Self::STEHLEN,
            _ => 0,
        };
        bit != 0 && self.0 & bit != 0
    }
}

/// Die vergleichbaren Entscheidungsarten für die Diagnose (Index = Zähler).
pub const ARTEN: [&str; 10] = [
    "siedlung", "stadt", "strasse", "schiff", "aufbau", "raeuber", "stehlen", "karte", "zugende",
    "handel",
];

fn art_index(typ: &str) -> Option<usize> {
    match typ {
        "build_settlement" => Some(0),
        "build_city" => Some(1),
        "build_road" => Some(2),
        "build_ship" => Some(3),
        "place_settlement" | "place_road" | "place_ship" => Some(4),
        "move_robber" | "move_pirate" => Some(5),
        "steal" => Some(6),
        _ => None,
    }
}

/// Zählerindex inklusive der nur mit `--pimc-alle` angebotenen Aktionen. `art_index`
/// bleibt auf die sieben Bau- und Räuberarten beschränkt (Q-Netz-Merkmale).
fn zaehl_index(typ: &str) -> Option<usize> {
    match typ {
        "buy_dev" => Some(7),
        "end_turn" => Some(8),
        "bank_trade" => Some(9),
        _ => art_index(typ),
    }
}

/// Wie oft der Platzvergleich je Entscheidungsart zum Zug kam und den Bot übersteuerte.
/// Zählt threadsicher über alle Partien eines Arena-Laufs.
#[derive(Default)]
pub struct Zaehler {
    entscheidungen: [AtomicU64; 10],
    uebersteuerungen: [AtomicU64; 10],
}

impl Zaehler {
    fn erfasse(&self, typ: &str, uebersteuert: bool) {
        if let Some(i) = zaehl_index(typ) {
            self.entscheidungen[i].fetch_add(1, Ordering::Relaxed);
            if uebersteuert {
                self.uebersteuerungen[i].fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    pub fn als_json(&self) -> Value {
        let arten: Vec<Value> = ARTEN
            .iter()
            .enumerate()
            .map(|(i, art)| {
                serde_json::json!({
                    "art": art,
                    "entscheidungen": self.entscheidungen[i].load(Ordering::Relaxed),
                    "uebersteuerungen": self.uebersteuerungen[i].load(Ordering::Relaxed),
                })
            })
            .collect();
        serde_json::json!({ "arten": arten })
    }

    pub fn ausgeben(&self) {
        let mut gesamt = 0u64;
        let mut ueber = 0u64;
        for i in 0..ARTEN.len() {
            let e = self.entscheidungen[i].load(Ordering::Relaxed);
            let u = self.uebersteuerungen[i].load(Ordering::Relaxed);
            gesamt += e;
            ueber += u;
            if e > 0 {
                println!(
                    "PIMC {:<10} {:>8} Entscheidungen, {:>7} übersteuert ({:.1} %)",
                    ARTEN[i],
                    e,
                    u,
                    100.0 * u as f64 / e as f64
                );
            }
        }
        if gesamt > 0 {
            println!(
                "PIMC gesamt    {gesamt:>8} Entscheidungen, {ueber:>7} übersteuert ({:.1} %)",
                100.0 * ueber as f64 / gesamt as f64
            );
        }
    }
}

fn pips(n: Option<u32>) -> f64 {
    match n {
        Some(n) if n > 0 => 6.0 - (7.0 - n as f64).abs(),
        _ => 0.0,
    }
}

/// Hand eines Mitspielers so ziehen, dass Summe und sichere Karten stimmen.
fn hand_aus_wissen(w: [f64; 5], s: [f64; 5], h: u32, rng: &mut Rng) -> Hand {
    let mut counts = [0u32; 5];
    let mut rest = h as i64;
    for i in 0..5 {
        let n = s[i].floor().max(0.0) as u32;
        counts[i] = n;
        rest -= n as i64;
    }
    // Widersprüchliches Wissen: sicher ist nie mehr als die Hand fasst.
    if rest < 0 {
        let mut ueber = (-rest) as u32;
        while ueber > 0 {
            let i = (0..5)
                .filter(|i| counts[*i] > 0)
                .max_by(|a, b| counts[*a].cmp(&counts[*b]))
                .unwrap_or(0);
            counts[i] -= 1;
            ueber -= 1;
            rest += 1;
        }
    }
    let mut gew = [0.0f64; 5];
    for i in 0..5 {
        gew[i] = (w[i] - s[i]).max(0.0);
    }
    for _ in 0..rest.max(0) {
        let sum: f64 = gew.iter().sum();
        let mut x = rng.next_f64() * if sum > 0.0 { sum } else { 5.0 };
        let mut pick = 4;
        for i in 0..5 {
            let g = if sum > 0.0 { gew[i] } else { 1.0 };
            if x < g {
                pick = i;
                break;
            }
            x -= g;
        }
        counts[pick] += 1;
    }
    let mut hand = Hand::default();
    for (i, r) in RES.iter().enumerate() {
        hand.set(r, counts[i]);
    }
    hand
}

/// Plausible Welt: fremde Hände gemäß dem öffentlichen Kartenwissen neu ziehen.
fn determinisiere(game: &Game, pid: usize, seed: u32) -> Game {
    let mut g = game.clone();
    g.rnd = Arc::new(Mutex::new(Rng::seeded(seed)));
    g.lens = None;
    g.len_key = None;
    let mut rng = Rng::seeded(seed ^ 0x9E37_79B9);
    // Auch der Entwicklungskartenstapel ist verdeckt; seine Reihenfolge wird mitgezogen.
    if g.S.deck.len() > 1 {
        for i in (1..g.S.deck.len()).rev() {
            let j = rng.below(i + 1);
            g.S.deck.swap(i, j);
        }
    }
    for q in 0..g.S.players.len() {
        if q == pid {
            continue;
        }
        let h = game.hand_size(q);
        let w = game.S.wissen.hand.get(q).copied().unwrap_or([0.0; 5]);
        let s = game.S.wissen.sicher.get(q).copied().unwrap_or([0.0; 5]);
        g.S.players[q].hand = hand_aus_wissen(w, s, h, &mut rng);
    }
    g
}

/// Wert eines Räuberfelds ohne Kenntnis verdeckter Hände: Erträge der eigenen Bauten
/// negativ, die der Gegner gewichtet nach deren Siegpunkten.
fn raeuber_wert(game: &Game, pid: usize, hex: &str) -> f64 {
    let p = game.S.hexes.get(hex).map(|h| pips(h.n)).unwrap_or(0.0);
    crate::geom::hex_corners(hex)
        .iter()
        .filter_map(|v| game.S.verts.get(v))
        .filter(|b| b.p < game.S.players.len())
        .map(|b| {
            let mult = if b.k == "c" { 2.0 } else { 1.0 };
            p * mult
                * if b.p == pid {
                    -1.0
                } else {
                    (game.vp(b.p) as f64 + 1.0) / 10.0
                }
        })
        .sum()
}

/// Wert eines Piratenfelds: gegnerische Schiffe an den Kanten zählen, eigene negativ.
fn pirat_wert(game: &Game, pid: usize, hex: &str) -> f64 {
    crate::geom::hex_edges(hex)
        .iter()
        .filter_map(|e| game.S.edges.get(e))
        .filter(|b| b.k == "s" && b.p < game.S.players.len())
        .map(|b| {
            if b.p == pid {
                -3.0
            } else {
                2.0 * (game.vp(b.p) as f64 + 1.0)
            }
        })
        .sum()
}

/// Wert eines Stehlziels aus dem öffentlichen Kartenwissen: erwartete Karten, gewichtet
/// nach den Siegpunkten des Ziels (wer vorn liegt, dem schadet der Diebstahl mehr).
fn stehl_wert(game: &Game, q: usize) -> f64 {
    let w = game.S.wissen.hand.get(q).copied().unwrap_or([0.0; 5]);
    let sum: f64 = w.iter().sum();
    let n = if sum > 0.0 { sum } else { game.hand_size(q) as f64 };
    n * (game.vp(q) as f64 + 1.0)
}

/// Wie gut ist ein Platz ohne Kenntnis verdeckter Hände? Dient nur der Auswahl der
/// Kandidaten, nicht der Bewertung.
fn platz_wert(game: &Game, pid: usize, ort: &str, typ: &str) -> f64 {
    match typ {
        "build_settlement" | "place_settlement" | "build_city" => crate::geom::vert_hexes(ort)
            .iter()
            .filter_map(|h| game.S.hexes.get(h))
            .map(|h| pips(h.n))
            .sum(),
        "move_robber" => raeuber_wert(game, pid, ort),
        "move_pirate" => pirat_wert(game, pid, ort),
        _ => crate::geom::edge_verts(ort)
            .iter()
            .map(|v| {
                crate::geom::vert_hexes(v)
                    .iter()
                    .filter_map(|h| game.S.hexes.get(h))
                    .map(|h| pips(h.n))
                    .fold(0.0, f64::max)
            })
            .fold(0.0, f64::max),
    }
}

fn feld_und_schluessel(typ: &str) -> Option<(&'static str, &'static str)> {
    match typ {
        "build_settlement" | "place_settlement" => Some(("settlement", "v")),
        "build_city" => Some(("city", "v")),
        "build_road" | "place_road" => Some(("road", "e")),
        "build_ship" | "place_ship" => Some(("ship", "e")),
        "move_robber" => Some(("robber", "hex")),
        "move_pirate" => Some(("pirate", "hex")),
        "steal" => Some(("steal", "target")),
        _ => None,
    }
}

/// Kandidaten für den Vergleich: der Bot-Zug zuerst, dann die besten anderen Plätze.
fn kandidaten(
    game: &mut Game,
    pid: usize,
    aktion: &Value,
    max: usize,
    alle: bool,
    ohne: &[String],
) -> Vec<Value> {
    if max < 2 {
        return Vec::new();
    }
    if alle {
        return alle_kandidaten(game, pid, aktion, max, ohne);
    }
    let typ = match aktion.get("type").and_then(|x| x.as_str()) {
        Some(t) => t.to_string(),
        None => return Vec::new(),
    };
    let (feld, schluessel) = match feld_und_schluessel(&typ) {
        Some(x) => x,
        None => return Vec::new(),
    };
    let v = game.view(Some(pid));
    // Stehlziele sind Spielerindizes, keine Orts-Schlüssel.
    if typ == "steal" {
        let targets: Vec<u64> = v
            .get("legal")
            .and_then(|l| l.get("steal"))
            .and_then(|a| a.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_u64()).collect())
            .unwrap_or_default();
        let gewaehlt = aktion.get("target").and_then(|x| x.as_u64());
        let mut rest: Vec<u64> = targets.into_iter().filter(|t| Some(*t) != gewaehlt).collect();
        rest.sort_by(|a, b| {
            stehl_wert(game, *b as usize)
                .partial_cmp(&stehl_wert(game, *a as usize))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let mut out = vec![aktion.clone()];
        for t in rest.into_iter().take(max - 1) {
            let mut a = serde_json::Map::new();
            a.insert("type".into(), Value::from("steal"));
            a.insert("target".into(), Value::from(t));
            out.push(Value::Object(a));
        }
        return out;
    }
    let mut orte: Vec<String> = v
        .get("legal")
        .and_then(|l| l.get(feld))
        .and_then(|a| a.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
        .unwrap_or_default();
    let gewaehlt = aktion.get(schluessel).and_then(|x| x.as_str()).unwrap_or("");
    orte.retain(|x| x != gewaehlt);
    orte.sort_by(|a, b| {
        platz_wert(game, pid, b, &typ)
            .partial_cmp(&platz_wert(game, pid, a, &typ))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut out = vec![aktion.clone()];
    for ort in orte.into_iter().take(max - 1) {
        let mut a = serde_json::Map::new();
        a.insert("type".into(), Value::from(typ.clone()));
        a.insert(schluessel.into(), Value::from(ort));
        out.push(Value::Object(a));
    }
    out
}

/// Alle legalen Aktionen aus der Sicht: Ortswahlen je Bauart, in der Hauptphase dazu
/// Entwicklungskarte kaufen und Zug beenden. Schiffbewegung, Übernahme, Handel und das
/// Ausspielen von Entwicklungskarten sind hier noch nicht enthalten.
fn aktionen_aus_legal(legal: &Value, phase: &str) -> Vec<Value> {
    let setup = phase == "setup";
    let mut out = Vec::new();
    let orte = |feld: &str, typ: &str, schluessel: &str, out: &mut Vec<Value>| {
        if let Some(arr) = legal.get(feld).and_then(|x| x.as_array()) {
            for x in arr {
                if let Some(s) = x.as_str() {
                    let mut a = serde_json::Map::new();
                    a.insert("type".into(), Value::from(typ));
                    a.insert(schluessel.into(), Value::from(s));
                    out.push(Value::Object(a));
                }
            }
        }
    };
    if setup {
        orte("settlement", "place_settlement", "v", &mut out);
        orte("road", "place_road", "e", &mut out);
        orte("ship", "place_ship", "e", &mut out);
        return out;
    }
    orte("settlement", "build_settlement", "v", &mut out);
    orte("city", "build_city", "v", &mut out);
    orte("road", "build_road", "e", &mut out);
    orte("ship", "build_ship", "e", &mut out);
    orte("robber", "move_robber", "hex", &mut out);
    orte("pirate", "move_pirate", "hex", &mut out);
    if let Some(arr) = legal.get("steal").and_then(|x| x.as_array()) {
        for x in arr {
            if let Some(t) = x.as_u64() {
                let mut a = serde_json::Map::new();
                a.insert("type".into(), Value::from("steal"));
                a.insert("target".into(), Value::from(t));
                out.push(Value::Object(a));
            }
        }
    }
    // `end_turn` ist kein eigener Kandidat: Die Suche kann den Zug nur beenden, wenn der
    // Bot ihn ohnehin gewählt hat (Kandidat 0). Damit überstimmt sie das Zugende nur mit
    // echten Alternativen, nicht mit einer schlecht bewerteten Modellausgabe.
    let mut a = serde_json::Map::new();
    a.insert("type".into(), Value::from("buy_dev"));
    out.push(Value::Object(a));
    out
}

/// Alle legalen Banktauschaktionen: jede Ressource, die die Hand in Kurshöhe hergibt,
/// gegen jede Ressource, die die Bank vorrätig hat.
fn handel_aus_view(v: &Value) -> Vec<Value> {
    let mut out = Vec::new();
    let hand = v.get("me").and_then(|m| m.get("hand"));
    let rates = v.get("rates");
    let stock = v.get("bank").and_then(|b| b.get("stock"));
    let zahl = |o: Option<&Value>, k: &str| -> f64 {
        o.and_then(|x| x.get(k)).and_then(|x| x.as_f64()).unwrap_or(0.0)
    };
    for g in RES {
        let rate = rates
            .and_then(|r| r.get(g))
            .and_then(|x| x.as_f64())
            .unwrap_or(4.0);
        if rate <= 0.0 || zahl(hand, g) < rate {
            continue;
        }
        for w in RES {
            if w == g || zahl(stock, w) <= 0.0 {
                continue;
            }
            let mut a = serde_json::Map::new();
            a.insert("type".into(), Value::from("bank_trade"));
            a.insert("give".into(), Value::from(g));
            a.insert("get".into(), Value::from(w));
            out.push(Value::Object(a));
        }
    }
    out
}

/// Wert eines Kandidaten für die Reihenfolge, wenn mehr Aktionen als Plätze vorhanden sind.
fn aktion_wert(game: &Game, pid: usize, a: &Value) -> f64 {
    let typ = a.get("type").and_then(|x| x.as_str()).unwrap_or("");
    if typ == "steal" {
        let t = a.get("target").and_then(|x| x.as_u64()).unwrap_or(0) as usize;
        return stehl_wert(game, t);
    }
    if let Some((_, schluessel)) = feld_und_schluessel(typ) {
        let o = a.get(schluessel).and_then(|x| x.as_str()).unwrap_or("");
        return platz_wert(game, pid, o, typ);
    }
    0.0
}

/// Voller Regelraum: alle legalen Aktionen als Kandidaten. Der Bot-Zug bleibt zuerst;
/// ungültige Kandidaten (z. B. fehlende Ressourcen) scheiden bei der Bewertung aus.
fn ausgeschlossen(a: &Value, ohne: &[String]) -> bool {
    let typ = a.get("type").and_then(|x| x.as_str()).unwrap_or("");
    ohne.iter().any(|t| t == typ)
}

fn alle_kandidaten(
    game: &mut Game,
    pid: usize,
    aktion: &Value,
    max: usize,
    ohne: &[String],
) -> Vec<Value> {
    let v = game.view(Some(pid));
    let legal = v.get("legal").cloned().unwrap_or(Value::Null);
    let phase = game.S.phase.clone();
    let bot = aktion.to_string();
    let mut rest = aktionen_aus_legal(&legal, &phase);
    // Banktausch dient nur dem Abwurfschutz: Außerhalb der Abwurfgefahr ist er ein
    // Kartenverlust und kein guter Zug.
    let abwurf = game
        .hand_limit(pid)
        .map(|l| game.hand_size(pid) > l)
        .unwrap_or(false);
    if phase == "main" && abwurf {
        rest.extend(handel_aus_view(&v));
    }
    rest.retain(|a| a.to_string() != bot && !ausgeschlossen(a, ohne));
    rest.sort_by(|a, b| {
        aktion_wert(game, pid, b)
            .partial_cmp(&aktion_wert(game, pid, a))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut out = Vec::with_capacity(max.min(rest.len() + 1));
    out.push(aktion.clone());
    out.extend(rest.into_iter().take(max.saturating_sub(1)));
    out
}

/// Endwert im Ziel des Netzes. Höher ist immer besser; `rang` liefert wie das Training
/// `n + 1 - Rang` (Gleichstand = gleicher Rang).
fn endwert(g: &Game, pid: usize, ziel: &str) -> f64 {
    if ziel == "win" {
        return match g.S.winner {
            Some(w) if w == pid => 1.0,
            None => 0.5,
            _ => 0.0,
        };
    }
    let win = g.S.settings.win_points.max(1) as f64;
    let vp: Vec<f64> = (0..g.S.players.len())
        .map(|q| g.vp(q) as f64 + g.hidden_vp(q) as f64)
        .collect();
    if ziel == "vp" {
        return vp[pid] / win;
    }
    let besser = vp.iter().filter(|v| **v > vp[pid]).count();
    g.S.players.len() as f64 + 1.0 - (1 + besser) as f64
}

/// Bis zum nächsten Zugbeginn von `pid` spielen und dort bewerten. Jeder Platz spielt mit
/// seinen eigenen Parametern.
fn rolloute(
    mut g: Game,
    pid: usize,
    params: &[&BotParams],
    net: &Netz,
    seed: u32,
    max_aktionen: u32,
) -> f64 {
    let n = g.S.players.len();
    let rnd = Arc::new(Mutex::new(Rng::seeded(seed ^ 0x85EB_CA6B)));
    let mut now: i64 = 1_000_000;
    let mut weg = false;
    let mut zurueck = false;
    for _ in 0..max_aktionen {
        if g.S.phase == "ended" {
            break;
        }
        if g.S.phase == "main" {
            if g.S.turn != pid {
                weg = true;
            } else if weg && g.S.sbp.is_none() {
                zurueck = true;
                break;
            }
        }
        let mut changed = false;
        for q in 0..n {
            if g.S.phase == "ended" {
                break;
            }
            let p = params.get(q).copied().unwrap_or(params[0]);
            if let Ok(true) = bot_play_with(&mut g, q, None, &rnd, now, p) {
                changed = true;
            }
        }
        now += 800;
        if !changed {
            break;
        }
    }
    if g.S.phase == "ended" {
        return endwert(&g, pid, &net.ziel);
    }
    // Ohne Rückkehr zum eigenen Zugbeginn wäre die Bewertung außerhalb der Trainingslage.
    // Neutral ist bei `win` 0,5; bei `vp`/`rang` der Mittelwert des Trainingsziels, sonst
    // läge der Abbruch außerhalb der Zielskala (bei `rang` z. B. unter dem Minimum 1).
    if !zurueck {
        return if net.ziel == "win" { 0.5 } else { net.ziel_mittel };
    }
    g.wissen_vorbereiten();
    let v = g.view(Some(pid));
    let f = merkmale(&g, &v, pid, net.features);
    net.wert(&f)
}

/// Explizite Aktionsmerkmale für ein Q-Netz über (Zustand, Aktion): Art (7 One-hot),
/// bis zu drei Ziel-Hexe als (q, r) und das Stehlziel. Fest 14 Werte.
pub fn aktion_merkmale(aktion: &Value) -> Vec<f64> {
    let mut f = vec![0.0; 14];
    let typ = aktion.get("type").and_then(|x| x.as_str()).unwrap_or("");
    if let Some(art) = art_index(typ) {
        f[art] = 1.0;
    }
    if typ == "steal" {
        if let Some(t) = aktion.get("target").and_then(|x| x.as_u64()) {
            f[13] = t as f64;
        }
        return f;
    }
    let Some((_, schluessel)) = feld_und_schluessel(typ) else {
        return f;
    };
    let ort = aktion.get(schluessel).and_then(|x| x.as_str()).unwrap_or("");
    for (i, teil) in ort.split('|').take(3).enumerate() {
        let mut it = teil.split(',');
        let q = it.next().and_then(|x| x.trim().parse::<f64>().ok()).unwrap_or(0.0);
        let r = it.next().and_then(|x| x.trim().parse::<f64>().ok()).unwrap_or(0.0);
        f[7 + 2 * i] = q;
        f[7 + 2 * i + 1] = r;
    }
    f
}

/// Zustandsblock eines Q-Netzes: 239 (oder 183) Grundmerkmale plus 14 Aktionsmerkmale.
fn zustand_anzahl(q_merkmale: usize) -> usize {
    if q_merkmale >= 239 + 14 {
        239
    } else if q_merkmale >= BASIS + 14 {
        BASIS
    } else {
        q_merkmale
    }
}

/// Merkmale nach der Aktion auf dem echten Spiel plus Aktionsmerkmale. Das ist die
/// Eingabe für den direkten Modus und die Distillation: ein Forward-Pass statt Rollouts.
fn direkt_merkmale(
    game: &Game,
    pid: usize,
    aktion: &Value,
    zustand: usize,
    mit_aktion: bool,
) -> Option<Vec<f64>> {
    let mut probe = game.clone();
    probe.lens = None;
    probe.len_key = None;
    if probe.act(pid, aktion).is_err() {
        return None;
    }
    probe.wissen_vorbereiten();
    let vv = probe.view(Some(pid));
    let mut f = merkmale(&probe, &vv, pid, zustand);
    if mit_aktion {
        f.extend(aktion_merkmale(aktion));
    }
    Some(f)
}

fn wert_der_aktion(
    game: &Game,
    pid: usize,
    aktion: &Value,
    params: &[&BotParams],
    net: &Netz,
    konfig: &Konfig,
    seed: u32,
) -> Option<f64> {
    let mut summe = 0.0;
    for w in 0..konfig.welten.max(1) {
        let s = seed.wrapping_add((w as u32).wrapping_mul(0x9E37_79B9));
        let mut welt = determinisiere(game, pid, s);
        if welt.act(pid, aktion).is_err() {
            return None;
        }
        summe += rolloute(welt, pid, params, net, s, konfig.max_aktionen);
    }
    Some(summe / konfig.welten.max(1) as f64)
}

/// Einen Zug des wertgeführten Bots ausführen. Gibt wie `bot_play_with` zurück, ob eine
/// Aktion ausgeführt wurde.
pub fn zug(
    game: &mut Game,
    pid: usize,
    params: &[&BotParams],
    net: &Netz,
    net_bau: Option<&Netz>,
    rnd: &Arc<Mutex<Rng>>,
    now: i64,
    konfig: &Konfig,
    zaehler: &Zaehler,
    mut sammler: Option<&mut Vec<KandidatSample>>,
) -> Result<bool, GameError> {
    let meine = params.get(pid).copied().unwrap_or(params[0]);
    if game.S.phase != "setup" && game.S.phase != "main" {
        return Ok(false);
    }
    if game.pl(pid).left {
        return Ok(false);
    }
    // Reihenfolge wie in `bot_play_with`: Stil ziehen, bevor die Pflichtprüfung abbricht.
    if game.pl(pid).bot_style.is_none() && meine.style.is_none() {
        let s = draw_style(rnd);
        game.pl_mut(pid).bot_style = Some(s);
    }
    // Nur wenn dieser Platz gerade etwas tun muss, lohnt die Kopie für den Bot-Zug.
    let must = game.S.sbp.as_ref().and_then(|s| s.pid).unwrap_or(game.S.turn) == pid
        || game.S.pend.discard.contains_key(&pid)
        || game.S.pend.gold.contains_key(&pid)
        || game.S.trade.is_some();
    if !must {
        return Ok(false);
    }
    // Der normale Bot entscheidet auf einer Kopie und verbraucht dabei denselben
    // Zufallsstrom wie in der Kontrolle; seine Aktion wird danach auf dem echten Spiel
    // ausgeführt. So bleiben beide Arme bis zur ersten PIMC-Übersteuerung identisch.
    game.wissen_vorbereiten();
    let mut probe = game.clone();
    probe.lens = None;
    probe.len_key = None;
    nimm_letzte_aktion();
    let (ok, aktion) = {
        let _erfassung = erfasse_naechste_aktion();
        let r = bot_play_with(&mut probe, pid, None, rnd, now, meine)?;
        (r, nimm_letzte_aktion())
    };
    let aktion = match aktion {
        Some(a) => a,
        // Der einfache Testspieler (Stufe leicht/mittel) läuft ohne Erfassung.
        None if ok => return bot_play_with(game, pid, None, rnd, now, meine),
        // Der Bot wartet in diesem Schritt (z. B. auf Handelsantworten): nichts tun.
        None => return Ok(false),
    };
    game.pl_mut(pid).bm = probe.pl(pid).bm.clone();

    game.wissen_vorbereiten();
    let typ = aktion.get("type").and_then(|x| x.as_str()).unwrap_or("");
    if !konfig.alle && !konfig.bauten.erlaubt(typ) {
        game.act(pid, &aktion)?;
        return Ok(true);
    }
    let kandidaten = kandidaten(
        game,
        pid,
        &aktion,
        konfig.kandidaten,
        konfig.alle,
        &konfig.ohne,
    );
    if kandidaten.len() < 2 {
        game.act(pid, &aktion)?;
        return Ok(true);
    }
    // Aus dem Zustand abgeleitet, damit der Vergleich den echten Zufallsstrom nicht anfasst
    // und beide Arme dieselben Welten sehen.
    let seed = (game.S.turn_no as u32)
        .wrapping_mul(0x9E37_79B9)
        ^ (game.S.v as u32)
        ^ (pid as u32).wrapping_mul(0x85EB_CA6B);
    // Exportart über den erweiterten Index, damit auch `buy_dev` und `bank_trade` in den
    // Distillationsdaten landen. `aktion_merkmale` (Q-Netz) bleibt bei den sieben Arten.
    let art = zaehl_index(typ);
    let mut beste = (f64::NEG_INFINITY, 0usize);
    for (i, k) in kandidaten.iter().enumerate() {
        // Im Hybrid (`direkt_bauten`) entscheidet der Typ des Kandidaten, nicht der des
        // Bot-Zugs: Bauarten direkt, alles andere über Rollouts.
        let k_typ = k.get("type").and_then(|x| x.as_str()).unwrap_or("");
        let k_direkt = konfig.direkt
            || (konfig.direkt_bauten
                && matches!(
                    k_typ,
                    "build_settlement" | "build_city" | "build_road" | "build_ship"
                ));
        // Für den direkten Modus und den Distillations-Export werden die Merkmale nach der
        // Aktion auf dem echten Spiel berechnet; der PIMC-Wert kommt aus den Welten.
        // Im Hybrid ist `net` das Zustandsmodell für die Rollouts, `net_bau` das Q-Modell
        // für die direkten Bauentscheidungen. Ein Q-Modell liefert im Rollout zu viele
        // Merkmale, deshalb bleiben die Netze getrennt.
        let bewertung = if k_direkt { net_bau.unwrap_or(net) } else { net };
        let zustand = if k_direkt {
            zustand_anzahl(bewertung.features)
        } else {
            net.features
        };
        let mit_aktion = sammler.is_some() || bewertung.features > zustand;
        let direkt = if k_direkt || sammler.is_some() {
            direkt_merkmale(game, pid, k, zustand, mit_aktion)
        } else {
            None
        };
        let w = if k_direkt {
            direkt.as_ref().map(|f| bewertung.wert(f))
        } else {
            // Gleiche Welten für alle Kandidaten (Common Random Numbers), damit der
            // Vergleich nicht am Zufall der Stichprobe hängt.
            wert_der_aktion(game, pid, k, params, net, konfig, seed)
        };
        if let Some(w) = w {
            if let (Some(s), Some(art), Some(f)) = (sammler.as_deref_mut(), art, direkt.as_ref()) {
                s.push(KandidatSample {
                    pid,
                    turn: game.S.turn_no,
                    art,
                    kandidat: i as u32,
                    wert: w,
                    merkmale: f.clone(),
                });
            }
            if w > beste.0 {
                beste = (w, i);
            }
        }
    }
    let wahl = match beste.0.is_finite() {
        true => &kandidaten[beste.1],
        false => &aktion,
    };
    let gewaehlt = wahl.get("type").and_then(|x| x.as_str()).unwrap_or(typ);
    zaehler.erfasse(gewaehlt, beste.0.is_finite() && beste.1 != 0);
    game.act(pid, wahl)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hand_aus_wissen_haelt_summe_und_sichere_karten() {
        let mut rng = Rng::seeded(1);
        for _ in 0..200 {
            let h = hand_aus_wissen(
                [2.4, 1.2, 0.8, 0.3, 0.0],
                [1.0, 0.0, 0.0, 0.0, 0.0],
                7,
                &mut rng,
            );
            assert_eq!(h.sum(), 7);
            assert!(h.holz >= 1);
        }
    }

    #[test]
    fn widerspruechliches_wissen_wird_gekuerzt() {
        let mut rng = Rng::seeded(2);
        let h = hand_aus_wissen([5.0, 5.0, 0.0, 0.0, 0.0], [5.0, 5.0, 0.0, 0.0, 0.0], 3, &mut rng);
        assert_eq!(h.sum(), 3);
    }

    #[test]
    fn bauten_auswahl_liest_text() {
        let b = Bauten::aus_text("siedlung,stadt").unwrap();
        assert!(b.erlaubt("build_settlement"));
        assert!(b.erlaubt("build_city"));
        assert!(!b.erlaubt("build_road"));
        assert!(!b.erlaubt("trade_offer"));
        assert!(Bauten::aus_text("quatsch").is_err());
        assert!(Bauten::aus_text("").is_err());
        // Startaufstellung und Räuber sind eigene, abschaltbare Arten.
        assert!(!b.erlaubt("place_settlement"));
        assert!(!b.erlaubt("move_robber"));
        let a = Bauten::aus_text("aufbau,raeuber").unwrap();
        assert!(a.erlaubt("place_settlement"));
        assert!(a.erlaubt("place_road"));
        assert!(a.erlaubt("move_robber"));
        assert!(a.erlaubt("move_pirate"));
        assert!(!a.erlaubt("build_settlement"));
        assert!(!a.erlaubt("steal"));
        let s = Bauten::aus_text("stehlen").unwrap();
        assert!(s.erlaubt("steal"));
    }

    #[test]
    fn aktionen_aus_legal_enthaelt_alle_typen() {
        let legal = serde_json::json!({
            "settlement": ["1,2"], "city": [], "road": ["a|b"], "ship": ["c|d"],
            "robber": ["0,0"], "pirate": [], "steal": [1, 2]
        });
        let a = aktionen_aus_legal(&legal, "main");
        let typen: Vec<&str> = a
            .iter()
            .filter_map(|x| x.get("type").and_then(|t| t.as_str()))
            .collect();
        assert!(typen.contains(&"build_settlement"));
        assert!(typen.contains(&"build_road"));
        assert!(typen.contains(&"build_ship"));
        assert!(typen.contains(&"move_robber"));
        assert!(typen.contains(&"buy_dev"));
        assert!(!typen.contains(&"end_turn"));
        assert_eq!(typen.iter().filter(|t| **t == "steal").count(), 2);
        // Startaufstellung: place_* statt build_*, keine Karten/Zugende.
        let s = aktionen_aus_legal(&legal, "setup");
        let stypen: Vec<&str> = s
            .iter()
            .filter_map(|x| x.get("type").and_then(|t| t.as_str()))
            .collect();
        assert!(stypen.contains(&"place_settlement"));
        assert!(stypen.contains(&"place_road"));
        assert_eq!(stypen, vec!["place_settlement", "place_road", "place_ship"]);
    }

    #[test]
    fn zaehl_index_kennt_karte_und_zugende() {
        assert_eq!(zaehl_index("build_road"), Some(2));
        assert_eq!(zaehl_index("buy_dev"), Some(7));
        assert_eq!(zaehl_index("end_turn"), Some(8));
        assert_eq!(zaehl_index("bank_trade"), Some(9));
        assert_eq!(zaehl_index("unbekannt"), None);
    }

    #[test]
    fn handel_aus_view_baut_alle_gueltigen_tauschaktionen() {
        let v = serde_json::json!({
            "me": {"hand": {"holz": 4, "lehm": 0, "wolle": 0, "getreide": 0, "erz": 0}},
            "rates": {"holz": 4, "lehm": 4, "wolle": 4, "getreide": 4, "erz": 4},
            "bank": {"stock": {"holz": 5, "lehm": 5, "wolle": 5, "getreide": 5, "erz": 5}}
        });
        let a = handel_aus_view(&v);
        // Vier Holz reichen für einen Tausch gegen jede der vier anderen Ressourcen.
        assert_eq!(a.len(), 4);
        assert!(a
            .iter()
            .all(|x| x.get("type").and_then(|t| t.as_str()) == Some("bank_trade")));
        assert!(a
            .iter()
            .all(|x| x.get("give").and_then(|g| g.as_str()) == Some("holz")));
    }

    #[test]
    fn ausschluss_filtert_nur_die_genannten_aktionen() {
        let ohne = vec!["end_turn".to_string()];
        assert!(ausgeschlossen(
            &serde_json::json!({"type": "end_turn"}),
            &ohne
        ));
        assert!(!ausgeschlossen(
            &serde_json::json!({"type": "buy_dev"}),
            &ohne
        ));
    }
}
