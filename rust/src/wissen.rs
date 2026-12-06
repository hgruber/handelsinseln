//! Öffentliches Kartenwissen für die Bots.
//!
//! Die Bots dürfen keine fremden Handkarten sehen. Aus öffentlichen Ereignissen lässt
//! sich aber ein Wahrscheinlichkeitsbild gewinnen: Erträge, Bauten, Bank- und Spielerhandel,
//! Monopol, Abwürfe, Raub und Startrohstoffe. `Kartenwissen` hält je Spieler und Rohstoff
//! eine erwartete Kartenzahl; die Summe entspricht immer der öffentlichen Handkartenzahl.
//!
//! Regeln:
//! * Was sicher auf der Hand liegt (etwa die Karten eines Angebots), zählt 1.
//! * Wird aus mehreren möglichen Karten eine unbekannte abgezogen (Raub, Abwurf), verliert
//!   jede Kandidatenkarte anteilig – bei zwei Karten also je 0,5.
//! * Reicht das Wissen nicht für alle Karten, füllt die eigene Produktion die Lücke
//!   (öffentliche Felder und Würfelzahlen). Das ist der Ausgangspunkt jeder Schätzung.
use indexmap::IndexMap;

use crate::game::Game;
use crate::geom;
use crate::model::Hand;
use crate::rules::{terrain_res, RES};

fn pips(n: Option<u32>) -> f64 {
    match n {
        Some(n) if n > 0 => 6.0 - (7.0 - n as f64).abs(),
        _ => 0.0,
    }
}

fn idx(r: &str) -> usize {
    RES.iter().position(|x| *x == r).unwrap_or(0)
}

/// Karten als Array in der Reihenfolge von `RES`.
pub fn karten(c: &IndexMap<String, u32>) -> [f64; 5] {
    let mut out = [0.0; 5];
    for (r, n) in c {
        out[idx(r)] = *n as f64;
    }
    out
}

/// Hand als Array in der Reihenfolge von `RES`.
pub fn hand_karten(h: &Hand) -> [f64; 5] {
    let mut out = [0.0; 5];
    for (i, r) in RES.iter().enumerate() {
        out[i] = h.get(r) as f64;
    }
    out
}

impl Game {
    /// Vektoren an die Spielerzahl anpassen (ältere Spielstände haben noch kein Wissen).
    fn wissen_platz(&mut self) {
        let n = self.S.players.len();
        if self.S.wissen.hand.len() < n {
            self.S.wissen.hand.resize(n, [0.0; 5]);
            self.S.wissen.sicher.resize(n, [0.0; 5]);
        }
    }

    /// Erwartete Erträge eines Spielers je Rohstoff – die öffentliche Ausgangslage.
    pub fn wissen_prior(&self, pid: usize) -> [f64; 5] {
        let mut p = [0.08; 5];
        for (k, b) in &self.S.verts {
            if b.p != pid {
                continue;
            }
            let mult = if b.k == "c" { 2.0 } else { 1.0 };
            for h in geom::vert_hexes(k) {
                let hx = match self.S.hexes.get(&h) {
                    Some(h) => h,
                    None => continue,
                };
                if let Some(r) = terrain_res(&hx.t) {
                    p[idx(r)] += pips(hx.n) * mult;
                } else if hx.t == "gold" {
                    // Gold liefert eine frei wählbare Karte: gleichmäßig auf alle Rohstoffe.
                    for x in p.iter_mut() {
                        *x += pips(hx.n) * mult / 5.0;
                    }
                }
            }
        }
        p
    }

    /// Alle Schätzungen auf die aktuellen Handkartenzahlen bringen.
    pub fn wissen_vorbereiten(&mut self) {
        self.wissen_platz();
        for p in 0..self.S.players.len() {
            self.wissen_normalisieren(p);
        }
    }

    /// Summe je Spieler auf die bekannte Handkartenzahl bringen.
    pub fn wissen_normalisieren(&mut self, pid: usize) {
        self.wissen_platz();
        let h = self.hand_size(pid) as f64;
        let prior = self.wissen_prior(pid);
        let (w, s) = (&mut self.S.wissen.hand[pid], &mut self.S.wissen.sicher[pid]);
        for i in 0..5 {
            w[i] = w[i].max(0.0);
            s[i] = s[i].clamp(0.0, w[i]);
        }
        // Widersprüchliches Wissen (mehr sichere Karten als die Hand fasst) anteilig kürzen.
        let ssum: f64 = s.iter().sum();
        if ssum > h + 1e-9 {
            let f = if ssum > 0.0 { h / ssum } else { 0.0 };
            for i in 0..5 {
                s[i] *= f;
                w[i] = w[i].max(s[i]);
            }
        }
        let sum: f64 = w.iter().sum();
        if sum < h - 1e-9 {
            let ps: f64 = prior.iter().sum();
            let add = h - sum;
            for i in 0..5 {
                w[i] += if ps > 0.0 { add * prior[i] / ps } else { add / 5.0 };
            }
        } else if sum > h + 1e-9 {
            let excess = sum - h;
            let frei: f64 = (0..5).map(|i| (w[i] - s[i]).max(0.0)).sum();
            if frei >= excess - 1e-9 && frei > 0.0 {
                for i in 0..5 {
                    w[i] -= excess * (w[i] - s[i]).max(0.0) / frei;
                }
            } else {
                let f = if sum > 0.0 { h / sum } else { 0.0 };
                for i in 0..5 {
                    w[i] *= f;
                    s[i] = s[i].min(w[i]);
                }
            }
        }
    }

    /// Öffentlich belegte Karten als sicher vermerken (Angebot, Zusage, Gegenangebot).
    /// Der Überschuss wird aus den unsicheren Anteilen genommen, sichere Karten bleiben.
    pub fn wissen_sicher(&mut self, pid: usize, cards: &[f64; 5]) {
        self.wissen_platz();
        let h = self.hand_size(pid) as f64;
        {
            let (w, s) = (&mut self.S.wissen.hand[pid], &mut self.S.wissen.sicher[pid]);
            for i in 0..5 {
                if cards[i] > 0.0 {
                    s[i] = s[i].max(cards[i]);
                    w[i] = w[i].max(s[i]);
                }
            }
            let sum: f64 = w.iter().sum();
            if sum > h + 1e-9 {
                let excess = sum - h;
                let frei: f64 = (0..5).map(|i| (w[i] - s[i]).max(0.0)).sum();
                if frei >= excess - 1e-9 && frei > 0.0 {
                    for i in 0..5 {
                        w[i] -= excess * (w[i] - s[i]).max(0.0) / frei;
                    }
                } else {
                    for i in 0..5 {
                        w[i] = s[i];
                    }
                    let ssum: f64 = w.iter().sum();
                    if ssum > h + 1e-9 {
                        let f = h / ssum;
                        for i in 0..5 {
                            w[i] *= f;
                            s[i] *= f;
                        }
                    }
                }
            }
        }
        self.wissen_normalisieren(pid);
    }

    /// Sichere Karten hinzufügen (Ertrag, Goldwahl, Bankkauf, Startrohstoffe).
    pub fn wissen_geben(&mut self, pid: usize, cards: &[f64; 5], sicher: bool) {
        self.wissen_platz();
        {
            let (w, s) = (&mut self.S.wissen.hand[pid], &mut self.S.wissen.sicher[pid]);
            for i in 0..5 {
                w[i] += cards[i];
                if sicher {
                    s[i] += cards[i];
                }
            }
        }
        self.wissen_normalisieren(pid);
    }

    /// Karten ausgeben (Bau, Bankhandel, Spielerhandel). Fehlt Wissen, wird der Rest
    /// aus den unsicheren Anteilen genommen; die Summe bleibt die neue Handkartenzahl.
    pub fn wissen_ausgeben(&mut self, pid: usize, cards: &[f64; 5]) {
        self.wissen_platz();
        {
            let (w, s) = (&mut self.S.wissen.hand[pid], &mut self.S.wissen.sicher[pid]);
            for i in 0..5 {
                w[i] = (w[i] - cards[i]).max(0.0);
                s[i] = (s[i] - cards[i]).max(0.0);
            }
        }
        self.wissen_normalisieren(pid);
    }

    /// Eine unbekannte Karte geht vom Räuber zum Dieb über. Die Wahrscheinlichkeit
    /// verteilt sich nach dem bisherigen Bild; bei zwei Kandidaten also je 0,5.
    pub fn wissen_raub(&mut self, von: usize, an: usize) {
        self.wissen_platz();
        let mut dist = [0.2; 5];
        {
            let w = &self.S.wissen.hand[von];
            let sum: f64 = w.iter().sum();
            if sum > 0.0 {
                for i in 0..5 {
                    dist[i] = w[i] / sum;
                }
            }
        }
        {
            let mut wv = self.S.wissen.hand[von];
            let mut wa = self.S.wissen.hand[an];
            let mut sa = self.S.wissen.sicher[an];
            for i in 0..5 {
                wv[i] = (wv[i] - dist[i]).max(0.0);
                wa[i] += dist[i];
                // Nur wenn die Karte mit Sicherheit diese war, ist sie auch beim Dieb sicher.
                if dist[i] >= 0.999 {
                    sa[i] += dist[i];
                }
            }
            self.S.wissen.hand[von] = wv;
            // Welche Karte geraubt wurde, ist unbekannt: keine Karte des Opfers ist mehr sicher.
            self.S.wissen.sicher[von] = [0.0; 5];
            self.S.wissen.hand[an] = wa;
            self.S.wissen.sicher[an] = sa;
        }
        self.wissen_normalisieren(von);
        self.wissen_normalisieren(an);
    }

    /// `n` unbekannte Karten abwerfen (nach einer 7). Anteilig nach dem bisherigen Bild.
    pub fn wissen_abwurf(&mut self, pid: usize, n: f64) {
        self.wissen_platz();
        let sum: f64 = self.S.wissen.hand[pid].iter().sum();
        if sum <= 0.0 || n <= 0.0 {
            return;
        }
        {
            let (w, s) = (&mut self.S.wissen.hand[pid], &mut self.S.wissen.sicher[pid]);
            for i in 0..5 {
                let d = n * w[i] / sum;
                w[i] = (w[i] - d).max(0.0);
            }
            // Welche Karten abgeworfen wurden, ist unbekannt: keine Karte ist mehr sicher.
            *s = [0.0; 5];
        }
        self.wissen_normalisieren(pid);
    }

    /// Monopol: alle anderen verlieren ihren Bestand des Rohstoffs, der Spieler erhält ihn.
    /// Nach dem Monopol ist der Rohstoff bei allen anderen sicher auf null; die übrigen
    /// Schätzungen werden auf die neue Handkartenzahl gebracht, ohne ihn wieder aufzufüllen.
    pub fn wissen_monopol(&mut self, pid: usize, res_idx: usize, total: f64) {
        self.wissen_platz();
        for q in 0..self.S.players.len() {
            if q == pid {
                continue;
            }
            let h = self.hand_size(q) as f64;
            let prior = self.wissen_prior(q);
            let (w, s) = (&mut self.S.wissen.hand[q], &mut self.S.wissen.sicher[q]);
            w[res_idx] = 0.0;
            s[res_idx] = 0.0;
            let others: f64 = (0..5).filter(|i| *i != res_idx).map(|i| w[i].max(0.0)).sum();
            if others > 0.0 {
                let f = h / others;
                for i in 0..5 {
                    if i == res_idx {
                        continue;
                    }
                    w[i] = w[i].max(0.0) * f;
                    // Mehr unerwartete Karten machen nicht sicherer, weniger schon.
                    s[i] = (s[i].max(0.0) * f.min(1.0)).min(w[i]);
                }
            } else if h > 0.0 {
                let ps: f64 = (0..5).filter(|i| *i != res_idx).map(|i| prior[i].max(0.0)).sum();
                for i in 0..5 {
                    if i == res_idx {
                        continue;
                    }
                    w[i] = if ps > 0.0 { h * prior[i].max(0.0) / ps } else { h / 4.0 };
                    s[i] = 0.0;
                }
            }
            self.wissen_normalisieren(q);
        }
        self.S.wissen.hand[pid][res_idx] += total;
        self.S.wissen.sicher[pid][res_idx] += total;
        self.wissen_normalisieren(pid);
    }

    /// Erwartete Kartenzahl eines Rohstoffs über alle Mitspieler.
    pub fn wissen_erwartet(&self, pid: usize, res_idx: usize) -> f64 {
        (0..self.S.players.len())
            .filter(|q| *q != pid)
            .map(|q| self.S.wissen.hand.get(q).map(|x| x[res_idx]).unwrap_or(0.0))
            .sum()
    }
}
