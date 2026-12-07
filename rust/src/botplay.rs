// Bot-Spieler mit Strategie – Portierung von server/botplay.js.
// Drei Persönlichkeiten (Baumeister, Händler, Ritter) auf einer gemeinsamen Bewertungslogik.
// Bots nutzen nur öffentliche Informationen (Sicht), nie fremde Handkarten.
use std::cell::RefCell;
use std::sync::{Arc, Mutex, OnceLock};

use indexmap::{IndexMap, IndexSet};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::game::{cost_map, Game, GameError};
use crate::geom;
use crate::model::BotMemory;
use crate::rng::Rng;
use crate::rules::{terrain_res, RES};

struct Persona {
    res_w: [f64; 5],
    var_w: f64,
    port_w: f64,
    exp_w: f64,
    goals: [&'static str; 4],
    edge_min: f64,
    road_lust: bool,
    offers: u32,
    knight: &'static str,
    trust: bool,
    /// Wert einer Entwicklungskarte als Ziel (Stadt/Siedlung ≈ 1,4–1,7).
    dev_val: f64,
    /// Vorliebe je Ziel in der Reihenfolge von `goals`.
    goal_pref: [f64; 4],
    /// Nutzen des Kartenkaufs gegenüber Stadt (10) und Siedlung (9).
    dev_buy: f64,
}

/// Eine Grundstil-Vorlage, wie sie in der Arena als Parameterdatei steht.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PersonaParams {
    pub res_w: [f64; 5],
    pub var_w: f64,
    pub port_w: f64,
    pub exp_w: f64,
    /// Ziele in Vorliebe-Reihenfolge: settlement, city, dev, road.
    pub goals: [String; 4],
    pub edge_min: f64,
    pub road_lust: bool,
    pub offers: u32,
    pub knight: String,
    pub trust: bool,
    pub dev_val: f64,
    /// Vorliebe je Ziel in der Reihenfolge von `goals`.
    pub goal_pref: [f64; 4],
    pub dev_buy: f64,
}

/// Stellschrauben der Strategie. Die Standardwerte sind die getunten Werte aus
/// `bot-params.json`; die Arena kann je Platz eine eigene Datei laden (`typ@datei.json`).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BotParams {
    /// Grundstile in der Reihenfolge Baumeister, Händler, Ritter (siehe `bot-params.json`).
    pub personas: [PersonaParams; 3],
    /// Fester Stil für Arena-Kandidaten; None = je Partie würfeln (Standard-Bot).
    pub style: Option<[f64; 3]>,
    pub setup_zufall: f64,
    pub lage_zufall: f64,
    /// Zufallsanteil der Stufe leicht (Wahrscheinlichkeit für den einfachen Testspieler).
    pub noise_leicht: f64,
    /// Zufallsanteil der Stufe mittel.
    pub noise_mittel: f64,
    pub nutzen_neben: f64,
    pub goal_wait: f64,
    pub trade_gain: f64,
    pub trade_loss: f64,
    pub trade_net: f64,
    pub trade_harm: f64,
    pub trade_behind: f64,
    pub offer_net: f64,
    pub offer_gain: f64,
    pub offer_loss: f64,
    pub robber_own: f64,
    pub robber_lead: f64,
    pub robber_cards: f64,
    /// Raubziel nach dem öffentlichen Kartenwissen wählen statt nur nach der Kartenzahl.
    pub raub_wissen: bool,
    pub road_chase: f64,
    pub road_val: f64,
    pub road_factor: f64,
    pub vscore_fresh: f64,
    pub vscore_fresh_below: f64,
    pub vscore_gold: f64,
    pub harbor_any: f64,
    pub harbor_same: f64,
    pub exp_factor: f64,
    pub city_base: f64,
    pub settlement_base: f64,
    /// Gewicht, mit dem ein durch die eigene Siedlung blockierter Gegnerplatz zählt.
    pub deny_w: f64,
    /// Aufwertung für eine Siedlung auf einer neuen Insel (Inselpunkte).
    #[serde(default)]
    pub island_w: f64,
    /// Aufwertung für Straßen/Schiffe, die Nebel aufdecken.
    #[serde(default)]
    pub discover_w: f64,
    /// Aufwertung für Straßen/Schiffe, die einem Gegner eine Routenverlängerung wegnehmen.
    #[serde(default)]
    pub block_route_w: f64,
    /// Aufwertung für Siedlungen, die einem Gegner fehlende Ressourcen wegnehmen.
    #[serde(default)]
    pub deny_res_w: f64,
}

impl Default for BotParams {
    fn default() -> Self {
        // Getunte Werte aus `bot-params.json`; sie werden beim Bauen eingebettet, damit der
        // Server keine Datei zur Laufzeit braucht. `style` steuert nur die Arena:
        // der Server würfelt den Spielstil je Partie.
        let mut p: BotParams = serde_json::from_str(include_str!("bot-params.json"))
            .expect("bot-params.json ist ungültig");
        p.style = None;
        p
    }
}

/// Zielname aus einer Parameterdatei auf den bekannten Bezeichner abbilden.
fn goal_static(s: &str) -> &'static str {
    match s {
        "city" => "city",
        "dev" => "dev",
        "road" => "road",
        _ => "settlement",
    }
}

/// Stil aus einer Mischung der Grundstile: Zahlen werden überblendet, Ja/Nein-Eigenschaften
/// entscheidet die Mehrheit, die Zielvorlieben werden gemischt und danach sortiert.
fn persona_mix(w: &[f64; 3], params: &BotParams) -> Persona {
    let ps = &params.personas;
    let b = |f: &dyn Fn(&PersonaParams) -> f64| -> f64 { (0..3).map(|i| w[i] * f(&ps[i])).sum() };
    let mut res_w = [0.0; 5];
    for (j, x) in res_w.iter_mut().enumerate() {
        *x = b(&|p| p.res_w[j]);
    }
    let mut goals: Vec<(&'static str, f64)> = ["settlement", "city", "dev", "road"]
        .iter()
        .map(|g| {
            let pref = b(&|p| {
                let idx = p.goals.iter().position(|x| x.as_str() == *g).unwrap_or(3);
                p.goal_pref[idx]
            });
            (goal_static(g), pref)
        })
        .collect();
    goals.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    Persona {
        res_w,
        var_w: b(&|p| p.var_w),
        port_w: b(&|p| p.port_w),
        exp_w: b(&|p| p.exp_w),
        goals: [goals[0].0, goals[1].0, goals[2].0, goals[3].0],
        edge_min: b(&|p| p.edge_min),
        road_lust: b(&|p| if p.road_lust { 1.0 } else { 0.0 }) >= 0.5,
        offers: b(&|p| p.offers as f64).round() as u32,
        knight: if b(&|p| if p.knight == "immer" { 1.0 } else { 0.0 }) >= 0.5 { "immer" } else { "bedarf" },
        trust: b(&|p| if p.trust { 1.0 } else { 0.0 }) >= 0.5,
        dev_val: b(&|p| p.dev_val),
        goal_pref: [goals[0].1, goals[1].1, goals[2].1, goals[3].1],
        dev_buy: b(&|p| p.dev_buy),
    }
}

/// Zufällige Mischung (gleichverteilt auf dem Simplex).
pub fn draw_style(rnd: &Arc<Mutex<Rng>>) -> [f64; 3] {
    let mut e = [0.0; 3];
    for x in e.iter_mut() {
        *x = -(1.0 - r(rnd)).max(1e-12).ln();
    }
    let s: f64 = e.iter().sum();
    [e[0] / s, e[1] / s, e[2] / s]
}

fn pips(n: Option<u32>) -> f64 {
    match n {
        Some(n) if n > 0 => {
            let d = 7f64 - n as f64;
            6.0 - d.abs()
        }
        _ => 0.0,
    }
}
fn r(rnd: &Arc<Mutex<Rng>>) -> f64 {
    rnd.lock().unwrap().next_f64()
}
fn hget(h: &Value, r: &str) -> f64 {
    h.get(r).and_then(|v| v.as_f64()).unwrap_or(0.0)
}
fn total(h: &Value) -> f64 {
    RES.iter().map(|r| hget(h, r)).sum()
}
fn num(v: &Value, k: &str) -> f64 {
    v.get(k).and_then(|x| x.as_f64()).unwrap_or(0.0)
}
fn num_or_null(v: &Value, k: &str) -> Option<f64> {
    v.get(k).and_then(|x| x.as_f64())
}
fn sarr(m: &serde_json::Map<String, Value>, k: &str) -> Vec<String> {
    m.get(k)
        .and_then(|x| x.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
        .unwrap_or_default()
}
fn narr(m: &serde_json::Map<String, Value>, k: &str) -> Vec<usize> {
    m.get(k)
        .and_then(|x| x.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_u64().map(|n| n as usize)).collect())
        .unwrap_or_default()
}
fn obj<'a>(v: &'a Value, k: &str) -> &'a serde_json::Map<String, Value> {
    v.get(k).and_then(|x| x.as_object()).unwrap()
}
fn opt_obj<'a>(v: &'a Value, k: &str) -> Option<&'a serde_json::Map<String, Value>> {
    v.get(k).and_then(|x| x.as_object())
}
fn best_of<T: Clone>(arr: &[T], f: impl Fn(&T) -> f64) -> Option<T> {
    let mut best = None;
    let mut bs = f64::NEG_INFINITY;
    for x in arr {
        let s = f(x);
        if s > bs {
            bs = s;
            best = Some(x.clone());
        }
    }
    best
}
fn commit(game: &mut Game, pid: usize, bm: &BotMemory) {
    game.pl_mut(pid).bm = Some(bm.clone());
}

thread_local! {
    /// Letzte vom Strategie-Bot gewählte Aktion (für den wertgeführten Bot).
    static LETZTE_AKTION: RefCell<Option<Value>> = const { RefCell::new(None) };
    /// Nur erfassen, nicht ausführen (Probe für den wertgeführten Bot).
    static NUR_ERFASSEN: RefCell<bool> = const { RefCell::new(false) };
}

/// Die zuletzt vom Strategie-Bot gewählte Aktion abholen (und den Merker leeren).
pub fn nimm_letzte_aktion() -> Option<Value> {
    LETZTE_AKTION.with(|c| c.borrow_mut().take())
}

/// Schaltet den Bot in den Nur-Erfassen-Modus: `act` merkt sich die Aktion, führt sie aber
/// nicht aus. Der Wächter stellt den Normalbetrieb beim Verlassen wieder her.
pub struct Erfassung;

impl Drop for Erfassung {
    fn drop(&mut self) {
        NUR_ERFASSEN.with(|f| *f.borrow_mut() = false);
    }
}

pub fn erfasse_naechste_aktion() -> Erfassung {
    NUR_ERFASSEN.with(|f| *f.borrow_mut() = true);
    Erfassung
}

fn act(game: &mut Game, pid: usize, bm: &BotMemory, a: Value) -> Result<bool, GameError> {
    LETZTE_AKTION.with(|c| *c.borrow_mut() = Some(a.clone()));
    commit(game, pid, bm);
    if NUR_ERFASSEN.with(|f| *f.borrow()) {
        return Ok(true);
    }
    game.act(pid, &a)?;
    Ok(true)
}

/// Wie `act`, aber ohne `bm` zu sichern (Handelsbestätigung setzt das Gedächtnis nicht neu).
fn act_ohne_commit(game: &mut Game, pid: usize, a: Value) -> Result<bool, GameError> {
    LETZTE_AKTION.with(|c| *c.borrow_mut() = Some(a.clone()));
    if NUR_ERFASSEN.with(|f| *f.borrow()) {
        return Ok(true);
    }
    game.act(pid, &a)?;
    Ok(true)
}

/// Standardparameter einmal aufbauen; der Bot-Takt ruft `bot_play` sonst vielfach je Sekunde.
fn default_params() -> &'static BotParams {
    static DEFAULTS: OnceLock<BotParams> = OnceLock::new();
    DEFAULTS.get_or_init(BotParams::default)
}

pub fn bot_play(
    game: &mut Game,
    pid: usize,
    as_kind: Option<&str>,
    rnd: &Arc<Mutex<Rng>>,
    now: i64,
) -> Result<bool, GameError> {
    bot_play_with(game, pid, as_kind, rnd, now, default_params())
}

/// Wie `bot_play`, aber mit eigenen Strategieparametern (Arena-Tuning, Champion-Gegner).
pub fn bot_play_with(
    game: &mut Game,
    pid: usize,
    as_kind: Option<&str>,
    rnd: &Arc<Mutex<Rng>>,
    now: i64,
    params: &BotParams,
) -> Result<bool, GameError> {
    let (kind, left) = {
        let pl = match game.S.players.get(pid) {
            Some(p) => p,
            None => return Ok(false),
        };
        (pl.bot.clone().or_else(|| as_kind.map(|s| s.to_string())), pl.left)
    };
    // Nur Bots spielen (der Schlüssel wählt Name und Avatar; der Stil wird je Partie gewürfelt).
    if kind.is_none() || left {
        return Ok(false);
    }
    if game.S.phase != "setup" && game.S.phase != "main" {
        return Ok(false);
    }
    // Der Stil wird beim ersten Aufruf gewürfelt (der Test erwartet das unabhängig vom Zug);
    // ein Arena-Kandidat bringt seinen Stil fest mit.
    let style = match params.style {
        Some(s) => s,
        None => match game.pl(pid).bot_style {
            Some(s) => s,
            None => {
                let s = draw_style(rnd);
                game.pl_mut(pid).bot_style = Some(s);
                s
            }
        },
    };
    // Pflichtprüfung früh: In fremden Zügen ohne offenes Angebot gibt es nichts zu tun.
    // Das spart Sichtaufbau und Bewertung im Bot-Takt des Servers und in der Arena.
    let must = game.S.sbp.as_ref().and_then(|s| s.pid).unwrap_or(game.S.turn) == pid
        || game.S.pend.discard.contains_key(&pid)
        || game.S.pend.gold.contains_key(&pid)
        || game.S.trade.is_some();
    if !must {
        return Ok(false);
    }
    // Bot-Stärke: auf leicht/mittel trifft ein Teil der Entscheidungen der einfache Testspieler (bot.rs).
    let noise = match game.pl(pid).bot_level.as_deref().unwrap_or("stark") {
        "leicht" => params.noise_leicht,
        "mittel" => params.noise_mittel,
        _ => 0.0,
    };
    if noise > 0.0 && r(rnd) < noise {
        return crate::bot::bot_act(game, pid, rnd, false);
    }
    // Öffentliches Kartenwissen auf die aktuellen Handkartenzahlen bringen und als
    // Momentaufnahme sichern (die eigenen Entscheidungen ändern es innerhalb dieses Aufrufs nicht).
    game.wissen_vorbereiten();
    let gelernt: Vec<[f64; 5]> = game.S.wissen.hand.clone();
    let v = game.view(Some(pid));
    let win = num(&v, "winPoints");
    let turn_no = game.S.turn_no;
    let mut bm = game.pl(pid).bm.clone().unwrap_or_default();
    if bm.turn != turn_no {
        bm = BotMemory { turn: turn_no, bank: 0, offers: 0, offer_at: 0, tried: Vec::new() };
    }

    // ---------- Bewertung ----------
    let verts = obj(&v, "verts").clone();
    let mine_v: Vec<String> = verts
        .iter()
        .filter(|(_, b)| num(b, "p") as usize == pid)
        .map(|(k, _)| k.clone())
        .collect();
    let mut prod: IndexMap<String, f64> = RES.iter().map(|r| (r.to_string(), 0.0)).collect();
    for k in &mine_v {
        let city = verts.get(k).map(|b| b.get("k").and_then(|x| x.as_str()) == Some("c")).unwrap_or(false);
        for h in geom::vert_hexes(k) {
            if let Some(x) = game.S.hexes.get(&h) {
                if let Some(r) = terrain_res(&x.t) {
                    *prod.get_mut(r).unwrap() += pips(x.n) * if city { 2.0 } else { 1.0 };
                }
            }
        }
    }
    let has_res: IndexSet<String> = RES
        .iter()
        .filter(|r| prod.get(**r).copied().unwrap_or(0.0) > 0.0)
        .map(|r| r.to_string())
        .collect();
    // Öffentliche Erträge aller Spieler (für die Einschätzung, wem eine Karte hilft).
    let prod_all: Vec<[f64; 5]> = (0..game.S.players.len())
        .map(|q| {
            let mut out = [0.0; 5];
            for (k, b) in &game.S.verts {
                if b.p != q {
                    continue;
                }
                let mult = if b.k == "c" { 2.0 } else { 1.0 };
                for h in geom::vert_hexes(k) {
                    let hx = match game.S.hexes.get(&h) {
                        Some(hx) => hx,
                        None => continue,
                    };
                    if let Some(r) = terrain_res(&hx.t) {
                        let i = RES.iter().position(|x| *x == r).unwrap_or(0);
                        out[i] += pips(hx.n) * mult;
                    } else if hx.t == "gold" {
                        for x in out.iter_mut() {
                            *x += pips(hx.n) * mult / 5.0;
                        }
                    }
                }
            }
            out
        })
        .collect();
    let my_gold = mine_v.iter().any(|k| {
        geom::vert_hexes(k)
            .iter()
            .any(|h| game.S.hexes.get(h).map(|x| x.t == "gold").unwrap_or(false))
    });
    let mut harbor_at: IndexMap<String, String> = IndexMap::new();
    for (e, h) in &game.S.harbors {
        for x in geom::edge_verts(e) {
            harbor_at.insert(x, h.kind.clone());
        }
    }
    // Spielstil aus der Lage: Im Aufbau neutral mit dem gewürfelten Anteil, danach aus den eigenen
    // Erträgen, Häfen und Ausbaumöglichkeiten. Ein Zufallsanteil je Partie bleibt, damit zwei Bots
    // in gleicher Lage nicht gleich spielen. Reihenfolge wie `personas`: Baumeister, Händler, Ritter.
    let pr = |r: &str| prod.get(r).copied().unwrap_or(0.0);
    let p = if let Some(s) = params.style {
        // Arena-Kandidat: fester Stil, keine Lage- oder Zufallsmischung.
        persona_mix(&s, params)
    } else if game.S.phase == "setup" || mine_v.is_empty() {
        let a = params.setup_zufall;
        persona_mix(
            &[
                (1.0 - a) / 3.0 + a * style[0],
                (1.0 - a) / 3.0 + a * style[1],
                (1.0 - a) / 3.0 + a * style[2],
            ],
            params,
        )
    } else {
        let left = game.left(pid);
        let legal_v = obj(&v, "legal");
        let room = if left.settlement <= 0 {
            0.0
        } else if !sarr(legal_v, "settlement").is_empty() {
            4.0
        } else if !sarr(legal_v, "road").is_empty() || !sarr(legal_v, "ship").is_empty() {
            2.0
        } else {
            0.0
        };
        let bau = pr("holz") + pr("lehm") + room;
        let ritter = pr("erz") + pr("getreide") + 0.5 * pr("wolle");
        let mut port = 0.0;
        for k in &mine_v {
            match harbor_at.get(k).map(|s| s.as_str()) {
                Some("any") => port += 3.0,
                Some(r) => port += 0.6 * pr(r),
                None => {}
            }
        }
        let mean = RES.iter().map(|r| pr(r)).sum::<f64>() / RES.len() as f64;
        let top = RES.iter().map(|r| pr(r)).fold(0.0, f64::max);
        let handel = port + 0.5 * (top - mean);
        let situ = [bau.max(0.5), handel.max(0.5), ritter.max(0.5)];
        let sum: f64 = situ.iter().sum();
        let a = params.lage_zufall;
        persona_mix(
            &[
                (1.0 - a) * situ[0] / sum + a * style[0],
                (1.0 - a) * situ[1] / sum + a * style[1],
                (1.0 - a) * situ[2] / sum + a * style[2],
            ],
            params,
        )
    };
    let hand = v.get("me").and_then(|m| m.get("hand")).cloned().unwrap_or_else(|| Value::Object(Default::default()));
    let stock = |r: &str| -> f64 {
        v.get("bank")
            .and_then(|b| b.get("stock"))
            .and_then(|s| s.get(r))
            .and_then(|x| x.as_f64())
            .unwrap_or(0.0)
    };
    let free_spot = |game: &Game, x: &str| -> bool {
        !game.S.verts.contains_key(x) && game.distance_ok(x) && game.vert_touches_land(x)
    };
    // Bewertung eines Bauplatzes bei gegebener eigener Produktion (für die Paarwahl im Aufbau).
    let vscore_with = |game: &Game,
                       x: &str,
                       prod: &IndexMap<String, f64>,
                       has_res: &IndexSet<String>,
                       my_gold: bool|
     -> f64 {
        let mut val = 0.0;
        let mut res: IndexSet<String> = IndexSet::new();
        let mut mypips: IndexMap<String, f64> = prod.clone();
        for h in geom::vert_hexes(x) {
            let hx = match game.S.hexes.get(&h) {
                Some(h) => h,
                None => continue,
            };
            if let Some(rr) = terrain_res(&hx.t) {
                let pp = pips(hx.n);
                let idx = RES.iter().position(|r| *r == rr).unwrap();
                let sc = pp
                    * p.res_w[idx]
                    * if prod.get(rr).copied().unwrap_or(0.0) < params.vscore_fresh_below {
                        params.vscore_fresh
                    } else {
                        1.0
                    };
                val += sc;
                res.insert(rr.to_string());
                *mypips.get_mut(rr).unwrap() += pp;
            } else if hx.t == "gold" {
                val += pips(hx.n) * params.vscore_gold;
                res.insert("gold".to_string());
            }
        }
        let fresh = res
            .iter()
            .filter(|r| if r.as_str() == "gold" { !my_gold } else { !has_res.contains(*r) })
            .count() as f64;
        val += p.var_w * fresh;
        if let Some(hk) = harbor_at.get(x) {
            val += p.port_w
                * if hk == "any" {
                    params.harbor_any
                } else {
                    params.harbor_same * mypips.get(hk).copied().unwrap_or(0.0)
                };
        }
        val += p.exp_w
            * params.exp_factor
            * geom::vert_neighbors(x)
                .iter()
                .filter(|n| !game.S.verts.contains_key(*n) && game.vert_touches_land(n))
                .count() as f64;
        if params.island_w != 0.0 {
            val += params.island_w * crate::strategie::island_wert(game, pid, x);
        }
        if params.deny_res_w != 0.0 {
            val += params.deny_res_w * crate::strategie::deny_res_wert(game, pid, x, &prod_all, win);
        }
        val
    };
    let vscore = |game: &Game, x: &str| -> f64 { vscore_with(game, x, &prod, &has_res, my_gold) };
    let far_ends = |e: &str, from: &str| -> Vec<String> {
        geom::edge_verts(e).into_iter().filter(|x| x != from).collect()
    };
    // Einmal je Entscheidung: Wie viel Route würde ein Gegner gewinnen, wenn er diese
    // freie Kante bekäme? Solche Kanten sind als eigene Straße/Schiff besonders wertvoll.
    let mut deny_cache: IndexMap<String, f64> = IndexMap::new();
    if params.block_route_w > 0.0 && game.S.phase == "main" {
        for kind in ["r", "s"] {
            for e in game.path_spots(pid, kind) {
                let w = crate::strategie::route_deny_wert(game, pid, &e);
                if w > 0.0 {
                    deny_cache.insert(e, w);
                }
            }
        }
    }
    let edge_value = |game: &Game, e: &str| -> f64 {
        let mut best: f64 = 0.0;
        for x in geom::edge_verts(e) {
            if game.S.verts.contains_key(&x) {
                continue;
            }
            let mut s = if free_spot(game, &x) { vscore(game, &x) * 0.5 } else { 0.0 };
            for n in geom::vert_neighbors(&x) {
                if free_spot(game, &n) && !game.S.verts.contains_key(&x) {
                    s = s.max(vscore(game, &n) * 0.3);
                }
            }
            best = best.max(s);
        }
        let mut extra = 0.0;
        if params.discover_w != 0.0 {
            extra += params.discover_w * crate::strategie::entdeckung_wert(game, e);
        }
        if params.block_route_w != 0.0 {
            extra += params.block_route_w * deny_cache.get(e).copied().unwrap_or(0.0);
        }
        best + extra
    };

    // ---------- Pflichten ----------
    let legal = obj(&v, "legal").clone();
    let left_fig = game.left(pid);
    let step = v.get("step").and_then(|s| s.as_str()).unwrap_or("").to_string();
    // Ziel nach Bauzeit: Würfe bis bezahlbar (eigene Erträge, Überschuss über die Bank),
    // gewichtet mit dem Wert des Ziels und der Vorliebe der Persönlichkeit.
    let rates_v = obj(&v, "rates").clone();
    let rate_of = |r: &str| -> f64 { rates_v.get(r).and_then(|x| x.as_f64()).unwrap_or(4.0) };
    let eta = |need: &IndexMap<String, u32>| -> f64 {
        for t in 0..=40 {
            let tf = t as f64;
            let (mut missing, mut tradable) = (0.0, 0.0);
            for r in RES {
                let have = hget(&hand, r) + prod.get(r).copied().unwrap_or(0.0) / 36.0 * tf;
                let n = need.get(r).copied().unwrap_or(0) as f64;
                if have < n {
                    missing += n - have;
                } else {
                    tradable += ((have - n) / rate_of(r)).floor();
                }
            }
            if missing <= tradable + 1e-9 {
                return tf;
            }
        }
        40.0
    };
    let pick_goal = |game: &Game| -> Option<(&'static str, IndexMap<String, u32>)> {
        let spots_l = sarr(&legal, "settlement");
        let spots = !spots_l.is_empty() && left_fig.settlement > 0;
        let mut best: Option<(&'static str, f64)> = None;
        for (i, g) in p.goals.iter().enumerate() {
            let value = match *g {
                "settlement" if spots => {
                    1.0 + 0.04 * spots_l.iter().map(|x| vscore(game, x)).fold(0.0, f64::max)
                }
                "city" if left_fig.city > 0 && !sarr(&legal, "city").is_empty() => {
                    let pp = sarr(&legal, "city")
                        .iter()
                        .map(|x| {
                            geom::vert_hexes(x)
                                .iter()
                                .filter_map(|h| game.S.hexes.get(h))
                                .filter(|h| terrain_res(&h.t).is_some())
                                .map(|h| pips(h.n))
                                .sum::<f64>()
                        })
                        .fold(0.0, f64::max);
                    1.0 + 0.04 * pp
                }
                "dev" if v.get("bank").and_then(|b| b.get("dev")).and_then(|x| x.as_f64()).unwrap_or(0.0) > 0.0 => p.dev_val,
                "road" if !spots && left_fig.road > 0 && !sarr(&legal, "road").is_empty() => {
                    0.4 + 0.03 * sarr(&legal, "road").iter().map(|e| edge_value(game, e)).fold(0.0, f64::max)
                }
                _ => continue,
            };
            let pref = p.goal_pref[i];
            let sc = value * pref / (eta(&cost_map(g)) + params.goal_wait);
            if best.map(|b| sc > b.1).unwrap_or(true) {
                best = Some((*g, sc));
            }
        }
        best.map(|(g, _)| (g, cost_map(g)))
    };
    let goal = pick_goal(game);
    let keep_need = |goal: &Option<(&'static str, IndexMap<String, u32>)>| -> IndexMap<String, u32> {
        goal.as_ref().map(|(_, c)| c.clone()).unwrap_or_default()
    };

    // ---------- Handelsbewertung über alle Richtungen ----------
    // Statt nur das aktuelle Bauziel zu verfolgen, bewerten die Bots jedes sinnvolle Ziel:
    // Siedlung, Stadt, Entwicklungskarte, Straße und Schiff. Der Nutzen einer Hand ist der
    // Fortschritt des besten Ziels plus 15 % der übrigen – so hilft ein Tausch auch
    // dann, wenn er in eine andere Richtung führt.
    let pref_of = |kind: &str| -> f64 {
        p.goals
            .iter()
            .position(|g| *g == kind)
            .map(|i| p.goal_pref[i])
            .unwrap_or(0.85)
    };
    let mut projekte: Vec<(f64, IndexMap<String, u32>)> = Vec::new();
    let spots_all = sarr(&legal, "settlement");
    if left_fig.settlement > 0 && !spots_all.is_empty() {
        let bv = spots_all.iter().map(|x| vscore(game, x)).fold(0.0, f64::max);
        let val = params.settlement_base + 0.05 * bv;
        let cost = cost_map("settlement");
        projekte.push((val * pref_of("settlement") / (eta(&cost) + params.goal_wait), cost));
    }
    if left_fig.city > 0 && !sarr(&legal, "city").is_empty() {
        let pp = sarr(&legal, "city")
            .iter()
            .map(|x| {
                geom::vert_hexes(x)
                    .iter()
                    .filter_map(|h| game.S.hexes.get(h))
                    .filter(|h| terrain_res(&h.t).is_some())
                    .map(|h| pips(h.n))
                    .sum::<f64>()
            })
            .fold(0.0, f64::max);
        let val = params.city_base + 0.04 * pp;
        let cost = cost_map("city");
        projekte.push((val * pref_of("city") / (eta(&cost) + params.goal_wait), cost));
    }
    if v.get("bank").and_then(|b| b.get("dev")).and_then(|x| x.as_f64()).unwrap_or(0.0) > 0.0 {
        let cost = cost_map("dev");
        projekte.push((p.dev_buy * pref_of("dev") / (eta(&cost) + params.goal_wait), cost));
    }
    if left_fig.road > 0 && !sarr(&legal, "road").is_empty() {
        let be = sarr(&legal, "road").iter().map(|e| edge_value(game, e)).fold(0.0, f64::max);
        let val = params.road_val + params.road_factor * be;
        let cost = cost_map("road");
        projekte.push((val * pref_of("road") / (eta(&cost) + params.goal_wait), cost));
    }
    if left_fig.ship > 0 && !sarr(&legal, "ship").is_empty() {
        let be = sarr(&legal, "ship").iter().map(|e| edge_value(game, e)).fold(0.0, f64::max);
        let val = 1.6 + 0.24 * be;
        let cost = cost_map("ship");
        projekte.push((val * pref_of("ship") / (eta(&cost) + params.goal_wait), cost));
    }
    let hand_f: IndexMap<String, f64> = RES.iter().map(|r| (r.to_string(), hget(&hand, r))).collect();
    let nutzen = |cards: &IndexMap<String, f64>| -> f64 {
        let mut vals: Vec<f64> = projekte
            .iter()
            .map(|(sc, cost)| {
                let total: f64 = cost.values().map(|n| *n as f64).sum();
                if total <= 0.0 {
                    return 0.0;
                }
                let covered: f64 = cost
                    .iter()
                    .map(|(r, n)| (*n as f64).min(cards.get(r).copied().unwrap_or(0.0)))
                    .sum();
                sc * covered / total
            })
            .collect();
        vals.sort_by(|a, b| b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal));
        vals.first().copied().unwrap_or(0.0) + params.nutzen_neben * vals.iter().skip(1).sum::<f64>()
    };
    let nutzen_jetzt = nutzen(&hand_f);
    let nutzen_mit = |plus: &IndexMap<String, u32>, minus: &IndexMap<String, u32>| -> f64 {
        let mut c = hand_f.clone();
        for (r, n) in plus {
            if let Some(x) = c.get_mut(r) {
                *x += *n as f64;
            }
        }
        for (r, n) in minus {
            if let Some(x) = c.get_mut(r) {
                *x = (*x - *n as f64).max(0.0);
            }
        }
        nutzen(&c)
    };
    let kartenwert = |r: &str| -> f64 {
        let mut c = hand_f.clone();
        if let Some(x) = c.get_mut(r) {
            *x += 1.0;
        }
        (nutzen(&c) - nutzen_jetzt).max(0.0)
    };
    // Eine Karte bringt nur, wenn sie in irgendeine Richtung hilft; abgegeben wird
    // möglichst nur, was in keiner Richtung fehlt.
    let gewinn_mit = |plus: &IndexMap<String, u32>| -> f64 {
        nutzen_mit(plus, &IndexMap::new()) - nutzen_jetzt
    };
    let ohne_wert = |minus: &IndexMap<String, u32>| -> f64 {
        nutzen_mit(&IndexMap::new(), minus) - nutzen_jetzt
    };
    // Wie sehr hilft eine Karte diesem Mitspieler? (öffentliche Erträge und Kartenwissen)
    let braucht = |q: usize, r: &str| -> f64 {
        let i = RES.iter().position(|x| *x == r).unwrap_or(0);
        let prod = prod_all.get(q).map(|x| x[i]).unwrap_or(0.0);
        let have = gelernt.get(q).map(|x| x[i]).unwrap_or(0.0);
        if prod < 0.5 {
            if have >= 2.0 { 0.5 } else { 1.0 }
        } else {
            0.3
        }
    };
    let cards_of = |val: &Value| -> IndexMap<String, u32> {
        RES.iter()
            .filter_map(|r| {
                let n = hget(val, r);
                if n > 0.0 {
                    Some((r.to_string(), n as u32))
                } else {
                    None
                }
            })
            .collect()
    };

    if let Some(n) = obj(&v, "pending").get("discard").and_then(|d| d.get(&pid.to_string())).and_then(|x| x.as_f64()) {
        let n = n as u32;
        let mut h = IndexMap::new();
        for r in RES {
            h.insert(r.to_string(), hget(&hand, r));
        }
        let keep = keep_need(&goal);
        let mut out: IndexMap<String, u32> = IndexMap::new();
        for _ in 0..n {
            let cands: Vec<String> = RES.iter().filter(|r| h.get(**r).copied().unwrap_or(0.0) > 0.0).map(|r| r.to_string()).collect();
            let best = best_of(&cands, |x| {
                h.get(x).copied().unwrap_or(0.0) - keep.get(x.as_str()).copied().unwrap_or(0) as f64
                    + if has_res.contains(x) { 0.0 } else { -0.5 }
            });
            if let Some(r) = best {
                *h.get_mut(&r).unwrap() -= 1.0;
                *out.entry(r).or_insert(0) += 1;
            }
        }
        let mut cards = serde_json::Map::new();
        for (k, x) in out {
            cards.insert(k, Value::from(x));
        }
        return act(game, pid, &bm, serde_json::json!({"type": "discard", "cards": cards}));
    }
    if let Some(n) = obj(&v, "pending").get("gold").and_then(|d| d.get(&pid.to_string())).and_then(|x| x.as_f64()) {
        let n = n as u32;
        let mut h = IndexMap::new();
        for r in RES {
            h.insert(r.to_string(), hget(&hand, r));
        }
        let keep = keep_need(&goal);
        let mut out: IndexMap<String, u32> = IndexMap::new();
        for _ in 0..n {
            let best = best_of(&RES, |x| {
                let i = RES.iter().position(|r| *r == *x).unwrap_or(0);
                keep.get(*x).copied().unwrap_or(0) as f64 - h.get(*x).copied().unwrap_or(0.0) + p.res_w[i] * 0.1
                    - if stock(x) > 0.0 { 0.0 } else { 99.0 }
            });
            if let Some(r) = best {
                *h.get_mut(r).unwrap() += 1.0;
                *out.entry(r.to_string()).or_insert(0) += 1;
            }
        }
        let mut cards = serde_json::Map::new();
        for (k, x) in out {
            cards.insert(k, Value::from(x));
        }
        return act(game, pid, &bm, serde_json::json!({"type": "gold_pick", "cards": cards}));
    }
    if step == "discard" || step == "gold" {
        return Ok(false);
    }

    // ---------- Handelsangebote anderer beantworten ----------
    if let Some(t) = opt_obj(&v, "trade").cloned() {
        let from = t.get("from").and_then(|x| x.as_u64()).unwrap_or(99) as usize;
        let responded = t
            .get("responses")
            .and_then(|r| r.get(&pid.to_string()))
            .is_some();
        if from != pid && !responded && game.S.sbp.is_none() {
            let give = t.get("give").unwrap_or(&Value::Null);
            let want = t.get("want").unwrap_or(&Value::Null);
            let give_c = cards_of(give);
            let want_c = cards_of(want);
            let can_pay = RES.iter().all(|r| hget(want, r) <= hget(&hand, r));
            let mut ok = false;
            if can_pay {
                let net = nutzen_mit(&give_c, &want_c) - nutzen_jetzt;
                let gewinn = gewinn_mit(&give_c);
                let ohne = ohne_wert(&want_c);
                let pvp = v
                    .get("players")
                    .and_then(|p| p.get(from))
                    .map(|x| num(x, "vp"))
                    .unwrap_or(0.0);
                let mein_vp = v
                    .get("players")
                    .and_then(|p| p.get(pid))
                    .map(|x| num(x, "vp"))
                    .unwrap_or(0.0);
                // Gefahr: Wer kurz vor dem Sieg steht, bekommt nichts, was ihm fehlt.
                let gefahr = pvp >= win - 2.0;
                let hilft_ihm = RES
                    .iter()
                    .any(|r| hget(want, r) > 0.0 && braucht(from, r) >= 0.6);
                let schadet = net < params.trade_harm;
                if gefahr {
                    ok = !hilft_ihm
                        && gewinn > params.trade_gain
                        && ohne > params.trade_loss
                        && net >= params.trade_net
                        && mein_vp >= win - 3.0;
                } else if !schadet {
                    let hilft_mir = gewinn > params.trade_gain && ohne > params.trade_loss && net > params.trade_net;
                    let rueckstand = pvp <= win - 4.0;
                    ok = hilft_mir
                        || (rueckstand && ohne > -0.05 && gewinn >= -0.05)
                        || (p.trust && ohne > -0.05 && gewinn >= -0.08);
                }
            }
            return act(game, pid, &bm, serde_json::json!({"type": "trade_respond", "accept": ok}));
        }
    }

    let active = game.S.sbp.as_ref().and_then(|s| s.pid).unwrap_or(game.S.turn);
    if active != pid {
        return Ok(false);
    }

    // ---------- Aufbau ----------
    if step == "setup_order" {
        return act(game, pid, &bm, serde_json::json!({"type": "roll"}));
    }
    if step == "setup_settlement" {
        let spots = sarr(&legal, "settlement");
        // Erste Siedlung: Paare bewerten. Die Gegner, die bis zur zweiten Siedlung setzen
        // (öffentliche Reihenfolge setup.seq), nehmen nacheinander ihren besten Platz.
        let between = game.S.setup.as_ref().and_then(|s| {
            s.seq.as_ref().and_then(|seq| seq.iter().skip(s.i + 1).position(|&q| q == pid))
        });
        if let (true, Some(k)) = (mine_v.is_empty(), between) {
            let zero: IndexMap<String, f64> = RES.iter().map(|r| (r.to_string(), 0.0)).collect();
            let none: IndexSet<String> = IndexSet::new();
            let mut generic: Vec<(String, f64)> =
                spots.iter().map(|x| (x.clone(), vscore_with(game, x, &zero, &none, false))).collect();
            generic.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
            let mut cand: Vec<(String, f64)> = spots.iter().map(|x| (x.clone(), vscore(game, x))).collect();
            cand.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
            let block = |taken: &mut IndexSet<String>, x: &str| {
                taken.insert(x.to_string());
                for n in geom::vert_neighbors(x) {
                    taken.insert(n);
                }
            };
            let mut best: Option<(String, f64)> = None;
            for (a, va) in cand.iter().take(10) {
                let mut taken: IndexSet<String> = IndexSet::new();
                block(&mut taken, a);
                let mut n = 0;
                for (x, _) in &generic {
                    if n >= k {
                        break;
                    }
                    if !taken.contains(x) {
                        block(&mut taken, x);
                        n += 1;
                    }
                }
                let mut prod2 = prod.clone();
                let mut has2 = has_res.clone();
                let mut gold2 = my_gold;
                for h in geom::vert_hexes(a) {
                    if let Some(hx) = game.S.hexes.get(&h) {
                        if let Some(rr) = terrain_res(&hx.t) {
                            *prod2.get_mut(rr).unwrap() += pips(hx.n);
                            has2.insert(rr.to_string());
                        } else if hx.t == "gold" {
                            gold2 = true;
                        }
                    }
                }
                let vb = spots
                    .iter()
                    .filter(|x| !taken.contains(*x))
                    .map(|x| vscore_with(game, x, &prod2, &has2, gold2))
                    .fold(0.0, f64::max);
                let sc = va + vb;
                if best.as_ref().map(|b| sc > b.1).unwrap_or(true) {
                    best = Some((a.clone(), sc));
                }
            }
            if let Some((x, _)) = best {
                return act(game, pid, &bm, serde_json::json!({"type": "place_settlement", "v": x}));
            }
        }
        let best = best_of(&spots, |x| vscore(game, x));
        if let Some(x) = best {
            return act(game, pid, &bm, serde_json::json!({"type": "place_settlement", "v": x}));
        }
        return Ok(false);
    }
    if step == "setup_road" {
        let last = game.S.setup.as_ref().and_then(|s| s.last.clone()).unwrap_or_default();
        let mut cand: Vec<(String, String)> = Vec::new();
        for e in sarr(&legal, "road") {
            cand.push(("place_road".into(), e));
        }
        for e in sarr(&legal, "ship") {
            cand.push(("place_ship".into(), e));
        }
        let best = best_of(&cand, |(ty, ed)| {
            let mut s: f64 = 0.0;
            for x in far_ends(ed, &last) {
                if free_spot(game, &x) {
                    s = s.max(vscore(game, &x));
                }
                for n in geom::vert_neighbors(&x) {
                    if free_spot(game, &n) {
                        s = s.max(vscore(game, &n) * 0.6);
                    }
                }
            }
            s * if ty == "place_ship" { 0.75 } else { 1.0 } + r(rnd) * 0.01
        });
        if let Some((ty, e)) = best {
            return act(game, pid, &bm, serde_json::json!({"type": ty, "e": e}));
        }
        return Ok(false);
    }

    // ---------- Schutzmacht, Räuber, Opfer ----------
    let holder = num_or_null(&v, "largestHolder").map(|x| x as usize);
    let mine_knights = v
        .get("players")
        .and_then(|p| p.get(pid))
        .map(|x| num(x, "knightsPlayed"))
        .unwrap_or(0.0);
    let hold = holder
        .and_then(|h| v.get("players").and_then(|p| p.get(h)))
        .map(|x| num(x, "knightsPlayed"))
        .unwrap_or(0.0);
    let army = holder != Some(pid)
        && mine_knights + 1.0 >= game.S.settings.army_min as f64
        && mine_knights + 1.0 > hold;
    let robber_hex = game.S.robber.clone().unwrap_or_default();
    let robber_on_me = mine_v.iter().any(|k| {
        geom::vert_hexes(k).contains(&robber_hex)
            && game
                .S
                .hexes
                .get(&robber_hex)
                .map(|h| pips(h.n) >= 4.0)
                .unwrap_or(false)
    });
    let dv = |t: &str| -> bool {
        v.get("me")
            .and_then(|m| m.get("dev"))
            .and_then(|d| d.as_array())
            .map(|a| {
                a.iter().any(|x| {
                    x.get("type").and_then(|z| z.as_str()) == Some(t)
                        && x.get("playable").and_then(|z| z.as_bool()) == Some(true)
                })
            })
            .unwrap_or(false)
    };
    let want_knight = dv("ritter") && (p.knight == "immer" || robber_on_me || army);

    if step == "roll" {
        if want_knight {
            return act(game, pid, &bm, serde_json::json!({"type": "play_knight"}));
        }
        if dv("alchemie") {
            if let Some(a) = game.alchemy_pick(pid) {
                return act(game, pid, &bm, a);
            }
        }
        return act(game, pid, &bm, serde_json::json!({"type": "roll"}));
    }
    if step == "robber" {
        let lead = |p_: usize| -> f64 {
            v.get("players").and_then(|a| a.get(p_)).map(|x| num(x, "vp") + 1.0).unwrap_or(1.0)
        };
        let score = |h: &str| -> f64 {
            let mut s: f64 = 0.0;
            for (k, b) in obj(&v, "verts").iter() {
                if !geom::vert_hexes(k).contains(&h.to_string()) {
                    continue;
                }
                let bp = num(b, "p") as usize;
                let city = b.get("k").and_then(|x| x.as_str()) == Some("c");
                let x = game.S.hexes.get(h).map(|z| pips(z.n)).unwrap_or(0.0)
                    * if city { 2.0 } else { 1.0 };
                s += if bp == pid {
                    -x * params.robber_own
                } else {
                    x * lead(bp).powf(params.robber_lead)
                        * (1.0
                            + v.get("players")
                                .and_then(|a| a.get(bp))
                                .map(|q| num(q, "resCount"))
                                .unwrap_or(0.0)
                                * params.robber_cards)
                };
            }
            s
        };
        let robber_list = sarr(&legal, "robber");
        let land = best_of(&robber_list, |h| score(h) + r(rnd) * 0.01);
        let mut sea: Option<String> = None;
        let mut sea_score: f64 = 0.0;
        let pirate_list = sarr(&legal, "pirate");
        for h in &pirate_list {
            let mut s: f64 = 0.0;
            for e in geom::hex_edges(h) {
                if let Some(b) = game.S.edges.get(&e) {
                    if b.k == "s" {
                        s += if b.p == pid { -3.0 } else { 2.0 * lead(b.p) };
                    }
                }
            }
            if s > sea_score {
                sea_score = s;
                sea = Some(h.clone());
            }
        }
        if let (Some(sh), Some(l)) = (sea.clone(), land.clone()) {
            if sea_score > score(&l).max(0.0) + 3.0 {
                return act(game, pid, &bm, serde_json::json!({"type": "move_pirate", "hex": sh}));
            }
        }
        if let Some(l) = land {
            return act(game, pid, &bm, serde_json::json!({"type": "move_robber", "hex": l}));
        }
        return Ok(false);
    }
    if step == "steal" {
        let list = narr(&legal, "steal");
        let best = if params.raub_wissen {
            // Erwartungswert der gezogenen Karte: Das öffentliche Wissen schätzt, wie viele
            // Karten welcher Rohstoff bei jedem Ziel liegen; `kartenwert` sagt, wie sehr
            // eine Karte dem eigenen Vorhaben hilft. Der VP-Faktor bevorzugt den Führenden.
            best_of(&list, |x| {
                let b = gelernt.get(*x).copied().unwrap_or([0.0; 5]);
                let sum: f64 = b.iter().sum();
                if sum <= 0.0 {
                    return 0.0;
                }
                let ev: f64 = RES
                    .iter()
                    .enumerate()
                    .map(|(i, r)| (b[i] / sum) * (0.1 + kartenwert(r)))
                    .sum();
                let vp = v
                    .get("players")
                    .and_then(|a| a.get(*x))
                    .map(|q| num(q, "vp"))
                    .unwrap_or(0.0);
                ev * (vp + 1.0)
            })
        } else {
            best_of(&list, |x| {
                v.get("players")
                    .and_then(|a| a.get(*x))
                    .map(|q| num(q, "resCount") * (num(q, "vp") + 1.0))
                    .unwrap_or(0.0)
            })
        };
        if let Some(t) = best {
            return act(game, pid, &bm, serde_json::json!({"type": "steal", "target": t}));
        }
        return Ok(false);
    }
    if step == "road_building" {
        let mut cand: Vec<(String, String)> = Vec::new();
        for e in sarr(&legal, "road") {
            cand.push(("build_road".into(), e));
        }
        for e in sarr(&legal, "ship") {
            cand.push(("build_ship".into(), e));
        }
        if cand.is_empty() {
            return act(game, pid, &bm, serde_json::json!({"type": "skip_roadbuilding"}));
        }
        let best = best_of(&cand, |(ty, ed)| {
            edge_value(game, ed) * if ty == "build_ship" { 0.8 } else { 1.0 }
        });
        if let Some((ty, e)) = best {
            return act(game, pid, &bm, serde_json::json!({"type": ty, "e": e}));
        }
        return Ok(false);
    }

    // ---------- Hauptphase ----------
    let sbp = step == "sbp";
    if step != "main" && !sbp {
        return Ok(false);
    }
    let afford = obj(&v, "afford").clone();
    let left = &left_fig;
    let deficit: Vec<String> = match &goal {
        Some((_, need)) => RES
            .iter()
            .filter(|r| need.get(**r).copied().unwrap_or(0) as f64 > hget(&hand, r))
            .map(|r| r.to_string())
            .collect(),
        None => Vec::new(),
    };

    // Entwicklungskarten ausspielen (nicht in der Sonderbauphase)
    if !sbp {
        if want_knight {
            return act(game, pid, &bm, serde_json::json!({"type": "play_knight"}));
        }
        if dv("bergbau") {
            return act(game, pid, &bm, serde_json::json!({"type": "play_mining"}));
        }
        if dv("bewaesserung") {
            return act(game, pid, &bm, serde_json::json!({"type": "play_irrigation"}));
        }
        if dv("monopol") && !sbp {
            // Erwartete Karten der Mitspieler je Rohstoff aus dem öffentlichen Wissen.
            // Gespielt wird, wenn der erwartete Gewinn das Ziel wirklich voranbringt.
            let need = goal.as_ref().map(|(_, n)| n.clone()).unwrap_or_default();
            let mut best: Option<(f64, String)> = None;
            for (i, r) in RES.iter().enumerate() {
                let gain = game.wissen_erwartet(pid, i);
                if gain < 0.75 {
                    continue;
                }
                let missing = (need.get(*r).copied().unwrap_or(0) as f64 - hget(&hand, r)).max(0.0);
                let wert = kartenwert(r);
                let score = if missing > 0.0 {
                    if gain >= missing {
                        2.0 + gain.min(missing + 2.0) * (0.2 + wert)
                    } else {
                        gain * (0.2 + wert) * 0.4
                    }
                } else {
                    gain * (0.2 + wert) * 0.25
                };
                if best.as_ref().map(|b| score > b.0).unwrap_or(true) {
                    best = Some((score, r.to_string()));
                }
            }
            if let Some((score, r)) = best {
                if score >= 1.0 {
                    return act(game, pid, &bm, serde_json::json!({"type": "play_monopoly", "res": r}));
                }
            }
        }
        if dv("erfindung") && !deficit.is_empty() {
            let ok: Vec<String> = RES.iter().filter(|r| stock(r) >= 1.0).map(|r| r.to_string()).collect();
            let need = goal.as_ref().map(|(_, n)| n.clone()).unwrap_or_default();
            let mut picks: Vec<String> = Vec::new();
            for r in &deficit {
                let mut i = 0.0;
                while i < need.get(r.as_str()).copied().unwrap_or(0) as f64 - hget(&hand, r) && picks.len() < 2 {
                    if ok.contains(r) {
                        picks.push(r.clone());
                    }
                    i += 1.0;
                }
            }
            while picks.len() < 2 && !ok.is_empty() {
                if let Some(x) = best_of(&ok, |x| {
                    let i = RES.iter().position(|r| r == x).unwrap();
                    p.res_w[i]
                }) {
                    picks.push(x);
                }
            }
            if picks.len() == 2
                && (picks[0] != picks[1] || stock(&picks[0]) >= 2.0)
            {
                return act(
                    game,
                    pid,
                    &bm,
                    serde_json::json!({"type": "play_yop", "a": picks[0], "b": picks[1]}),
                );
            }
        }
        if dv("strassenbau") && left.road + left.ship > 0 {
            let mut cand: Vec<String> = sarr(&legal, "road");
            cand.extend(sarr(&legal, "ship"));
            if cand.iter().any(|e| edge_value(game, e) >= p.edge_min) {
                return act(game, pid, &bm, serde_json::json!({"type": "play_roadbuilding"}));
            }
        }
    }

    // Bauen: Nutzen je Möglichkeit
    let mut opts: Vec<(String, Value, f64)> = Vec::new();
    if afford.get("city").and_then(|x| x.as_bool()) == Some(true) {
        let city = sarr(&legal, "city");
        if !city.is_empty() {
            let x = best_of(&city, |x| {
                let mut pp = 0.0;
                for h in geom::vert_hexes(x) {
                    if let Some(hx) = game.S.hexes.get(&h) {
                        pp += pips(hx.n)
                            * terrain_res(&hx.t)
                                .map(|r| {
                                    let i = RES.iter().position(|z| *z == r).unwrap();
                                    p.res_w[i]
                                })
                                .unwrap_or(0.5);
                    }
                }
                pp
            })
            .unwrap();
            opts.push(("build_city".into(), serde_json::json!({"v": x}), params.city_base));
        }
    }
    if afford.get("settlement").and_then(|x| x.as_bool()) == Some(true) {
        let spots = sarr(&legal, "settlement");
        if !spots.is_empty() {
            // Blockierwert: Was nimmt die eigene Siedlung einem Gegner an bestem freien Platz weg?
            // Nur öffentliche Informationen: Produktion der Gegner, freie Kreuzungen, Häfen.
            let ctx: Vec<(IndexMap<String, f64>, IndexSet<String>, bool)> = if params.deny_w > 0.0 {
                (0..game.S.players.len())
                    .filter(|q| *q != pid && !game.S.players.get(*q).map(|p| p.left).unwrap_or(false))
                    .map(|q| {
                        let prod_q: IndexMap<String, f64> = RES
                            .iter()
                            .enumerate()
                            .map(|(i, r)| (r.to_string(), prod_all[q][i]))
                            .collect();
                        let has_q: IndexSet<String> = RES
                            .iter()
                            .enumerate()
                            .filter(|(i, _)| prod_all[q][*i] > 0.0)
                            .map(|(_, r)| (*r).to_string())
                            .collect();
                        let gold_q = game.S.verts.iter().any(|(k, b)| {
                            b.p == q
                                && geom::vert_hexes(k).iter().any(|h| {
                                    game.S.hexes.get(h).map(|x| x.t == "gold").unwrap_or(false)
                                })
                        });
                        (prod_q, has_q, gold_q)
                    })
                    .collect()
            } else {
                Vec::new()
            };
            let deny = |x: &str| -> f64 {
                if ctx.is_empty() {
                    return 0.0;
                }
                let mut blocked: Vec<String> = vec![x.to_string()];
                blocked.extend(geom::vert_neighbors(x));
                let mut best: f64 = 0.0;
                for (prod_q, has_q, gold_q) in &ctx {
                    for y in &blocked {
                        if !free_spot(game, y) {
                            continue;
                        }
                        best = best.max(vscore_with(game, y, prod_q, has_q, *gold_q));
                    }
                }
                best
            };
            if let Some(x) = best_of(&spots, |x| vscore(game, x) + params.deny_w * deny(x)) {
                let u = params.settlement_base
                    + (vscore(game, &x) + params.deny_w * deny(&x)) * 0.05;
                opts.push(("build_settlement".into(), serde_json::json!({"v": x}), u));
            }
        }
    }
    let late = v
        .get("players")
        .and_then(|a| a.get(pid))
        .map(|x| num(x, "vp") >= win - 3.0)
        .unwrap_or(false);
    let spoils = |cost: &IndexMap<String, u32>| -> bool {
        if late {
            return false;
        }
        match &goal {
            Some((kind, need)) if *kind != "dev" && *kind != "road" => RES
                .iter()
                .filter(|r| {
                    need.get(**r).copied().unwrap_or(0) as f64
                        > hget(&hand, r) - cost_get(&cost, r)
                })
                .count()
                > deficit.len(),
            _ => false,
        }
    };
    if afford.get("dev").and_then(|x| x.as_bool()) == Some(true)
        && (!spoils(&cost_map("dev")) || total(&hand) >= 8.0)
    {
        opts.push((
            "buy_dev".into(),
            serde_json::json!({}),
            p.dev_buy,
        ));
    }
    let mut edges: Vec<(String, String, String, f64)> = Vec::new();
    for e in sarr(&legal, "road") {
        if afford.get("road").and_then(|x| x.as_bool()) != Some(true) {
            continue;
        }
        edges.push(("build_road".into(), e.clone(), "road".into(), edge_value(game, &e)));
    }
    for e in sarr(&legal, "ship") {
        if afford.get("ship").and_then(|x| x.as_bool()) != Some(true) {
            continue;
        }
        edges.push(("build_ship".into(), e.clone(), "ship".into(), edge_value(game, &e) * 0.8));
    }
    let spots = !sarr(&legal, "settlement").is_empty() && left.settlement > 0;
    let crowded = total(&hand) >= 8.0;
    let best_edge = best_of(&edges, |x| x.3);
    let mine_len = v
        .get("players")
        .and_then(|a| a.get(pid))
        .map(|x| num(x, "longestRoute"))
        .unwrap_or(0.0);
    let holder_l = num_or_null(&v, "longestHolder");
    let holder_len = holder_l
        .and_then(|h| v.get("players").and_then(|a| a.get(h as usize)))
        .map(|x| num(x, "longestRoute"))
        .unwrap_or(0.0);
    let chase = (p.road_lust || late)
        && holder_l != Some(pid as f64)
        && mine_len + 2.0 >= game.S.settings.longest_min as f64
        && holder_len - mine_len <= 2.0;
    if let Some(be) = best_edge.clone() {
        let goalk = goal.as_ref().map(|(k, _)| *k);
        if chase || be.3 >= p.edge_min || (!spots && be.3 > 0.2 && goalk == Some("road")) || crowded {
            opts.push((
                be.0.clone(),
                serde_json::json!({"e": be.1}),
                params.road_val + be.3 * params.road_factor + if chase { params.road_chase } else { 0.0 },
            ));
        }
    }
    if !opts.is_empty() {
        let best = best_of(&opts, |o| o.2).unwrap();
        let cheap = best.0 == "build_road" || best.0 == "build_ship";
        let cost = if cheap { cost_map(if best.0 == "build_road" { "road" } else { "ship" }) } else { IndexMap::new() };
        let worse = match &goal {
            Some((kind, need)) if *kind != "road" => RES
                .iter()
                .filter(|r| {
                    need.get(**r).copied().unwrap_or(0) as f64
                        > hget(&hand, r) - cost_get(&cost, r)
                })
                .count()
                > deficit.len(),
            _ => false,
        };
        let blocks = cheap && !crowded && worse && !chase;
        if !blocks {
            let mut obj = best.1.clone();
            if let Some(o) = obj.as_object_mut() {
                o.insert("type".into(), Value::from(best.0));
            }
            return act(game, pid, &bm, obj);
        }
    }

    // Tauschen: Bank (Kurse inkl. Hafen), danach Mitspieler
    let rates = obj(&v, "rates").clone();
    let rate = |r: &str| -> f64 { rates.get(r).and_then(|x| x.as_f64()).unwrap_or(4.0) };
    let bank_ok = |r: &str| stock(r) > 0.0;
    let reach_now = goal.as_ref().map(|(_, n)| eta(n) == 0.0).unwrap_or(false);
    if !sbp && goal.is_some() && !deficit.is_empty() && bm.bank < 8 && (reach_now || crowded) {
        let need = goal.as_ref().map(|(_, n)| n.clone()).unwrap_or_default();
        let give_c: Vec<String> = RES
            .iter()
            .filter(|r| {
                !deficit.contains(&r.to_string())
                    && hget(&hand, r) - need.get(**r).copied().unwrap_or(0) as f64 >= rate(r)
            })
            .map(|r| r.to_string())
            .collect();
        let give = best_of(&give_c, |r| (hget(&hand, r) - need.get(r.as_str()).copied().unwrap_or(0) as f64) / rate(r));
        let get_c: Vec<String> = deficit.iter().filter(|r| bank_ok(r)).cloned().collect();
        let get = best_of(&get_c, |r| need.get(r.as_str()).copied().unwrap_or(0) as f64 - hget(&hand, r));
        if let (Some(g), Some(w)) = (give, get) {
            bm.bank += 1;
            return act(game, pid, &bm, serde_json::json!({"type": "bank_trade", "give": g, "get": w}));
        }
    }
    if !sbp && crowded && bm.bank < 8 {
        let give_c: Vec<String> = RES.iter().filter(|r| hget(&hand, r) >= rate(r)).map(|r| r.to_string()).collect();
        let give = best_of(&give_c, |r| hget(&hand, r) / rate(r));
        if let Some(g) = give.clone() {
            let get_c: Vec<String> = RES
                .iter()
                .filter(|r| bank_ok(r) && **r != g)
                .map(|r| r.to_string())
                .collect();
            let get = best_of(&get_c, |r| -hget(&hand, r) + if has_res.contains(r.as_str()) { 0.0 } else { 1.0 });
            if let Some(w) = get {
                let need_g = goal.as_ref().and_then(|(_, n)| n.get(g.as_str()).copied()).unwrap_or(0) as f64;
                if hget(&hand, &g) - rate(&g) >= need_g {
                    bm.bank += 1;
                    return act(game, pid, &bm, serde_json::json!({"type": "bank_trade", "give": g, "get": w}));
                }
            }
        }
    }

    // eigenes Angebot auswerten / zurückziehen
    if let Some(t) = opt_obj(&v, "trade") {
        let from = t.get("from").and_then(|x| x.as_u64()).unwrap_or(99) as usize;
        if from == pid {
            let rs = t.get("responses").unwrap_or(&Value::Null);
            let trade_give = cards_of(t.get("give").unwrap_or(&Value::Null));
            let trade_want = cards_of(t.get("want").unwrap_or(&Value::Null));
            let others: Vec<usize> = v
                .get("players")
                .and_then(|a| a.as_array())
                .map(|a| {
                    a.iter()
                        .filter(|q| num(q, "id") as usize != pid && q.get("gone").and_then(|g| g.as_bool()) != Some(true))
                        .map(|q| num(q, "id") as usize)
                        .collect()
                })
                .unwrap_or_default();
            // Unter den Zusagen den passendsten Partner wählen: wem hilft der Handel?
            let mut best: Option<(f64, usize)> = None;
            if let Some(o) = rs.as_object() {
                for (k, r) in o {
                    let q = k.parse::<usize>().unwrap_or(usize::MAX);
                    let status = r.get("s").and_then(|s| s.as_str()).unwrap_or("");
                    if status != "accept" && status != "counter" {
                        continue;
                    }
                    let (g_cards, w_cards) = if status == "counter" {
                        (
                            cards_of(r.get("give").unwrap_or(&Value::Null)),
                            cards_of(r.get("want").unwrap_or(&Value::Null)),
                        )
                    } else {
                        (trade_give.clone(), trade_want.clone())
                    };
                    // Wir geben `g_cards` und erhalten `w_cards`.
                    if RES.iter().any(|x| g_cards.get(*x).copied().unwrap_or(0) as f64 > hget(&hand, x)) {
                        continue;
                    }
                    let net = nutzen_mit(&w_cards, &g_cards) - nutzen_jetzt;
                    let gewinn = gewinn_mit(&w_cards);
                    let ohne = ohne_wert(&g_cards);
                    let qvp = v
                        .get("players")
                        .and_then(|a| a.get(q))
                        .map(|x| num(x, "vp"))
                        .unwrap_or(0.0);
                    let hilft_ihm = RES
                        .iter()
                        .any(|x| g_cards.get(*x).copied().unwrap_or(0) > 0 && braucht(q, x) >= 0.6);
                    let mut score = net;
                    let rueckstand = qvp <= win - 4.0;
                    if qvp >= win - 2.0 && hilft_ihm {
                        score -= 10.0;
                    }
                    if rueckstand {
                        score += params.trade_behind;
                    }
                    // Rückständigen hilft der Bot auch mit einem neutralen Geschäft; allen
                    // anderen bietet er nur, was ihm selbst nützt und nicht schadet.
                    let passt = if rueckstand {
                        score > 0.0 && ohne > -0.03 && net > -0.02
                    } else {
                        score > params.trade_net && ohne > params.trade_loss && gewinn > 0.05
                    };
                    if passt && best.as_ref().map(|b| score > b.0).unwrap_or(true) {
                        best = Some((score, q));
                    }
                }
            }
            if let Some((_, w)) = best {
                return match act_ohne_commit(game, pid, serde_json::json!({"type": "trade_confirm", "with": w})) {
                    Ok(ok) => Ok(ok),
                    Err(_) => act(game, pid, &bm, serde_json::json!({"type": "trade_cancel"})),
                };
            }
            let waiting = others.iter().any(|&id| {
                rs.get(&id.to_string()).is_none()
                    && game
                        .S
                        .players
                        .get(id)
                        .map(|p| p.bot.is_none() && p.connected && !p.auto)
                        .unwrap_or(false)
            });
            let everyone = others.iter().all(|id| rs.get(&id.to_string()).is_some());
            if everyone || !waiting || now - bm.offer_at > 25_000 {
                return act(game, pid, &bm, serde_json::json!({"type": "trade_cancel"}));
            }
            return Ok(false);
        }
    }
    if !sbp
        && v.get("settings").and_then(|s| s.get("playerTrade")).and_then(|x| x.as_bool()) == Some(true)
        && opt_obj(&v, "trade").is_none()
        && bm.offers < p.offers
        && total(&hand) >= 2.0
    {
        // Angebote aus allen Zielen bilden – 1:1, 2:1, 1:2, 2:2 und 3:1 sind möglich.
        let mut cands: Vec<(f64, IndexMap<String, u32>, IndexMap<String, u32>)> = Vec::new();
        for (_, cost) in &projekte {
            for (i, r) in RES.iter().enumerate() {
                let need = cost.get(*r).copied().unwrap_or(0) as f64;
                let have = hget(&hand, r);
                if need <= have {
                    continue;
                }
                let expected = game.wissen_erwartet(pid, i);
                if expected < 0.75 {
                    continue;
                }
                let maxe = gelernt
                    .iter()
                    .enumerate()
                    .filter(|(q, _)| *q != pid)
                    .map(|(_, b)| b[i])
                    .fold(0.0, f64::max);
                let max_want = ((need - have).ceil() as u32).clamp(1, 2);
                for nw in 1..=max_want {
                    if expected + 0.05 < nw as f64 || maxe < 0.6 * nw as f64 {
                        continue;
                    }
                    for (j, g) in RES.iter().enumerate() {
                        if i == j {
                            continue;
                        }
                        let avail = hget(&hand, g) as u32;
                        if avail == 0 {
                            continue;
                        }
                        for ng in 1..=avail.min(3) {
                            let mut plus = IndexMap::new();
                            plus.insert((*r).to_string(), nw);
                            let mut minus = IndexMap::new();
                            minus.insert((*g).to_string(), ng);
                            let net = nutzen_mit(&plus, &minus) - nutzen_jetzt;
                            if net <= params.offer_net {
                                continue;
                            }
                            if gewinn_mit(&plus) <= params.offer_gain || ohne_wert(&minus) < params.offer_loss {
                                continue;
                            }
                            let sc = net + 0.06 * (nw as f64 - ng as f64).max(0.0);
                            cands.push((sc, plus, minus));
                        }
                    }
                }
            }
        }
        // Ohne lohnenden Tausch: rückständigen Mitspielern mit einem neutralen Angebot helfen.
        if cands.is_empty() {
            let hinten = (0..v.get("players").and_then(|a| a.as_array()).map(|a| a.len()).unwrap_or(0))
                .any(|q| {
                    q != pid
                        && v.get("players")
                            .and_then(|a| a.get(q))
                            .map(|x| num(x, "vp"))
                            .unwrap_or(0.0)
                            <= win - 5.0
                });
            if hinten && r(rnd) < 0.3 {
                for (i, r) in RES.iter().enumerate() {
                    if game.wissen_erwartet(pid, i) < 0.5 {
                        continue;
                    }
                    for (j, g) in RES.iter().enumerate() {
                        if i == j || hget(&hand, g) < 1.0 {
                            continue;
                        }
                        let mut plus = IndexMap::new();
                        plus.insert((*r).to_string(), 1);
                        let mut minus = IndexMap::new();
                        minus.insert((*g).to_string(), 1);
                        let net = nutzen_mit(&plus, &minus) - nutzen_jetzt;
                        if net >= -0.03 && net <= 0.05
                            && gewinn_mit(&plus) >= -0.05 && ohne_wert(&minus) >= -0.05
                        {
                            cands.push((net - 0.15, plus, minus));
                        }
                    }
                }
            }
        }
        cands.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        for (_, want, give) in cands {
            let key = format!(
                "{}>{}",
                give.iter().map(|(r, n)| format!("{}x{}", r, n)).collect::<Vec<_>>().join(","),
                want.iter().map(|(r, n)| format!("{}x{}", r, n)).collect::<Vec<_>>().join(",")
            );
            if bm.tried.contains(&key) {
                continue;
            }
            bm.tried.push(key);
            bm.offers += 1;
            bm.offer_at = now;
            let mut give_map = serde_json::Map::new();
            for (r, n) in &give {
                give_map.insert(r.clone(), Value::from(*n));
            }
            let mut want_map = serde_json::Map::new();
            for (r, n) in &want {
                want_map.insert(r.clone(), Value::from(*n));
            }
            return act(
                game,
                pid,
                &bm,
                serde_json::json!({"type": "trade_offer", "give": give_map, "want": want_map}),
            );
        }
    }

    act(
        game,
        pid,
        &bm,
        serde_json::json!({"type": if sbp { "sbp_done" } else { "end_turn" }}),
    )
}

fn cost_get(c: &IndexMap<String, u32>, r: &&str) -> f64 {
    c.get(*r).copied().unwrap_or(0) as f64
}

