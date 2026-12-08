//! Value-Net: kleines MLP, das aus der Sicht eines Spielers dessen Spielwert schätzt.
//! Das Ziel steht im Modell (`ziel`): `win` = Siegwahrscheinlichkeit (Sigmoid-Ausgabe),
//! `vp` = Siegpunkte (roh), `rang` = `n + 1 - Rang` (roh) oder `pimc` = Suchwert
//! der Suche (roh, Distillation); höher ist immer besser.
//! Die Gewichte kommen als JSON aus `scripts/value_net.py --export-json`; das
//! Merkmalsformat ist dasselbe wie beim Arena-Export (`arena --export`).
use serde::Deserialize;
use serde_json::Value;

use crate::game::Game;
use crate::geom;
use crate::rules::{terrain_res, RES};

/// Eine voll verbundene Schicht; `w[o][i]` gehört zu Ausgabe `o` und Eingabe `i`
/// (Reihenfolge wie in PyTorch).
#[derive(Clone, Debug, Deserialize)]
pub struct Schicht {
    pub w: Vec<Vec<f64>>,
    pub b: Vec<f64>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Netz {
    /// `win`, `vp` oder `rang`; ältere Modelle ohne Feld sind `win`.
    #[serde(default = "ziel_standard")]
    pub ziel: String,
    /// Mittelwert des Trainingsziels; neutraler Ersatzwert, wenn ein Rollout nicht
    /// zum eigenen Zugbeginn zurückkehrt (bei `win` ungenutzt, dort gilt 0,5).
    #[serde(default = "ziel_mittel_standard")]
    pub ziel_mittel: f64,
    pub features: usize,
    pub hidden: Vec<usize>,
    pub mean: Vec<f64>,
    pub std: Vec<f64>,
    pub layers: Vec<Schicht>,
}

fn ziel_standard() -> String {
    "win".to_string()
}

fn ziel_mittel_standard() -> f64 {
    0.5
}

impl Netz {
    pub fn aus_json(text: &str) -> Result<Netz, String> {
        let n: Netz = serde_json::from_str(text).map_err(|e| format!("Value-Net: {e}"))?;
        n.pruefen()?;
        Ok(n)
    }

    pub fn aus_datei(pfad: &str) -> Result<Netz, String> {
        let text = std::fs::read_to_string(pfad).map_err(|e| format!("Value-Net {pfad}: {e}"))?;
        Self::aus_json(&text)
    }

    fn pruefen(&self) -> Result<(), String> {
        if !matches!(self.ziel.as_str(), "win" | "vp" | "rang" | "pimc") {
            return Err(format!("Value-Net: unbekanntes Ziel {}", self.ziel));
        }
        if self.features == 0
            || self.mean.len() != self.features
            || self.std.len() != self.features
            || self.layers.is_empty()
        {
            return Err("Value-Net: Merkmalszahl oder Mittel/Streuung passt nicht".into());
        }
        let mut d = self.features;
        for (i, s) in self.layers.iter().enumerate() {
            if s.b.is_empty() || s.w.len() != s.b.len() || s.w.iter().any(|z| z.len() != d) {
                return Err(format!("Value-Net: Schicht {i} passt nicht"));
            }
            d = s.b.len();
        }
        if d != 1 {
            return Err("Value-Net: Ausgabe muss ein Wert sein".into());
        }
        Ok(())
    }

    /// Spielwert für einen Merkmalsvektor (Rohwerte, Standardisierung innen). Bei `win`
    /// eine Wahrscheinlichkeit, bei `vp`/`rang`/`pimc` der Rohwert; höher ist immer besser.
    pub fn wert(&self, f: &[f64]) -> f64 {
        assert_eq!(
            f.len(),
            self.features,
            "Value-Net: {} Merkmale erwartet, {} übergeben",
            self.features,
            f.len()
        );
        let mut x: Vec<f64> = f
            .iter()
            .zip(&self.mean)
            .zip(&self.std)
            .map(|((v, m), s)| (v - m) / if *s > 1e-12 { *s } else { 1.0 })
            .collect();
        for (i, s) in self.layers.iter().enumerate() {
            let mut y = vec![0.0; s.b.len()];
            for (o, row) in s.w.iter().enumerate() {
                let mut sum = s.b[o];
                for (w, v) in row.iter().zip(&x) {
                    sum += w * v;
                }
                y[o] = sum;
            }
            if i + 1 < self.layers.len() {
                for v in &mut y {
                    *v = v.max(0.0);
                }
            }
            x = y;
        }
        if self.ziel == "win" {
            1.0 / (1.0 + (-x[0]).exp())
        } else {
            x[0]
        }
    }
}

fn pips(n: Option<u32>) -> f64 {
    match n {
        Some(n) if n > 0 => 6.0 - (7.0 - n as f64).abs(),
        _ => 0.0,
    }
}
fn ridx(r: &str) -> usize {
    RES.iter().position(|x| *x == r).unwrap_or(0)
}
fn fnum(v: &Value, k: &str) -> f64 {
    v.get(k).and_then(|x| x.as_f64()).unwrap_or(0.0)
}
fn fbool(v: &Value, k: &str) -> f64 {
    if v.get(k).and_then(|x| x.as_bool()) == Some(true) { 1.0 } else { 0.0 }
}
fn fhget(h: &Value, r: &str) -> f64 {
    h.get(r).and_then(|x| x.as_f64()).unwrap_or(0.0)
}

/// Öffentliche Erträge eines Spielers je Rohstoff (wie in `botplay`).
pub fn prod_of(game: &Game, q: usize) -> [f64; 5] {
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
                out[ridx(r)] += pips(hx.n) * mult;
            } else if hx.t == "gold" {
                for x in out.iter_mut() {
                    *x += pips(hx.n) * mult / 5.0;
                }
            }
        }
    }
    out
}

/// Merkmale aus der Sicht von `pid`: nur eigene Hand/Entwicklungskarten und öffentliche
/// Angaben (Bauten, Erträge, Handkartenzahlen, Bank) sowie das öffentliche Kartenwissen.
pub fn features(game: &Game, v: &Value, pid: usize) -> Vec<f64> {
    let mut f = Vec::with_capacity(200);
    let win = fnum(v, "winPoints").max(1.0);
    let players = v.get("players").and_then(|x| x.as_array()).cloned().unwrap_or_default();
    let n = players.len();
    let me = players.get(pid).cloned().unwrap_or(Value::Null);
    let my_prod = prod_of(game, pid);
    let my_prod_sum: f64 = my_prod.iter().sum();
    let current = game.S.sbp.as_ref().and_then(|s| s.pid).unwrap_or(game.S.turn);

    f.push(game.S.turn_no as f64 / 100.0);
    f.push(n as f64 / 6.0);
    f.push(win / 30.0);
    f.push(fnum(&me, "vp") / win);
    f.push(fnum(&me, "resCount") / 10.0);
    f.push(fnum(&me, "devCount") / 5.0);
    f.push(my_prod_sum / 40.0);
    let opp_vp: Vec<f64> = (0..n).filter(|q| *q != pid).map(|q| fnum(&players[q], "vp")).collect();
    let max_opp = opp_vp.iter().copied().fold(0.0, f64::max);
    let mean_opp = if opp_vp.is_empty() { 0.0 } else { opp_vp.iter().sum::<f64>() / opp_vp.len() as f64 };
    f.push(max_opp / win);
    f.push(mean_opp / win);
    let leaders = (0..n).filter(|q| *q != pid && fnum(&players[*q], "vp") >= win - 2.0).count();
    f.push(leaders as f64 / 6.0);
    f.push(current as f64 / 6.0);
    let robber_pips = |q: usize| -> f64 {
        if let Some(h) = &game.S.robber {
            if game.S.verts.iter().any(|(k, b)| b.p == q && geom::vert_hexes(k).contains(h)) {
                return game.S.hexes.get(h).map(|x| pips(x.n)).unwrap_or(0.0);
            }
        }
        0.0
    };
    let leader = (0..n).max_by(|a, b| {
        fnum(&players[*a], "vp")
            .partial_cmp(&fnum(&players[*b], "vp"))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    f.push(robber_pips(pid) / 12.0);
    f.push(leader.map(|q| robber_pips(q)).unwrap_or(0.0) / 12.0);
    f.push(game.S.dice.map(|(a, b)| (a + b) as f64).unwrap_or(0.0) / 12.0);
    f.push(if game.S.settings.variant == "klassisch" { 1.0 } else { 0.0 });
    f.push(fbool(&me, "hasLongest"));
    f.push(fbool(&me, "hasLargest"));

    let hand = v
        .get("me")
        .and_then(|m| m.get("hand"))
        .cloned()
        .unwrap_or_else(|| Value::Object(Default::default()));
    for r in RES {
        f.push(fhget(&hand, r) / 5.0);
    }
    for x in my_prod {
        f.push(x / 30.0);
    }
    let dev_playable = v
        .get("me")
        .and_then(|m| m.get("dev"))
        .and_then(|d| d.as_array())
        .map(|a| {
            a.iter()
                .filter(|x| x.get("playable").and_then(|z| z.as_bool()) == Some(true))
                .count()
        })
        .unwrap_or(0);
    f.push(dev_playable as f64 / 5.0);
    let stock = v
        .get("bank")
        .and_then(|b| b.get("stock"))
        .cloned()
        .unwrap_or_else(|| Value::Object(Default::default()));
    for r in RES {
        f.push(fhget(&stock, r).min(10.0) / 10.0);
    }

    // Gebäude je Spieler (öffentlich) einmal zählen.
    let mut sets = [0.0f64; 6];
    let mut cities = [0.0f64; 6];
    let mut roads = [0.0f64; 6];
    let mut ships = [0.0f64; 6];
    for (_, b) in &game.S.verts {
        if b.p < 6 {
            if b.k == "c" { cities[b.p] += 1.0 } else { sets[b.p] += 1.0 }
        }
    }
    for (_, b) in &game.S.edges {
        if b.p < 6 {
            if b.k == "r" { roads[b.p] += 1.0 } else { ships[b.p] += 1.0 }
        }
    }
    for q in 0..6 {
        if q < n {
            let p = &players[q];
            let prod = prod_of(game, q);
            let w = game.S.wissen.hand.get(q).copied().unwrap_or([0.0; 5]);
            f.push(fnum(p, "vp") / win);
            f.push(fnum(p, "resCount") / 10.0);
            f.push(fnum(p, "devCount") / 5.0);
            f.push(fnum(p, "walls") / 5.0);
            f.push(fnum(p, "knightsPlayed") / 5.0);
            f.push(fnum(p, "longestRoute") / 15.0);
            f.push(if current == q { 1.0 } else { 0.0 });
            f.push(if q == pid { 1.0 } else { 0.0 });
            f.push(fbool(p, "gone"));
            f.push(fbool(p, "hasLongest"));
            f.push(fbool(p, "hasLargest"));
            f.push(sets[q] / 5.0);
            f.push(cities[q] / 5.0);
            f.push(roads[q] / 15.0);
            f.push(ships[q] / 15.0);
            for x in prod {
                f.push(x / 30.0);
            }
            for x in w {
                f.push(x / 10.0);
            }
        } else {
            for _ in 0..25 {
                f.push(0.0);
            }
        }
    }
    f
}


/// Grundmerkmale ohne Strategieblock (bisheriges Modell).
pub const BASIS: usize = 183;

/// Merkmale für den CSV-Export und für Modelle mit Strategieblock.
pub fn features_mit_strategie(game: &Game, v: &Value, pid: usize) -> Vec<f64> {
    let mut f = features(game, v, pid);
    f.extend(crate::strategie::zusatz_features(game, v, pid));
    f
}

/// Zum Modell passende Merkmale: alte Modelle (183) ohne, neue Modelle mit Strategieblock.
pub fn merkmale(game: &Game, v: &Value, pid: usize, anzahl: usize) -> Vec<f64> {
    if anzahl == BASIS {
        features(game, v, pid)
    } else {
        features_mit_strategie(game, v, pid)
    }
}
