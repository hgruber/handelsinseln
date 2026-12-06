# Value-Net

Ein kleines neuronales Netz schätzt aus der Sicht eines Spielers dessen Siegwahrscheinlichkeit.
Es ist als Bewertungsfunktion für den wertgeführten Bot (PIMC-Lite) in der Arena eingebaut,
aber noch nicht im Live-Server aktiv.

## Daten

`arena --export DATEI` schreibt je Zug des aktiven Spielers eine Zeile. Verwendet werden nur
Informationen, die dieser Spieler auch im Spiel hat:

- eigene Hand und eigene Entwicklungskarten,
- öffentliche Angaben: Siegpunkte, Handkartenzahlen, Bauten, Erträge, Häfen, Bankvorrat,
  längste Straße, größte Rittermacht, Räuber, Zugnummer, Spielerzahl,
- das öffentliche Kartenwissen (`wissen.rs`) über die Hände der Mitspieler.

183 Merkmale je Zeile; die letzten beiden Spalten sind kein Merkmal, sondern der spätere
Spielausgang (`y_win`, `y_vp`). Erzeugung für den ersten Lauf:

```bash
rust/target/release/arena --partien 5000 --seed 2000000 \
  --spieler baumeister,haendler,ritter,baumeister \
  --jobs 24 --zeitlimit 20 --export value.csv --json
```

Ergebnis: 5.000 Partien, 494.925 Zeilen, rund 790 MB CSV. Gespielt wurde mit dem getunten
Standard-Bot in der klassischen Variante.

## Training

```bash
python3 scripts/value_net.py --csv value.csv --out value-net \
  --hidden 128,128 --epochs 40 --batch 2048 --threads 24
```

Die Aufteilung erfolgt **nach Partie** (80 % Training, 20 % Prüfung), damit Züge derselben Partie
nicht auf beiden Seiten landen. Merkmale werden mit Mittelwert und Streuung der Trainingspartien
standardisiert; das Modell ist ein MLP mit zwei verdeckten Schichten und einem Logit-Ausgang
(BCE-Verlust, AdamW, Early Stopping nach der Prüf-AUC).

Erster Lauf (Threadripper, CPU):

| Kennzahl | Wert |
|---|---:|
| Trainingszeilen | 396.716 |
| Prüfzeilen | 98.209 |
| beste Epoche | 3 |
| **Prüf-AUC** | **0,785** |
| Brier | 0,150 |
| Genauigkeit (Schwelle 0,5) | 78,6 % |
| Logloss | 0,459 |
| Basisrate | 25,4 % |

Nach Epoche 3 sinkt die Prüf-AUC (Überanpassung); das früheste beste Modell wird behalten.
Modell und Bericht liegen als `value-net.pt` und `value-net.json` neben dem Training.

## Inferenz in Rust

`scripts/value_net.py --export-json value-net-rust.json` schreibt das Modell als JSON (Gewichte,
Mittelwert/Streuung, Schichten) und einige Prüfzeilen mit der PyTorch-Wahrscheinlichkeit.
Der Name unterscheidet sich bewusst vom Bericht `value-net.json`, den `--out value-net` anlegt.
`rust/src/value_net.rs` rechnet es ohne Laufzeitabhängigkeit nach; dieselben Merkmale baut
`value_net::features`, das auch der CSV-Export der Arena nutzt. `rust/tests/value_net.rs`
prüft die Parität über die mitgelieferten Prüfzeilen (`rust/tests/fixtures/value-net.json`).
Ein echtes Modell prüft derselbe Test mit
`VALUE_NET_JSON=value-net-rust.json cargo test --test value_net` (Toleranz 1e-5, weil PyTorch
in float32 rechnet und Rust in float64).

## Wertgeführter Bot (PIMC-Lite)

Der Arena-Typ `wert` spielt wie der normale Strategie-Bot, vergleicht aber bei einem Bau
(Siedlung, Stadt, Straße, Schiff) die Bauplätze mit dem Netz:

```bash
rust/target/release/arena --partien 10000 --seed 3000000 \
  --spieler wert,baumeister,haendler,ritter \
  --wert value-net-rust.json --welten 4 --kandidaten 6 --json
```

Für jeden Kandidaten werden `--welten` plausible Welten gezogen (fremde Hände gemäß dem
öffentlichen Kartenwissen, sichere Karten bleiben), der Zug angewendet und die Partie bis zum
nächsten Zugbeginn des Spielers weitergespielt. Dort bewertet das Netz den Zustand; der
Kandidat mit dem höchsten Mittel gewinnt. `--kandidaten` begrenzt die Zahl der verglichenen
Plätze (der Zug des Strategie-Bots ist immer dabei), `--pimc-aktionen` die Aktionen je Rollout.
`--pimc-bauten` schränkt den Vergleich auf Bauarten ein (`siedlung,stadt,strasse,schiff`);
`--kandidaten 0` schaltet ihn ganz ab, dann führt der Typ `wert` nur den normalen Bot-Zug aus.
Mit den Standardwerten (4 Welten, 6 Kandidaten) kostet eine Partie auf vier Kernen rund sechs
Sekunden; für einen ersten A/B sind `--welten 2 --kandidaten 4` etwa dreimal schneller.

## Erster A/B-Lauf

5.000 Partien je Arm, klassisch mit vier Spielern, Seed 3.000.000, `--welten 2 --kandidaten 4`:

| Arm | Siege | Quote | 95-%-Bereich |
|---|---:|---:|---|
| Wert-Bot (erster Platz) | 1.213 / 4.999 | 24,26 % | 23,10–25,47 % |
| Kontrolle, normaler Bot (erster Platz) | 1.264 / 4.998 | 25,29 % | 24,10–26,51 % |

Die Differenz beträgt −1,03 Prozentpunkte (95-%-Bereich −2,72 bis +0,67): Der wertgeführte
Bot ist in dieser Einstellung **nicht besser**, der Unterschied ist aber nicht signifikant.
Innerhalb des Wert-Arms lag der Wert-Platz 0,98 Punkte unter den übrigen Plätzen, in der
Kontrolle der erste Platz 0,39 Punkte darüber. Abbrüche durch das Zeitlimit: 1 bzw. 2 von
5.000 Partien.

Nächster Schritt: PIMC nur für **Siedlungen und Städte** (wenige, folgenreiche Entscheidungen)
und dafür mehr Welten (4); Straßen und Schiffe bleiben beim Heuristik-Bot. Der viele und
rauschhafte Straßenvergleich ist der wahrscheinlichste Grund für den leichten Rückstand.

Grenzen des ersten Schritts:

- Nur die **Wahl des Bauplatzes** wird verglichen; ob überhaupt gebaut, gehandelt oder eine
  Entwicklungskarte gespielt wird, entscheidet weiterhin der Strategie-Bot.
- Die Entwicklungskarten der Gegner werden nicht neu gezogen (die Welten sind dadurch etwas
  zu gut informiert); die Reihenfolge des Entwicklungskartenstapels wird dagegen neu gemischt.
- Der Aufbau (`place_settlement`/`place_road`) bleibt unverändert; verglichen werden nur die
  Bauaktionen der Hauptphase.
- Das Netz kennt nur Zustände zu Zugbeginn; Rollouts werden deshalb genau dort ausgewertet.
- Die Daten stammen aus der klassischen Variante mit vier Spielern; für Nebel/Inseln und andere
  Spielerzahlen braucht es zusätzliche Partien.
- Ein A/B über mindestens 10.000 Partien entscheidet endgültig, ob eine Variante den normalen
  Strategie-Bot schlägt. Erst danach lohnt die Einbettung in den Live-Server (Inferenz ist mit
  dem JSON bereits möglich).
