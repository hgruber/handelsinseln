//! Bot-Arena: Partien nur mit Bots, ohne Server, zum Messen der Spielstärke.
//!
//! Aufruf: `arena [--partien N] [--seed S] [--spieler a,b,c] [--regeln JSON]`
//! Spielertypen: `baumeister`, `haendler`, `ritter` (Strategie-Bots), `test` (einfacher Testspieler aus bot.rs)
//! und `auto` (Auto-Modus wie bei Abwesenden: nur Pflichten). `typ/stufe` setzt die Bot-Stärke
//! (leicht, mittel, stark; Standard stark), z. B. `ritter/leicht`. Der Typ wählt nur den Platz (Name, Avatar):
//! jeder Bot würfelt seinen Spielstil je Partie neu.
//! Die Sitzreihenfolge rotiert von Partie zu Partie, damit kein Typ dauerhaft beginnt.
//! `--regeln` ist ein Einstellungs-Patch wie in der Lobby, z. B. '{"variant":"nebel"}'.
//! `--export DATEI` schreibt je Zug des aktiven Spielers eine Merkmalszeile mit dem
//! späteren Spielausgang (CSV, für das Value-Net); es werden nur Informationen der
//! eigenen Sicht und das öffentliche Kartenwissen verwendet.
#![allow(non_snake_case)]

use std::fs::File;
use std::io::{BufWriter, Write};
use std::sync::{Arc, Mutex};

use handelsinseln::bot::bot_act;
use handelsinseln::botplay::{bot_play_with, BotParams};
use handelsinseln::game::Game;
use handelsinseln::pimc::{self, KandidatSample, Konfig};
use handelsinseln::rng::Rng;
use handelsinseln::value_net::{features_mit_strategie, Netz};
use handelsinseln::wissen::hand_karten;
use indexmap::IndexMap;
use serde_json::Value;

const COLORS: [&str; 6] = ["rot", "blau", "orange", "weiss", "gruen", "violett"];
const MAX_AKTIONEN: u32 = 30_000;
const TAKT_MS: i64 = 800;

/// Value-Net-Ausgabe: eine CSV-Zeile je Zug des aktiven Spielers. Der Kopf entsteht
/// beim ersten Satz, damit die Merkmalszahl nur an einer Stelle gepflegt werden muss.
struct Export {
    w: BufWriter<File>,
    kopf: bool,
    nf: Option<usize>,
}

/// Distillations-Ausgabe: je PIMC-Entscheidung und Kandidat eine Zeile mit den Merkmalen
/// nach der Aktion und dem Wert der Suche.
struct PimcExport {
    w: BufWriter<File>,
    kopf: bool,
    nf: Option<usize>,
}


#[derive(Default)]
struct Bucket {
    n: u64,
    l1: f64,
    uniform_l1: f64,
    unsicher: f64,
    karten: u64,
    falsch_null: u64,
    falsch_null_res: [u64; 5],
    sicher_falsch: u64,
    top_hit: u64,
    bias: [f64; 5],
    h_sum: f64,
}

#[derive(Default)]
struct WissenWert {
    n: u64,
    l1: f64,
    uniform_l1: f64,
    unsicher: f64,
    karten: u64,
    falsch_null: u64,
    falsch_null_res: [u64; 5],
    sicher_falsch: u64,
    top_hit: u64,
    bias: [f64; 5],
    h_sum: f64,
    summenfehler: u64,
    buckets: [Bucket; 5],
}

impl WissenWert {
    fn add(&mut self, o: &WissenWert) {
        self.n += o.n;
        self.l1 += o.l1;
        self.uniform_l1 += o.uniform_l1;
        self.unsicher += o.unsicher;
        self.karten += o.karten;
        self.falsch_null += o.falsch_null;
        for i in 0..5 {
            self.falsch_null_res[i] += o.falsch_null_res[i];
        }
        self.sicher_falsch += o.sicher_falsch;
        self.top_hit += o.top_hit;
        self.h_sum += o.h_sum;
        self.summenfehler += o.summenfehler;
        for i in 0..5 {
            self.bias[i] += o.bias[i];
        }
        for i in 0..5 {
            self.buckets[i].n += o.buckets[i].n;
            self.buckets[i].l1 += o.buckets[i].l1;
            self.buckets[i].uniform_l1 += o.buckets[i].uniform_l1;
            self.buckets[i].unsicher += o.buckets[i].unsicher;
            self.buckets[i].karten += o.buckets[i].karten;
            self.buckets[i].falsch_null += o.buckets[i].falsch_null;
            for j in 0..5 {
                self.buckets[i].falsch_null_res[j] += o.buckets[i].falsch_null_res[j];
            }
            self.buckets[i].sicher_falsch += o.buckets[i].sicher_falsch;
            self.buckets[i].top_hit += o.buckets[i].top_hit;
            self.buckets[i].h_sum += o.buckets[i].h_sum;
            for j in 0..5 {
                self.buckets[i].bias[j] += o.buckets[i].bias[j];
            }
        }
    }

    fn aufnehmen(&mut self, g: &mut Game) {
        let n = g.S.players.len();
        // Erst prüfen, ob die Summen ohne Ausgleich stimmen – das ist die eigentliche Zusage.
        for pid in 0..n {
            let b = match g.S.wissen.hand.get(pid) {
                Some(b) => b,
                None => continue,
            };
            let h = g.hand_size(pid) as f64;
            if (b.iter().sum::<f64>() - h).abs() > 1e-6 {
                self.summenfehler += 1;
            }
        }
        g.wissen_vorbereiten();
        for pid in 0..n {
            let h = g.hand_size(pid) as f64;
            if h <= 0.0 {
                continue;
            }
            let b = g.S.wissen.hand[pid];
            let s = g.S.wissen.sicher[pid];
            let t = hand_karten(&g.pl(pid).hand);
            let l1: f64 = (0..5).map(|i| (b[i] - t[i]).abs()).sum();
            let abw: f64 = l1 / (2.0 * h);
            let uni: f64 = (0..5).map(|i| (h / 5.0 - t[i]).abs()).sum::<f64>() / (2.0 * h);
            let u = (1.0 - s.iter().sum::<f64>() / h).clamp(0.0, 1.0);
            let bmax = b.iter().fold(f64::NEG_INFINITY, |a, x| a.max(*x));
            let tmax = t.iter().fold(f64::NEG_INFINITY, |a, x| a.max(*x));
            let top_hit = (0..5).any(|i| (b[i] - bmax).abs() < 1e-9 && (t[i] - tmax).abs() < 1e-9);
            let mut falsch_null = 0u64;
            let mut falsch_null_res = [0u64; 5];
            let mut sicher_falsch = 0u64;
            for i in 0..5 {
                if b[i] < 0.05 && t[i] > 0.5 {
                    falsch_null += 1;
                    falsch_null_res[i] += 1;
                }
                if s[i] > 0.95 && t[i] < 0.5 {
                    sicher_falsch += 1;
                }
            }
            let karten: u64 = t.iter().map(|x| *x as u64).sum();
            self.n += 1;
            self.l1 += abw;
            self.uniform_l1 += uni;
            self.unsicher += u;
            self.karten += karten;
            self.falsch_null += falsch_null;
            for i in 0..5 {
                self.falsch_null_res[i] += falsch_null_res[i];
            }
            self.sicher_falsch += sicher_falsch;
            self.top_hit += top_hit as u64;
            self.h_sum += h;
            for i in 0..5 {
                self.bias[i] += b[i] - t[i];
            }
            let idx = if u < 1e-9 {
                0
            } else if u < 0.25 {
                1
            } else if u < 0.5 {
                2
            } else if u < 0.75 {
                3
            } else {
                4
            };
            let bk = &mut self.buckets[idx];
            bk.n += 1;
            bk.l1 += abw;
            bk.uniform_l1 += uni;
            bk.unsicher += u;
            bk.karten += karten;
            bk.falsch_null += falsch_null;
            for i in 0..5 {
                bk.falsch_null_res[i] += falsch_null_res[i];
            }
            bk.sicher_falsch += sicher_falsch;
            bk.top_hit += top_hit as u64;
            bk.h_sum += h;
            for i in 0..5 {
                bk.bias[i] += b[i] - t[i];
            }
        }
    }

    fn zeile(
        &self,
        n: u64,
        l1: f64,
        uniform_l1: f64,
        unsicher: f64,
        karten: u64,
        falsch_null: u64,
        sicher_falsch: u64,
        top_hit: u64,
        bias: &[f64; 5],
        h_sum: f64,
    ) -> String {
        if n == 0 {
            return "Keine Beobachtungen.".to_string();
        }
        let abw = 100.0 * l1 / n as f64;
        let u = 100.0 * unsicher / n as f64;
        let uni = 100.0 * uniform_l1 / n as f64;
        let fz = if karten > 0 { 1000.0 * falsch_null as f64 / karten as f64 } else { 0.0 };
        let sf = if karten > 0 { 1000.0 * sicher_falsch as f64 / karten as f64 } else { 0.0 };
        let top = 100.0 * top_hit as f64 / n as f64;
        let bias_max = if h_sum > 0.0 {
            100.0 * bias.iter().fold(0.0f64, |a, x| a.max(x.abs())) / h_sum
        } else {
            0.0
        };
        format!("{abw:6.1}%  {u:5.1}%  {uni:6.1}%  {top:5.1}%  {bias_max:5.1}  {fz:7.1}  {sf:7.1}  {n:8}")
    }

    fn ausgeben(&self) {
        if self.n == 0 {
            return;
        }
        println!("Wissensprüfung: {} Beobachtungen", self.n);
        println!(
            "{:<14} {:>7} {:>7} {:>7} {:>6} {:>6} {:>7} {:>7} {:>8}",
            "Unsicherheit", "Ø Abw", "Ø Uns", "Gleich", "Top-1", "Bias", "Falsch-0", "Sicher-X", "Fälle"
        );
        println!(
            "{:<14} {}",
            "gesamt",
            self.zeile(
                self.n,
                self.l1,
                self.uniform_l1,
                self.unsicher,
                self.karten,
                self.falsch_null,
                self.sicher_falsch,
                self.top_hit,
                &self.bias,
                self.h_sum,
            )
        );
        let namen = ["sicher (0 %)", "unter 25 %", "25–50 %", "50–75 %", "ab 75 %"];
        for (i, b) in self.buckets.iter().enumerate() {
            if b.n > 0 {
                println!(
                    "{:<14} {}",
                    namen[i],
                    self.zeile(
                        b.n,
                        b.l1,
                        b.uniform_l1,
                        b.unsicher,
                        b.karten,
                        b.falsch_null,
                        b.sicher_falsch,
                        b.top_hit,
                        &b.bias,
                        b.h_sum,
                    )
                );
            }
        }
        println!(
            "Summenfehler (Wissen != Handkartenzahl vor dem Ausgleich): {}",
            self.summenfehler
        );
        let res = ["Holz", "Lehm", "Wolle", "Getreide", "Erz"];
        let mut teile: Vec<String> = Vec::new();
        for (i, r) in res.iter().enumerate() {
            teile.push(format!("{} {}", r, self.falsch_null_res[i]));
        }
        println!("Falsch-0 je Rohstoff (gesamt): {}", teile.join(", "));
        let mut teile: Vec<String> = Vec::new();
        for (i, r) in res.iter().enumerate() {
            teile.push(format!("{} {}", r, self.buckets[4].falsch_null_res[i]));
        }
        println!("davon im höchsten Unsicherheitsbereich: {}", teile.join(", "));
        println!("Gleich = Abweichung einer Gleichverteilung, Top-1 = häufigster echter Rohstoff richtig,");
        println!("Bias = größter systematischer Fehler in Prozentpunkten; Falsch-0/Sicher-X je 1000 Karten.");
    }
}

#[derive(Default)]
struct Wertung {
    partien: u32,
    siege: u32,
    punkte: u64,
    handel_spieler: u64,
    handel_bank: u64,
}

struct Ergebnis {
    sieger: Option<usize>,
    punkte: Vec<i64>,
    handel: Vec<(u32, u32)>,
    zuege: u64,
    aktionen: u32,
    dauer_ms: u64,
    wissen: WissenWert,
}

/// Spielertyp `typ[/stufe][@parameterdatei]`: Strategie-Bot, `test` (Testspieler) oder
/// `auto` (Auto-Modus). Eine Parameterdatei setzt den Spielstil fest und lädt die
/// Strategieparameter (z. B. `ritter@champion.json`).
#[derive(Clone)]
struct Typ {
    base: String,
    label: String,
    stufe: Option<String>,
    params: Option<BotParams>,
}

fn typ(k: &str) -> Typ {
    let (spec, datei) = match k.rsplit_once('@') {
        Some((a, b)) => (a, Some(b)),
        None => (k, None),
    };
    let params = datei.map(|pfad| {
        let text = std::fs::read_to_string(pfad).unwrap_or_else(|e| {
            eprintln!("Parameterdatei {pfad}: {e}");
            std::process::exit(2)
        });
        serde_json::from_str(&text).unwrap_or_else(|e| {
            eprintln!("Parameterdatei {pfad}: {e}");
            std::process::exit(2)
        })
    });
    let mut it = spec.splitn(2, '/');
    Typ {
        base: it.next().unwrap_or("").to_string(),
        label: k.to_string(),
        stufe: it.next().map(|x| x.to_string()),
        params,
    }
}

fn partie(
    typen: &[Typ],
    seed: u32,
    regeln: &Value,
    messen: bool,
    zeitlimit_ms: u64,
    export: Option<&Arc<Mutex<Export>>>,
    export_pimc: Option<&Arc<Mutex<PimcExport>>>,
    wert: Option<&Arc<Netz>>,
    wert_bau: Option<&Arc<Netz>>,
    konfig: &Konfig,
    zaehler: &pimc::Zaehler,
) -> Result<Ergebnis, String> {
    let rnd = Arc::new(Mutex::new(Rng::seeded(seed)));
    let mut wissen = WissenWert::default();
    let mut g = Game::new(rnd.clone(), "arena", "Arena");
    g.join("Arena", COLORS[0], None, None).map_err(|e| e.0)?;
    for i in 1..typen.len() {
        let p = g.new_player(&format!("Bot{i}"), COLORS[i], "biber", None);
        g.S.players.push(p);
    }
    for (i, t) in typen.iter().enumerate() {
        let p = &mut g.S.players[i];
        p.name = format!("P{i}");
        match t.base.as_str() {
            "auto" => p.auto = true,
            "test" => p.bot = None,
            b => {
                p.bot = Some(b.to_string());
                p.bot_level = t.stufe.clone();
            }
        }
    }
    g.S.settings.planned_players = typen.len() as u32;
    g.regen();
    if regeln.as_object().map(|o| !o.is_empty()).unwrap_or(false) {
        g.set_settings(0, regeln).map_err(|e| e.0)?;
    }
    g.start(0).map_err(|e| e.0)?;

    let standard = BotParams::default();
    let params_all: Vec<&BotParams> =
        typen.iter().map(|t| t.params.as_ref().unwrap_or(&standard)).collect();
    let start = std::time::Instant::now();
    let mut now: i64 = 1_000_000;
    let mut aktionen = 0u32;
    let mut leer = 0u32;
    let mut export_rows: Vec<(usize, u64, Vec<f64>)> = Vec::new();
    let mut pimc_rows: Vec<KandidatSample> = Vec::new();
    let mut letzte_export_runde: u64 = 0;
    while g.S.phase != "ended" {
        // Ein zähes Spiel darf die ganze Auswertung nicht blockieren (Tuning mit fester Wanduhr).
        if zeitlimit_ms > 0 && start.elapsed().as_millis() as u64 > zeitlimit_ms {
            return Err(format!("Zeitlimit nach {aktionen} Aktionen"));
        }
        let mut changed = false;
        for (pid, t) in typen.iter().enumerate() {
            if g.S.phase == "ended" {
                break;
            }
            // Value-Net: je Zug des aktiven Spielers eine Momentaufnahme vor der ersten Aktion.
            if export.is_some()
                && g.S.phase == "main"
                && g.S.turn == pid
                && g.S.sbp.is_none()
                && g.S.turn_no != letzte_export_runde
            {
                g.wissen_vorbereiten();
                let vv = g.view(Some(pid));
                if vv.get("step").and_then(|s| s.as_str()) == Some("roll") {
                    export_rows.push((pid, g.S.turn_no, features_mit_strategie(&g, &vv, pid)));
                    letzte_export_runde = g.S.turn_no;
                }
            }
            // Auto-Modus: der Server erledigt die Pflichten selbst (wie bei Abwesenden).
            let r = match t.base.as_str() {
                "auto" => Ok(false),
                "test" => bot_act(&mut g, pid, &rnd, false),
                "wert" if wert.is_some() => {
                    match pimc::zug(
                        &mut g,
                        pid,
                        &params_all,
                        wert.unwrap(),
                        wert_bau.map(|n| n.as_ref()),
                        &rnd,
                        now,
                        konfig,
                        zaehler,
                        if export_pimc.is_some() { Some(&mut pimc_rows) } else { None },
                    ) {
                        Err(_) => bot_act(&mut g, pid, &rnd, true),
                        ok => ok,
                    }
                }
                _ => {
                    let r = bot_play_with(&mut g, pid, None, &rnd, now, t.params.as_ref().unwrap_or(&standard));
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
            if messen && (g.S.phase == "setup" || g.S.phase == "main") {
                wissen.aufnehmen(&mut g);
            }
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
    if let Some(out) = export {
        let win_pts = g.S.settings.win_points as f64;
        let winner = g.S.winner;
        let mut w = out.lock().unwrap();
        for (pid, turn, feats) in export_rows {
            if !w.kopf {
                write!(w.w, "game,pid,turn,y_win,y_vp").map_err(|e| e.to_string())?;
                for i in 0..feats.len() {
                    write!(w.w, ",f{i}").map_err(|e| e.to_string())?;
                }
                writeln!(w.w).map_err(|e| e.to_string())?;
                w.kopf = true;
                w.nf = Some(feats.len());
            }
            if let Some(nf) = w.nf {
                if nf != feats.len() {
                    return Err(format!("Merkmalszahl {nf} != {}", feats.len()));
                }
            }
            let y_win = if winner == Some(pid) { 1.0 } else { 0.0 };
            let y_vp = (g.vp(pid) + g.hidden_vp(pid) as i64) as f64 / win_pts.max(1.0);
            write!(w.w, "{seed},{pid},{turn},{y_win:.1},{y_vp:.6}").map_err(|e| e.to_string())?;
            for x in feats {
                write!(w.w, ",{x:.6}").map_err(|e| e.to_string())?;
            }
            writeln!(w.w).map_err(|e| e.to_string())?;
        }
    }
    if let Some(out) = export_pimc {
        let mut w = out.lock().unwrap();
        for s in pimc_rows {
            if !w.kopf {
                write!(w.w, "game,pid,turn,art,kandidat,y_pimc").map_err(|e| e.to_string())?;
                for i in 0..s.merkmale.len() {
                    write!(w.w, ",f{i}").map_err(|e| e.to_string())?;
                }
                writeln!(w.w).map_err(|e| e.to_string())?;
                w.kopf = true;
                w.nf = Some(s.merkmale.len());
            }
            if let Some(nf) = w.nf {
                if nf != s.merkmale.len() {
                    return Err(format!("Merkmalszahl {nf} != {}", s.merkmale.len()));
                }
            }
            write!(w.w, "{seed},{},{},{},{},{:.6}", s.pid, s.turn, s.art, s.kandidat, s.wert)
                .map_err(|e| e.to_string())?;
            for x in s.merkmale {
                write!(w.w, ",{x:.6}").map_err(|e| e.to_string())?;
            }
            writeln!(w.w).map_err(|e| e.to_string())?;
        }
    }
    Ok(Ergebnis {
        sieger: g.S.winner,
        punkte: (0..typen.len()).map(|p| g.vp(p)).collect(),
        handel: (0..typen.len())
            .map(|p| {
                g.S.stats
                    .as_ref()
                    .and_then(|s| s.players.get(p))
                    .map(|x| (x.trades_player, x.trades_bank))
                    .unwrap_or((0, 0))
            })
            .collect(),
        zuege: g.S.turn_no,
        aktionen,
        dauer_ms: start.elapsed().as_millis() as u64,
        wissen,
    })
}

/// 95-%-Wilson-Bereich einer Siegquote (Anteil, nicht Prozent).
fn wilson(k: u32, n: u32) -> (f64, f64) {
    if n == 0 {
        return (0.0, 0.0);
    }
    let z: f64 = 1.959_963_984_540_054;
    let n = n as f64;
    let p = k as f64 / n;
    let d = 1.0 + z * z / n;
    let c = p + z * z / (2.0 * n);
    let s = z * (p * (1.0 - p) / n + z * z / (4.0 * n * n)).sqrt();
    ((c - s) / d, (c + s) / d)
}

fn main() {
    let mut partien = 300u32;
    let mut seed = 1u32;
    let mut spieler = "baumeister,haendler,ritter".to_string();
    let mut regeln = Value::Object(Default::default());
    let mut messen = false;
    let mut json = false;
    let mut jobs_max = 0usize;
    let mut zeitlimit: u64 = 0;
    let mut export_pfad: Option<String> = None;
    let mut export_pimc_pfad: Option<String> = None;
    let mut ergebnisse_pfad: Option<String> = None;
    let mut wert_pfad: Option<String> = None;
    let mut wert_bau_pfad: Option<String> = None;
    let mut direkt = false;
    let mut direkt_bauten = false;
    let mut pimc_alle = false;
    let mut pimc_alle_ohne: Vec<String> = Vec::new();
    let mut welten: usize = 4;
    let mut kandidaten: usize = 6;
    let mut pimc_aktionen: u32 = 200;
    let mut pimc_bauten = pimc::Bauten::ALLE;
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    let wert = |i: usize| -> String {
        args.get(i + 1).cloned().unwrap_or_else(|| {
            eprintln!("Wert fehlt nach {}", args[i]);
            std::process::exit(2)
        })
    };
    while i < args.len() {
        if args[i] == "--wissen" {
            messen = true;
            i += 1;
            continue;
        }
        if args[i] == "--json" {
            json = true;
            i += 1;
            continue;
        }
        if args[i] == "--direkt" {
            direkt = true;
            i += 1;
            continue;
        }
        if args[i] == "--direkt-bauten" {
            direkt_bauten = true;
            i += 1;
            continue;
        }
        if args[i] == "--pimc-alle" {
            pimc_alle = true;
            i += 1;
            continue;
        }
        if args[i] == "--params-dump" {
            let mut p = BotParams::default();
            p.style = Some([1.0 / 3.0, 1.0 / 3.0, 1.0 / 3.0]);
            println!("{}", serde_json::to_string_pretty(&p).unwrap());
            return;
        }
        match args[i].as_str() {
            "--partien" => partien = wert(i).parse().expect("--partien: Zahl erwartet"),
            "--seed" => seed = wert(i).parse().expect("--seed: Zahl erwartet"),
            "--spieler" => spieler = wert(i),
            "--regeln" => regeln = serde_json::from_str(&wert(i)).expect("--regeln: JSON erwartet"),
            "--jobs" => jobs_max = wert(i).parse().expect("--jobs: Zahl erwartet"),
            "--zeitlimit" => zeitlimit = wert(i).parse().expect("--zeitlimit: Sekunden erwartet"),
            "--export" => export_pfad = Some(wert(i)),
            "--export-pimc" => export_pimc_pfad = Some(wert(i)),
            "--ergebnisse" => ergebnisse_pfad = Some(wert(i)),
            "--wert" => wert_pfad = Some(wert(i)),
            "--wert-bau" => wert_bau_pfad = Some(wert(i)),
            "--welten" => welten = wert(i).parse().expect("--welten: Zahl erwartet"),
            "--kandidaten" => kandidaten = wert(i).parse().expect("--kandidaten: Zahl erwartet"),
            "--pimc-aktionen" => pimc_aktionen = wert(i).parse().expect("--pimc-aktionen: Zahl erwartet"),
            "--pimc-bauten" => {
                pimc_bauten = pimc::Bauten::aus_text(&wert(i)).unwrap_or_else(|e| {
                    eprintln!("{e}");
                    std::process::exit(2)
                })
            }
            "--pimc-alle-ohne" => {
                pimc_alle_ohne = wert(i)
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect()
            }
            "-h" | "--help" => {
                println!(
                    "Aufruf: arena [--partien N] [--seed S] [--spieler a,b,c] [--regeln JSON] [--jobs N] [--zeitlimit SEK] [--json] [--export DATEI] [--export-pimc DATEI] [--direkt] [--direkt-bauten] [--wert-bau DATEI] [--pimc-alle] [--pimc-alle-ohne LISTE] [--wissen] [--wert DATEI] [--welten K] [--kandidaten N] [--pimc-aktionen N] [--pimc-bauten LISTE] [--params-dump]"
                );
                println!("Typen: baumeister, haendler, ritter, wert, test, auto; Stärke je Platz mit typ/stufe (leicht, mittel, stark).");
                println!("Parameter je Platz mit typ@datei.json (z. B. ritter@champion.json); --params-dump gibt die Standardwerte aus.");
                println!("Ein Typ darf mehrfach vorkommen. --wissen prüft das öffentliche Kartenwissen gegen die echten Hände.");
                println!("--json gibt eine maschinenlesbare Zusammenfassung mit 95-%-Bereich aus.");
                println!("--zeitlimit bricht zähe Partien nach SEK Sekunden ab (0 = ohne Grenze; gut fürs Tuning).");
                println!("--export schreibt je Zug eine Merkmalszeile mit Spielausgang als CSV (Value-Net).");
                println!("--export-pimc schreibt je PIMC-Entscheidung und Kandidat Merkmale und Suchwert (Distillation).");
                println!("--direkt bewertet die Kandidaten ohne Rollouts direkt mit dem Netz (Distillation).");
                println!("--direkt-bauten bewertet nur Bauentscheidungen direkt, die übrigen Arten weiter über Rollouts (Hybrid); --wert-bau lädt dafür das Q-Modell, --wert das Zustandsmodell für die Rollouts.");
                println!("--ergebnisse schreibt je beendeter Partie Seed und Sieger-Label als CSV (A/B-Auswertung).");
                println!("--wert lädt ein Value-Net (JSON); Typ wert vergleicht damit Bauplätze über K Welten (--welten, --kandidaten).");
                println!("--pimc-bauten begrenzt den Vergleich auf siedlung,stadt,strasse,schiff,aufbau,raeuber,stehlen; --kandidaten 0 schaltet ihn ab.");
                println!("--pimc-alle vergleicht alle legalen Aktionen (Bau, Räuber, Stehlen, Karte, Zugende) statt nur der Orte der Bot-Aktion; --pimc-bauten entfällt dann.");
                println!("--pimc-alle-ohne schließt Aktionen aus der Liste aus (z. B. buy_dev,end_turn).");
                return;
            }
            other => {
                eprintln!("Unbekanntes Argument: {other}");
                std::process::exit(2);
            }
        }
        i += if args[i].starts_with("--") { 2 } else { 1 };
    }
    let basis: Vec<Typ> = spieler.split(',').map(|s| typ(s.trim())).collect();
    if basis.len() < 2 || basis.len() > 6 {
        eprintln!("--spieler: 2 bis 6 Typen angeben");
        std::process::exit(2);
    }
    if basis.iter().any(|t| t.base == "wert") && wert_pfad.is_none() {
        eprintln!("Typ wert braucht --wert DATEI (Value-Net als JSON)");
        std::process::exit(2);
    }
    let netz: Option<Arc<Netz>> = wert_pfad.map(|p| {
        Arc::new(Netz::aus_datei(&p).unwrap_or_else(|e| {
            eprintln!("{e}");
            std::process::exit(2)
        }))
    });
    let netz_bau: Option<Arc<Netz>> = wert_bau_pfad.map(|p| {
        Arc::new(Netz::aus_datei(&p).unwrap_or_else(|e| {
            eprintln!("{e}");
            std::process::exit(2)
        }))
    });
    let konfig = Konfig {
        welten: welten.max(1),
        kandidaten,
        max_aktionen: pimc_aktionen.max(1),
        bauten: pimc_bauten,
        direkt,
        direkt_bauten,
        alle: pimc_alle,
        ohne: pimc_alle_ohne,
    };

    let mut wertung: IndexMap<String, Wertung> = IndexMap::new();
    for t in &basis {
        wertung.entry(t.label.clone()).or_default();
    }
    let jobs = if jobs_max > 0 {
        jobs_max
    } else {
        std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1)
    }
    .min(partien.max(1) as usize);
    let export: Option<Arc<Mutex<Export>>> = export_pfad.map(|p| {
        let file = File::create(&p).unwrap_or_else(|e| {
            eprintln!("--export {p}: {e}");
            std::process::exit(2)
        });
        Arc::new(Mutex::new(Export { w: BufWriter::new(file), kopf: false, nf: None }))
    });
    let export_pimc: Option<Arc<Mutex<PimcExport>>> = export_pimc_pfad.map(|p| {
        let file = File::create(&p).unwrap_or_else(|e| {
            eprintln!("--export-pimc {p}: {e}");
            std::process::exit(2)
        });
        Arc::new(Mutex::new(PimcExport { w: BufWriter::new(file), kopf: false, nf: None }))
    });
    let naechste = Arc::new(Mutex::new(0u32));
    let zaehler = Arc::new(pimc::Zaehler::default());
    let laeufe: Vec<_> = (0..jobs)
        .map(|_| {
            let (basis, regeln, naechste, export, export_pimc, netz, netz_bau, konfig, zaehler) = (
                basis.clone(),
                regeln.clone(),
                naechste.clone(),
                export.clone(),
                export_pimc.clone(),
                netz.clone(),
                netz_bau.clone(),
                konfig.clone(),
                zaehler.clone(),
            );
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
                    let labels: Vec<String> = kinds.iter().map(|t| t.label.clone()).collect();
                    out.push((
                        n,
                        labels,
                        partie(
                            &kinds,
                            seed.wrapping_add(n),
                            &regeln,
                            messen,
                            zeitlimit * 1000,
                            export.as_ref(),
                            export_pimc.as_ref(),
                            netz.as_ref(),
                            netz_bau.as_ref(),
                            &konfig,
                            &zaehler,
                        ),
                    ));
                }
                out
            })
        })
        .collect();
    let mut alle: Vec<_> = laeufe.into_iter().flat_map(|h| h.join().unwrap()).collect();
    alle.sort_by_key(|x| x.0);

    if let Some(pfad) = ergebnisse_pfad {
        let file = File::create(&pfad).unwrap_or_else(|e| {
            eprintln!("--ergebnisse {pfad}: {e}");
            std::process::exit(2)
        });
        let mut w = BufWriter::new(file);
        writeln!(w, "seed,sieger").ok();
        for (n, labels, r) in &alle {
            if let Ok(e) = r {
                let sieger = e
                    .sieger
                    .and_then(|p| labels.get(p))
                    .cloned()
                    .unwrap_or_default();
                writeln!(w, "{},{}", seed.wrapping_add(*n), sieger).ok();
            }
        }
        w.flush().ok();
    }

    let (mut fehler, mut ohne, mut zuege) = (0u32, 0u32, 0u64);
    let (mut langsamste, mut aktionen_max) = (0u64, 0u32);
    let mut fertig = 0u32;
    let mut wissen_gesamt = WissenWert::default();
    for (n, labels, r) in alle {
        match r {
            Ok(e) => {
                fertig += 1;
                zuege += e.zuege;
                langsamste = langsamste.max(e.dauer_ms);
                aktionen_max = aktionen_max.max(e.aktionen);
                wissen_gesamt.add(&e.wissen);
                if e.sieger.is_none() {
                    ohne += 1;
                }
                for (pid, k) in labels.iter().enumerate() {
                    let w = wertung.get_mut(k).unwrap();
                    w.partien += 1;
                    w.punkte += e.punkte[pid].max(0) as u64;
                    if let Some((sp, ba)) = e.handel.get(pid) {
                        w.handel_spieler += *sp as u64;
                        w.handel_bank += *ba as u64;
                    }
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

    if json {
        let typen: Vec<Value> = wertung
            .iter()
            .map(|(k, w)| {
                let (lo, hi) = wilson(w.siege, w.partien);
                serde_json::json!({
                    "typ": k,
                    "partien": w.partien,
                    "siege": w.siege,
                    "quote": if w.partien > 0 { w.siege as f64 / w.partien as f64 } else { 0.0 },
                    "quote_ci95": [lo, hi],
                    "punkte": if w.partien > 0 { w.punkte as f64 / w.partien as f64 } else { 0.0 },
                    "handel_spieler": if w.partien > 0 { w.handel_spieler as f64 / w.partien as f64 } else { 0.0 },
                    "handel_bank": if w.partien > 0 { w.handel_bank as f64 / w.partien as f64 } else { 0.0 },
                })
            })
            .collect();
        let mut bericht = serde_json::json!({
            "partien": fertig,
            "abgebrochen": fehler,
            "ohne_sieger": ohne,
            "zuege": if fertig > 0 { zuege as f64 / fertig as f64 } else { 0.0 },
            "langsamste_partie_ms": langsamste,
            "aktionen_max": aktionen_max,
            "typen": typen,
        });
        if netz.is_some() {
            bericht["pimc"] = zaehler.als_json();
        }
        println!("{}", bericht);
        return;
    }
    println!("Partien: {fertig} beendet, {fehler} abgebrochen, {ohne} ohne Sieger");
    if fertig > 0 {
        println!("Züge je Partie: {:.1}", zuege as f64 / fertig as f64);
        println!(
            "Längste Partie: {:.1} s, {} Aktionen",
            langsamste as f64 / 1000.0,
            aktionen_max
        );
    }
    println!(
        "{:<16} {:>8} {:>7} {:>8} {:>9} {:>10} {:>10} {:>10}",
        "Typ", "Plätze", "Siege", "Quote", "± 95 %", "Ø Punkte", "Handel S", "Handel B"
    );
    for (k, w) in &wertung {
        let q = if w.partien > 0 { 100.0 * w.siege as f64 / w.partien as f64 } else { 0.0 };
        let p = if w.partien > 0 { w.punkte as f64 / w.partien as f64 } else { 0.0 };
        let hs = if w.partien > 0 { w.handel_spieler as f64 / w.partien as f64 } else { 0.0 };
        let hb = if w.partien > 0 { w.handel_bank as f64 / w.partien as f64 } else { 0.0 };
        let (lo, hi) = wilson(w.siege, w.partien);
        let half = 50.0 * (hi - lo);
        println!(
            "{:<16} {:>8} {:>7} {:>7.1}% {:>9.1} {:>10.2} {:>10.2} {:>10.2}",
            k, w.partien, w.siege, q, half, p, hs, hb
        );
    }
    if netz.is_some() {
        zaehler.ausgeben();
    }
    if messen {
        wissen_gesamt.ausgeben();
    }
}
