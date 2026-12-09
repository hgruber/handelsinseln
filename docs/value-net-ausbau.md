# Value-Net-Ausbau: 239 Merkmale und y_vp/Rang

Stand: 2026-12-07, Branch `value-net-pimc`. Der Plan setzt auf dem aktuellen Stand auf:
strategische Gewichte sind Standard und validiert, der 239-Merkmale-Export und die
Rust-Inferenz waren vorhanden; damals gab es noch kein trainiertes 239er-Modell und das
Training nutzte nur `y_win`.

**Status 2026-12-08: abgeschlossen.** Das 239er/`y_vp`-Ziel hat das Erfolgskriterium nicht
erfüllt: 239-win liegt gegen 183-win bei +0,44 Pp (CI −0,19 bis +1,07, p = 0,18), `vp` und
`rang` sind im Screening schlechter. Die Auswertung brachte dafür zwei starke Erweiterungen
des PIMC: Startaufstellung **+3,74 Pp** und Räuberwahl **+1,40 Pp**, zusammen **+5,76 Pp**
gegen die bisherige Konfiguration (je 10.000 Partien). Das Stehlen-Ziel ist mit +0,87 Pp
(p = 0,081) positiv, aber nicht signifikant und bleibt opt-in. Ein GNN oder Self-Play wird
auf dieser Grundlage nicht angeschlossen; die Zielmodi und die 239er-Inferenz bleiben als
Werkzeug erhalten. Ergebnisse: `docs/value-net.md`; Änderungen: `CHANGELOG.md`.

## Ausgangslage

- **Branch:** `value-net-pimc` (kein Master-Commit, kein Push). Stand vor Beginn, letzte Commits:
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

- [x] `arena-wert` auf dem Threadripper war der aktuelle Branch-Stand (sonst neu bauen).
- [x] 20.000 Partien klassisch, 4 Spieler, Standardgewichte, 239 Merkmale, Seed 5.000.000:
      1.976.039 Zeilen, 4,30 GB, vier Abbrüche am Zeitlimit.
- [x] Kopfzeile geprüft: 244 Spalten = 5 Meta + 239 Merkmale; Zeilenzahl und Abbrüche
      protokolliert.
- [x] Zusätzlich 5.000er-Zwischenläufe im Zuge des PIMC-Screenings.

Befehl (Pfade auf dem Threadripper entsprechend):

```bash
rust/target/release/arena --partien 20000 --seed 5000000 \
  --spieler baumeister,haendler,ritter,baumeister2 \
  --jobs 24 --zeitlimit 20 --export value-239.csv --json > value-239-run.json
```

### 2. `scripts/value_net.py` um Zielmodi erweitern

- [x] `--ziel win|vp|rang` (Standard `win`).
- [x] `win`: wie bisher, BCEWithLogits, Sigmoid, Prüf-AUC.
- [x] `vp`: Ziel `y_vp` (Spalte 5, bereits auf `win_points` normiert), MSE-Verlust,
      Ausgabe roh (kein Sigmoid), Prüf-MAE und Spearman.
- [x] `rang`: Je Partie die End-Siegpunkte aller Spieler aus `y_vp` gruppieren, Rang
      bestimmen (1 = bester; Gleichstand mitteln) und als Ziel `n + 1 − Rang` verwenden
      (höher = besser). Verlust MSE; Metrik Rang-Treffer und Spearman.
- [x] Frühstopp nach der jeweiligen Prüf-Metrik; `win`-AUC weiter als Referenz ausgeben.
      Zusätzlich `--verlust paar` (Bradley-Terry-Ranking zeitlich benachbarter Zeilen) und
      `--merkmale 183` für das Vergleichsmodell.
- [x] `--export-json` um `"ziel"` und `"ziel_mittel"` ergänzen; Prüfzeilen je Ziel (bei `win`
      Wahrscheinlichkeit, bei `vp`/`rang` Rohwert).
- [x] Trainingsbericht (`value-net.json`) um Ziel und Metriken erweitern.

### 3. Rust-Inferenz an das Ziel anpassen

- [x] `Netz` in `rust/src/value_net.rs` um `ziel: String` mit `#[serde(default)]`
      (Standard `"win"`) erweitern.
- [x] `wert`: bei `win` weiter Sigmoid; bei `vp`/`rang` den Rohwert zurückgeben.
- [x] `pimc.rs`: Bewertungen werden verglichen, „höher ist besser“; bei `rang` ist das durch
      `n + 1 − Rang` erfüllt. Abbrüche bewerten bei `vp`/`rang` mit `ziel_mittel` statt 0,5.
- [x] Tests: altes 183er-Modell bleibt gültig; ein 239er-Modell mit `ziel` wird geladen;
      Parität für alle Ziele geprüft (`VALUE_NET_JSON`).

### 4. Modelle trainieren und vergleichen

- [x] Gleiche Partie-Aufteilung für alle Läufe (80/20 nach Partie, Seed 7).
- [x] Vier Modelle trainiert:
      1. 183 Merkmale, `win` (bisherige Referenz, AUC 0,7839),
      2. 239 Merkmale, `win` (AUC 0,7899),
      3. 239 Merkmale, `vp` (MAE 0,1263, Spearman 0,574),
      4. 239 Merkmale, `rang` (Spearman 0,572, Rang-Treffer 0,720).
- [x] Kennzahlen vollständig; die Rangfolge der Kandidaten wurde im PIMC gemessen.
- [x] 183-win und 239-win für den PIMC-A/B ausgewählt.

### 5. PIMC-A/B

- [x] Klassisch 4 Spieler, `--pimc-bauten siedlung,stadt --welten 4 --kandidaten 4`,
      verbesserte Standardgewichte in allen Armen.
- [x] Arme: Probe (`--kandidaten 0`), 183er-Win, 239er-Win, 239er-vp, 239er-rang;
      Seed 3.000.000.
- [x] Erst 5.000 Partien je Arm (Screening), dann 10.000 für die besten zwei.
- [x] `--ergebnisse` und McNemar; Quote, gepaartes CI, Abbrüche berichtet.
- [x] Erfolgskriterium geprüft: 239-win +0,44 Pp (CI −0,19 bis +1,07, p = 0,18) gegen
      183-win – **nicht erfüllt**, `vp`/`rang` schlechter. Ergebnis dokumentiert; ein GNN
      oder Self-Play wird auf dieser Grundlage nicht angeschlossen.
- [x] Zusätzlich (über den Plan hinaus) `aufbau`, `raeuber` und `stehlen` als opt-in
      verglichen: Aufbau +3,74 Pp und Räuber +1,40 Pp bestätigt (10.000 Partien), Stehlen
      +0,87 Pp (p = 0,081), bleibt opt-in.

### 6. Doku und Commit

- [x] `docs/value-net.md` um Zielmodi, Daten, Modelle und A/B-Ergebnisse ergänzt.
- [x] `CHANGELOG.md` unter „Unveröffentlicht“ aktualisiert.
- [x] Commits auf `value-net-pimc`; kein Master-Commit, kein Push, kein Release ohne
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

## Anschluss

Der Plan ist abgeschlossen. Offen bleibt außerhalb dieses Plans:

- **Stehlen-Ziel:** +0,87 Pp (p = 0,081) ist positiv, aber nicht signifikant. Es bleibt
  opt-in und ist nicht Teil der See-Varianten-Konfiguration. Eine Entscheidung bräuchte
  20.000–40.000 Partien je Arm mit gepaarter Auswertung – teuer, weil der Arm ohnehin der
  langsamste ist.
- **Standard für die See-Varianten:** `aufbau,raeuber` sind bestätigt; die Konfiguration
  sollte in künftigen Läufen beide enthalten. In Nebel +7,42 Pp (p = 2,4·10⁻¹⁷) und in
  Inseln +5,84 Pp (p = 2,8·10⁻¹¹) gegen die Basis, je 5.000 Partien mit eigenem Modell.
- **Live-Einbettung des Wert-Bots:** verworfen (Dezember 2026). Die Suche ist für den
  Container zu teuer, besonders auf dem Raspberry Pi; der Bot-Takt hält zudem den
  Server-Mutex. Die Bot-Stufen bleiben unverändert (leicht 35 %, mittel 10 %, stark 0 %).
  Ziel bleibt ein starker Bot mit **billiger Inferenz**; dafür braucht es einen neuen
  Ansatz (z. B. Ranking-Destillation statt MSE), Zeitrahmen Wochen.
- **Distillation der Suche:** Alle drei Formen sind gescheitert – einfach (Merkmale nach
  der Aktion) 25,05 %, Q(s,a) mit Aktionsmerkmalen 21,76 %, Ranking der Kandidaten
  23,82 %, jeweils gegen PIMC 31,54 %. Der Ansatz wird nicht weiterverfolgt; die Suche
  bleibt die Stärkequelle.
- **Graph-Merkmale/GNN:** Erst sinnvoll, wenn eine neue Messung Signal zeigt. Nach dem
  negativen 239er/`y_vp`-Ergebnis wird dieser Zweig nicht weiterverfolgt.
