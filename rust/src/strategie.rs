//! Strategische Zusatzbewertung: Inselbonus, Nebelentdeckung, Routenblockade und
//! Ressourcenverdrängung. Alle Angaben sind öffentlich; verdeckte Nebelfelder werden nur
//! über die Restverteilung im Beutel geschätzt, nie über ihre tatsächliche Lage.
use indexmap::IndexSet;
use serde_json::Value;

use crate::board;
use crate::game::Game;
use crate::geom;
use crate::model::Building;
use crate::rules::{terrain_res, RES};
use crate::value_net::prod_of;

fn pips(n: Option<u32>) -> f64 {
    match n {
        Some(n) if n > 0 => 6.0 - (7.0 - n as f64).abs(),
        _ => 0.0,
    }
}

fn ridx(r: &str) -> usize {
    RES.iter().position(|x| *x == r).unwrap_or(0)
}

/// Ressourcen eines Bauplatzes; Gold zählt für jede Ressource.
fn spot_res(game: &Game, x: &str) -> [bool; 5] {
    let mut out = [false; 5];
    for h in geom::vert_hexes(x) {
        if let Some(hx) = game.S.hexes.get(&h) {
            if let Some(r) = terrain_res(&hx.t) {
                out[ridx(r)] = true;
            } else if hx.t == "gold" {
                out = [true; 5];
            }
        }
    }
    out
}

fn island_key(game: &Game, x: &str) -> String {
    let mut isl: Vec<String> = game.island_at(x).into_iter().collect();
    isl.sort();
    isl.join(",")
}

fn claimed_islands(game: &Game, pid: usize) -> IndexSet<String> {
    let mut out = IndexSet::new();
    for (v, b) in &game.S.verts {
        if b.p == pid {
            out.insert(island_key(game, v));
        }
    }
    out
}

fn missing(game: &Game, pid: usize) -> [bool; 5] {
    let prod = prod_of(game, pid);
    let mut out = [false; 5];
    for i in 0..5 {
        out[i] = prod[i] < 0.5;
    }
    out
}

fn harbor_access(game: &Game, pid: usize) -> f64 {
    let mut n = 0.0;
    for (e, _) in &game.S.harbors {
        if geom::edge_verts(e)
            .iter()
            .any(|v| game.S.verts.get(v).map(|b| b.p == pid).unwrap_or(false))
        {
            n += 1.0;
        }
    }
    n
}

/// Wert einer Siedlung auf einer für den Spieler neuen Insel (nur in der Hauptphase,
/// weil die Aufbausiedlungen keine Inselpunkte bringen).
pub fn island_wert(game: &Game, pid: usize, x: &str) -> f64 {
    let s = &game.S.settings;
    if game.S.phase == "setup" || s.island_bonus == 0 || s.island_bonus_max == 0 {
        return 0.0;
    }
    let pl = game.pl(pid);
    if pl.island_bonus >= s.island_bonus_max {
        return 0.0;
    }
    let isl = game.island_at(x);
    if isl.iter().any(|h| pl.claimed.contains_key(h)) {
        return 0.0;
    }
    let mut res = 0.0;
    for h in &isl {
        if let Some(hx) = game.S.hexes.get(h) {
            if terrain_res(&hx.t).is_some() || hx.t == "gold" {
                res += 1.0;
            }
        }
    }
    s.island_bonus as f64 + 0.15 * res
}

/// Wert einer Straße/eines Schiffs, die/das Nebelfelder aufdeckt. Geschätzt aus der
/// Restverteilung des Beutels (nicht aus der tatsächlichen Lage der Felder).
pub fn entdeckung_wert(game: &Game, e: &str) -> f64 {
    let fog = geom::edge_hexes(e)
        .iter()
        .filter(|h| !game.S.hexes.contains_key(*h))
        .count();
    if fog == 0 {
        return 0.0;
    }
    let mean_pips = if game.S.num_bag.is_empty() {
        3.0
    } else {
        game.S.num_bag.iter().map(|n| pips(Some(*n))).sum::<f64>()
            / game.S.num_bag.len() as f64
    };
    let res_share = if game.S.land_bag.is_empty() {
        0.5
    } else {
        game.S
            .land_bag
            .iter()
            .filter(|t| terrain_res(t).is_some() || t.as_str() == "gold")
            .count() as f64
            / game.S.land_bag.len() as f64
    };
    fog as f64 * (mean_pips * res_share / 6.0 + 0.3)
}

/// Wie viel längere Route könnte ein Gegner legen, wenn er diese freie Kante bekäme?
/// Dient als Wert, sie ihm durch eine eigene Straße/ein eigenes Schiff wegzunehmen.
pub fn route_deny_wert(game: &Game, pid: usize, e: &str) -> f64 {
    let win = game.S.settings.win_points.max(1) as f64;
    let verts = geom::edge_verts(e);
    let mut best: f64 = 0.0;
    for q in 0..game.S.players.len() {
        if q == pid {
            continue;
        }
        let anschluss = game.S.edges.iter().any(|(ed, b)| {
            b.p == q && geom::edge_verts(ed).iter().any(|v| verts.contains(v))
        });
        if !anschluss {
            continue;
        }
        let before = game.route_len(q) as f64;
        let mut g = game.clone();
        g.S.edges.insert(
            e.to_string(),
            Building { p: q, k: "r".to_string(), t: None },
        );
        g.lens = None;
        g.len_key = None;
        let gain = (g.route_len(q) as f64 - before).max(0.0);
        if gain <= 0.0 {
            continue;
        }
        let holder = if game.S.longest == Some(q) { 1.0 } else { 0.0 };
        let vp = game.vp(q) as f64 / win;
        best = best.max(gain * (1.0 + holder + vp));
    }
    best
}

/// Wert, einem Gegner eine Ressource wegzunehmen, die ihm in seiner Produktion fehlt.
pub fn deny_res_wert(game: &Game, pid: usize, x: &str, prod_all: &[[f64; 5]], win: f64) -> f64 {
    let res = spot_res(game, x);
    let mut val = 0.0;
    for q in 0..game.S.players.len() {
        if q == pid {
            continue;
        }
        let prod = prod_all.get(q).copied().unwrap_or([0.0; 5]);
        let vp = game.vp(q) as f64 / win.max(1.0);
        let mut n = 0.0;
        for i in 0..5 {
            if res[i] && prod[i] < 0.5 {
                n += 1.0;
            }
        }
        val += n * (0.5 + vp);
    }
    val
}

/// Layout-Kenngrößen für das Value-Net: Inseln, Nebel, Routen, Ressourcen, Häfen und
/// die wichtigsten Verdrängungspotenziale. Die Zahl muss zu `ZUSATZ` passen.
pub const ZUSATZ: usize = 56;

pub fn zusatz_features(game: &Game, _v: &Value, pid: usize) -> Vec<f64> {
    let n = game.S.players.len();
    let s = &game.S.settings;
    let isl_max = s.island_bonus_max.max(1) as f64;
    let me = game.pl(pid);
    let fog = board::fog(&game.S);
    let fog_len = fog.len();
    let land_total = game
        .S
        .hexes
        .values()
        .filter(|h| terrain_res(&h.t).is_some() || h.t == "gold")
        .count() as f64;
    let mean_pips = if game.S.num_bag.is_empty() {
        3.0
    } else {
        game.S.num_bag.iter().map(|n| pips(Some(*n))).sum::<f64>()
            / game.S.num_bag.len() as f64
    };
    let res_share = if game.S.land_bag.is_empty() {
        0.5
    } else {
        game.S
            .land_bag
            .iter()
            .filter(|t| terrain_res(t).is_some() || t.as_str() == "gold")
            .count() as f64
            / game.S.land_bag.len() as f64
    };
    let mine = claimed_islands(game, pid);
    let own_new = game
        .settlement_spots(pid)
        .iter()
        .filter(|x| !mine.contains(&island_key(game, x)))
        .count() as f64;
    let my_len = game.route_len(pid);
    let holder = game.S.longest;
    let holder_len = holder.map(|q| game.route_len(q)).unwrap_or(0);

    let mut f = Vec::with_capacity(ZUSATZ);
    f.push(s.island_bonus as f64 / 5.0);
    f.push(isl_max / 20.0);
    f.push(me.svp as f64 / 10.0);
    f.push(me.island_bonus as f64 / isl_max);
    f.push((isl_max - me.island_bonus as f64) / isl_max);
    f.push(me.claimed.len() as f64 / 30.0);
    f.push(own_new / 10.0);
    f.push(fog_len as f64 / 50.0);
    f.push(game.S.land_bag.len() as f64 / 50.0);
    f.push(mean_pips / 6.0);
    f.push(res_share);
    f.push(my_len as f64 / 15.0);
    f.push((holder_len as f64 - my_len as f64) / 15.0);
    f.push(if holder == Some(pid) { 1.0 } else { 0.0 });

    // Ressourcen-Layout: Anteil der Felder, größter zusammenhängender Cluster und
    // Anteil des Spielers an der Gesamtproduktion dieser Ressource.
    let my_prod = prod_of(game, pid);
    for i in 0..5 {
        let hexes: Vec<String> = game
            .S
            .hexes
            .iter()
            .filter(|(_, h)| terrain_res(&h.t) == Some(RES[i]))
            .map(|(k, _)| k.clone())
            .collect();
        let share = hexes.len() as f64 / land_total.max(1.0);
        let cluster = cluster_max(&hexes);
        let total: f64 = (0..n).map(|q| prod_of(game, q)[i]).sum();
        let own = if total > 0.0 { my_prod[i] / total } else { 0.0 };
        f.push(share);
        f.push(cluster / 10.0);
        f.push(own);
    }

    // Je Spieler (maximal sechs Plätze): Sonderpunkte, Inselboni, fehlende Ressourcen, Häfen.
    for q in 0..6 {
        if q < n {
            let pq = game.pl(q);
            f.push(pq.svp as f64 / 10.0);
            f.push(pq.island_bonus as f64 / isl_max);
            f.push(missing(game, q).iter().filter(|x| **x).count() as f64 / 5.0);
            f.push(harbor_access(game, q) / 6.0);
        } else {
            for _ in 0..4 {
                f.push(0.0);
            }
        }
    }

    // Eigene Verdrängungspotenziale: Siedlungsplätze, die einem Gegner fehlende
    // Ressourcen wegnehmen, und Zusatzpunkte, die noch auf neuen Inseln warten.
    let mut deny = 0.0;
    for q in 0..n {
        if q == pid {
            continue;
        }
        let miss = missing(game, q);
        if !miss.iter().any(|x| *x) {
            continue;
        }
        for x in game.settlement_spots(pid) {
            let r = spot_res(game, &x);
            if (0..5).any(|i| r[i] && miss[i]) {
                deny += 1.0;
            }
        }
    }
    f.push(deny / 10.0);
    let opp_bonus = (0..n)
        .filter(|q| *q != pid && game.pl(*q).island_bonus < s.island_bonus_max)
        .count() as f64;
    f.push(opp_bonus / 6.0);
    f.push(s.longest_min as f64 / 15.0);
    debug_assert_eq!(f.len(), ZUSATZ);
    f
}

fn cluster_max(hexes: &[String]) -> f64 {
    let set: IndexSet<String> = hexes.iter().cloned().collect();
    let mut seen: IndexSet<String> = IndexSet::new();
    let mut best = 0usize;
    for h in hexes {
        if seen.contains(h) {
            continue;
        }
        let mut stack = vec![h.clone()];
        let mut size = 0usize;
        seen.insert(h.clone());
        while let Some(k) = stack.pop() {
            size += 1;
            for nb in geom::neighbors(&k) {
                if set.contains(&nb) && !seen.contains(&nb) {
                    seen.insert(nb.clone());
                    stack.push(nb);
                }
            }
        }
        best = best.max(size);
    }
    best as f64
}
