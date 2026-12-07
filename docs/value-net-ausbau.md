# Value-Net-Ausbau: 239 Merkmale und y_vp/Rang

Stand: 2026-12-07, Branch `value-net-pimc`. Der Plan setzt auf dem aktuellen Stand auf:
strategische Gewichte sind Standard und validiert, der 239-Merkmale-Export und die
Rust-Inferenz sind vorhanden, aber es gibt noch kein trainiertes 239er-Modell und das
Training nutzt weiterhin nur `y_win`.

## Ausgangslage

- **Branch:** `value-net-pimc` (kein Master-Commit, kein Push). Letzte Commits:
  `d52c7a1` (Strategieblock), `a29a9e3` (Standardgewichte), `0165dc1` (10k-Validierung).
- **Standardgewichte:** `island_w = 2`, `deny_res_w = 0,5`; `discover_w = 0`,
  `block_route_w = 0` (implementiert, im A/B neutral).
- **Validierung (10.000 Partien je Arm, Kopf-an-Kopf):** Inseln **+2,50 Pp**
  (p < 0,00001), Klassisch +0,63 (p = 0,10), Nebel +0,53 (p = 0,15). Die 5k-Werte waren
  Screening und höher; maßgeblich ist die 10k-Zahl.
- **PIMC (altes 183er-Modell):** Siedlung/Stadt, 4 Welten, klassisch 4 Spieler:
  25,58 % gegen Probe 24,84 % (+0,74 Pp, McNemar p = 0,0074) und gegen normale Bots
  24,98 % (+0,60 Pp, p = 0,030). Acht Welten brachten keinen Mehrwert.
- **Export:** `arena --export` schreibt 239 Merkmale (183 Grundmerkmale + 56 strategische
  Merkmale aus `strategie::zusatz_features`).
- **Rust:** `value_net::merkmale` wählt anhand von `net.features` zwischen 183 und 239;
  Modelle mit 183 Merkmalen bleiben kompatibel.
- **Training:** `scripts/value_net.py` trainiert ein MLP (128,128) auf `y_win`; das CSV
  enthält `game,pid,turn,y_win,y_vp,f0…`.
- **Tests:** volle Suite grün (287 s), Rust-, Value-Net-, PIMC-Tests und Schnell-Suite grün.
- **Threadripper:** `/tmp/bot-tuning` mit `arena-wert`, `value-net-rust.json`, Trainings-
  umgebung `/tmp/venv-bot/bin/python`; Erreichbarkeit in der neuen Session prüfen und die
  Binärdatei ggf. frisch aus dem Branch bauen/kopieren.

## Ziel

Ein neues Value-Net auf dem **verbesserten Bot** (Standardgewichte) mit **239 Merkmalen** und
einem **glatteren Ziel** (`y_vp` bzw. Rang), das im PIMC bessere Kandidatenbewertungen liefert
als das bisherige 183er-Sieger-Modell.

**Nicht Teil dieses Plans:** Graph-Netz (GNN), Self-Play, Live-Deploy. Diese kommen erst,
wenn der 239er/y_vp-Schritt ausgewertet ist.

## Aufgaben

### 1. Daten mit dem verbesserten Bot erzeugen

- [ ] Auf dem Threadripper prüfen: `arena-wert` ist der aktuelle Branch-Stand (sonst
      `cargo build --release --locked --manifest-path rust/Cargo.toml --bin arena` und
      kopieren).
- [ ] 20.000 Partien klassisch, 4 Spieler, mit den Standardgewichten und 239 Merkmalen
      erzeugen. Frischer Seed-Bereich, z. B. 5.000.000 (nicht die A/B-Seeds 3.000.000).
- [ ] Kopfzeile prüfen: 244 Spalten = 5 Meta + 239 Merkmale; Zeilenzahl und Abbrüche
      protokollieren.
- [ ] Bei Bedarf zusätzlich 5.000 Partien für einen schnellen Zwischenlauf.

Befehl (Pfade auf dem Threadripper entsprechend):

```bash
rust/target/release/arena --partien 20000 --seed 5000000 \
  --spieler baumeister,haendler,ritter,baumeister2 \
  --jobs 24 --zeitlimit 20 --export value-239.csv --json > value-239-run.json
```

### 2. `scripts/value_net.py` um Zielmodi erweitern

- [ ] `--ziel win|vp|rang` (Standard `win`).
- [ ] `win`: wie bisher, BCEWithLogits, Sigmoid, Prüf-AUC.
- [ ] `vp`: Ziel `y_vp` (Spalte 5, bereits auf `win_points` normiert), MSE-Verlust,
      Ausgabe roh (kein Sigmoid), Prüf-MAE und Spearman.
- [ ] `rang`: Je Partie die End-Siegpunkte aller Spieler aus `y_vp` gruppieren, Rang
      bestimmen (1 = bester; Gleichstand mitteln) und als Ziel `n + 1 − Rang` verwenden
      (höher = besser). Verlust MSE oder ordinal/Cross-Entropy; Metrik Rang-Treffer und
      Spearman.
- [ ] Frühstopp nach der jeweiligen Prüf-Metrik; `win`-AUC weiter als Referenz ausgeben.
- [ ] `--export-json` um `"ziel"` ergänzen; Prüfzeilen je Ziel (bei `win` Wahrscheinlichkeit,
      bei `vp`/`rang` Rohwert).
- [ ] Trainingsbericht (`value-net.json`) um Ziel und Metriken erweitern.

### 3. Rust-Inferenz an das Ziel anpassen

- [ ] `Netz` in `rust/src/value_net.rs` um `ziel: String` mit `#[serde(default)]`
      (Standard `"win"`) erweitern.
- [ ] `wert`: bei `win` weiter Sigmoid; bei `vp`/`rang` den Rohwert zurückgeben.
- [ ] `pimc.rs`: Bewertungen werden verglichen, „höher ist besser“; bei `rang` ist das durch
      `n + 1 − Rang` erfüllt. Dokumentieren.
- [ ] Tests: altes 183er-Modell bleibt gültig; ein 239er-Modell mit `ziel` wird geladen;
      Parität für alle Ziele prüfen (`VALUE_NET_JSON`).

### 4. Modelle trainieren und vergleichen

- [ ] Gleiche Partie-Aufteilung für alle Läufe (80/20 nach Partie).
- [ ] Vier Modelle:
      1. 183 Merkmale, `win` (bisherige Referenz),
      2. 239 Merkmale, `win`,
      3. 239 Merkmale, `vp`,
      4. 239 Merkmale, `rang`.
- [ ] Kennzahlen: AUC/Brier (win), MAE/Spearman (vp), Rang-Treffer/Spearman (rang);
      zusätzlich die Rangfolge der Kandidaten im PIMC.
- [ ] Das beste Modell (bzw. die zwei besten) für den PIMC-A/B auswählen.

### 5. PIMC-A/B

- [ ] Klassisch 4 Spieler, `--pimc-bauten siedlung,stadt --welten 4 --kandidaten 4`,
      verbesserte Standardgewichte in allen Armen.
- [ ] Arme: Probe (`--kandidaten 0`), bisheriges 183er-Win-Modell, 239er-Win,
      239er-vp, 239er-rang; Seed 3.000.000.
- [ ] Erst 5.000 Partien je Arm (Screening), dann 10.000–20.000 für die besten zwei.
- [ ] `--ergebnisse` und McNemar; Quote, gepaartes CI, Abbrüche berichten.
- [ ] Erfolgskriterium: Ein neues Modell schlägt das 183er-Win-Modell im gepaarten A/B
      um mindestens ~0,5 Pp (CI ohne 0). Wenn nicht: Ergebnis dokumentieren und den
      Ansatz nicht weiterverfolgen.

### 6. Doku und Commit

- [ ] `docs/value-net.md` um Zielmodi, Daten und A/B-Ergebnisse ergänzen.
- [ ] `CHANGELOG.md` unter „Unveröffentlicht“ aktualisieren, falls benutzerrelevant.
- [ ] Commit auf `value-net-pimc`; kein Master-Commit, kein Push, kein Release ohne
      ausdrückliche Ansage.

## Messdefinitionen

- `y_vp` ist der End-Siegpunktestand des Spielers der Zeile, geteilt durch `win_points`.
- Rang je Partie: End-Siegpunkte pro `pid` aus `y_vp`; Rang 1 = höchster Wert; bei
  Gleichstand gemittelte Ränge. Ziel für das Netz: `n + 1 − Rang`.
- Die Aufteilung erfolgt immer nach `game`, nie nach Zeile.
- Die Merkmale werden mit Mittelwert/Streuung der Trainingspartien standardisiert; die
  Werte stehen im Modell-JSON.

## Risiken und Hinweise

- **Überanpassung:** 239 Merkmale auf 20.000 Partien können schnell überanpassen; Frühstopp
  und Prüf-Metriken beobachten. Bei Bedarf mehr Partien (50.000) erzeugen.
- **Verteilungsverschiebung:** Der verbesserte Bot (Insel-/Verdrängungsgewichte) erzeugt
  andere Zustände als der alte; die alten PIMC-Zahlen (vor den Standardgewichten) sind
  nicht direkt übertragbar. Alle Arme mit demselben Bot-Stand laufen lassen.
- **Zielskala:** `y_vp`/Rang sind keine Wahrscheinlichkeiten; die Rust-Ausgabe muss roh
  bleiben, sonst vergleicht der PIMC falsch.
- **PIMC-Rauschen:** 5k reicht nur zum Screening; die Bestätigung mit 10k/20k und
  gepaarter McNemar-Auswertung ist Pflicht.
- **Threadripper:** `/tmp` kann geleert werden; die Daten/Modelle ggf. neu erzeugen. Die
  Trainingsumgebung ist `/tmp/venv-bot/bin/python`.
- **Grenzen des Modells:** Das MLP sieht keine echte Brett-Geometrie; Layout/Routen kommen
  erst mit Graph-Merkmalen oder einem GNN (siehe unten).

## Aufwand (Schätzung)

- 239er-Modell: **1–2 Tage** (Daten, Training, PIMC-Screening).
- `y_vp`/Rang: **2–4 Tage** (Skript, Rust, Metriken, A/B).
- Zusammen inkl. Bestätigungslauf: **etwa eine Woche**.
- Graph-Merkmale als Zwischenschritt: **3–5 Tage**.
- GNN über Hexe/Kanten/Ecken: **4–8 Wochen** (Graph-Export, PyG/GPU, Rust-Inferenz,
  50.000–100.000 Partien); erst danach sinnvoll, wenn die Graph-Merkmale Signal zeigen.

## Nächster konkreter Start in der neuen Session

1. Branch und Threadripper prüfen, `arena-wert` ggf. neu bauen.
2. Daten mit 5.000 Partien erzeugen (schneller Test), Kopfzeile/239 Merkmale prüfen.
3. `scripts/value_net.py` um `--ziel vp|rang` erweitern und ein 239er-vp-Modell trainieren.
4. Erstes PIMC-Screening gegen Probe und das 183er-Modell.
