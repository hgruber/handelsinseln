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

183 Grundmerkmale je Zeile; mit dem Strategieblock sind es 239 (183 + 56 strategische
Merkmale, siehe unten). Die letzten beiden Spalten sind kein Merkmal, sondern der spätere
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

## Probe und A/B

Der normale Strategie-Bot entscheidet auf einer Kopie des Spiels. Dort wird seine Aktion nur
**erfasst, nicht ausgeführt**, und zwar mit demselben Zufallsstrom wie in der Kontrolle; danach
wird sie auf dem echten Spiel ausgeführt. So bleibt der Wert-Platz bis zur ersten
PIMC-Übersteuerung im selben Spielverlauf wie ein normaler Bot. `--kandidaten 0` lässt nur
diesen Probepfad laufen und dient als Harness-Kontrolle: Er sollte sich wie ein normaler Bot
verhalten und zeigt, was allein die Probe kostet.

`arena --ergebnisse DATEI` schreibt je beendeter Partie Seed und Sieger-Label als CSV; damit
lassen sich die Arme gemeinsam mit derselben Seed-Reihe auswerten.

Ein erster Lauf mit der früheren Probe (eigener Zufallsstrom, veralteter Aktionsmerker) wurde
**verworfen**; seine Zahlen sind nicht aussagekräftig. Die neuen Läufe verwenden den
gemeinsamen Zufallsstrom, die Harness-Kontrolle und `--ergebnisse`.

Nächster Test: PIMC nur für **Siedlungen und Städte** (wenige, folgenreiche Entscheidungen)
mit vier Welten; Straßen und Schiffe bleiben beim Heuristik-Bot. Danach wird das Modell mit
den finalen Bot-Parametern neu trainiert und derselbe Vergleich wiederholt.

### Phase A (5.000 Partien je Arm)

Klassisch, vier Spieler, Seed 3.000.000, gemeinsame Seed-Reihe:

| Arm | Siege | Quote | gegen Probe |
|---|---:|---:|---:|
| Kontrolle, normaler Bot | 1.263 / 4.997 | 25,28 % | −0,18 Pp (p = 0,16) |
| Probe, `--kandidaten 0` | 1.254 / 4.997 | 25,10 % | — |
| Siedlung/Stadt, 4 Welten | 1.291 / 4.996 | 25,84 % | **+0,74 Pp** (p = 0,19) |

Die Harness-Kontrolle ist neutral: Der Probepfad allein kostet nichts. Der Bauplatzvergleich
für Siedlungen und Städte zeigt einen positiven Trend von rund 0,7 Punkten, ist mit 5.000
Partien aber noch nicht signifikant (McNemar 390 gegen 353 abweichende Partien).

### Phase B (20.000 Partien je Arm)

Derselbe Aufbau, dieselbe Seed-Reihe, nur länger:

| Arm | Siege | Quote | gegen Probe |
|---|---:|---:|---:|
| Probe, `--kandidaten 0` | 4.966 / 19.992 | 24,84 % | — |
| Siedlung/Stadt, 4 Welten | 5.113 / 19.992 | **25,58 %** | **+0,74 Pp, McNemar p = 0,0074** |

Der Effekt bleibt über 5.000 und 20.000 Partien bei **+0,74 Prozentpunkten** und ist in der
gepaarten Auswertung signifikant (1.562 Partien nur für Siedlung/Stadt, 1.415 nur für die
Probe; McNemar p = 0,0074). Das gepaarte 95-%-Intervall der Differenz reicht von **+0,20 bis
+1,27 Prozentpunkten**; das ungepaarte Intervall (−0,12 bis +1,59) ist wegen der starken
Korrelation der Seed-Paare zu konservativ.

Eine gleich lange Kontrolle mit normalen Bots (19.996 Partien, dieselben Seeds) erreicht
24,98 %. Der Wert-Bot liegt damit **+0,60 Prozentpunkte vor dem normalen Bot** (25,58 % gegen
24,98 %; gepaartes 95-%-Intervall +0,06 bis +1,14, McNemar p = 0,030). Die Harness-Probe selbst
bleibt mit 24,84 % praktisch auf Kontrollniveau.

### Phase C (Retraining und Varianten)

Für das Retraining wurden 5.000 Partien mit den finalen Bot-Parametern erzeugt (Seed 2.000.000)
und neu trainiert. Die Prüf-AUC blieb mit 0,784 praktisch gleich (vorher 0,785); das neue
Modell erreichte 25,67 % (gegen Probe 25,10 %, +0,58 Pp, p = 0,31) und war damit nicht besser
als das alte. Weitere 5.000er-Läufe:

- **Alle Bauarten** (Straßen und Schiffe mit verglichen): 24,37 % gegen 25,10 % Probe
  (−0,72 Pp) — der Straßenvergleich schadet.
- **Sechs Kandidaten** statt vier: 25,82 % gegen 25,84 % — kein Gewinn.
- **3 Spieler / Nebel** (1.000 Partien, Modell nur aus klassischen 4er-Partien): 32,60 %
  gegen 34,70 % bzw. 25,58 % gegen 27,48 % — das Modell ist dort miscalibriert; für diese
  Varianten braucht es eigene Trainingsdaten.

Ergebnis: Der sinnvolle Zuschnitt ist **Siedlungen und Städte, vier Kandidaten, vier Welten**.
Straßen/Schiffe und mehr Kandidaten bringen nichts, ein Retraining mit den finalen Parametern
verbessert den Kritiker nicht.

### Phase D (acht Welten, 20.000 Partien)

Der 5.000er-Lauf mit acht Welten lag bei 26,22 % und wirkte vielversprechend; über 20.000
Partien bestätigt sich das **nicht**: 25,61 % gegen Probe 24,84 % (+0,77 Pp, gepaartes
95-%-Intervall +0,24 bis +1,30, McNemar p = 0,0048), aber nur +0,03 Pp gegenüber vier Welten
(p = 0,87). Gegen den normalen Bot sind es +0,64 Pp (p = 0,021), praktisch wie mit vier Welten.
**Acht Welten bringen also nichts** und kosten doppelt so viel Rechenzeit; vier Welten bleiben
der Standard.

### Phase E (eigene Modelle für 3 Spieler und Nebel)

Für beide Varianten wurden eigene Trainingsdaten (5.000 Partien) und Modelle erzeugt. Die
Prüf-AUC liegt bei 0,795 (3 Spieler) bzw. 0,754 (Nebel). Jeweils 5.000 Partien mit derselben
Seed-Reihe:

| Variante | PIMC | Probe | Kontrolle | PIMC gegen Probe | PIMC gegen Kontrolle |
|---|---:|---:|---:|---:|---:|
| 3 Spieler | 33,42 % | 33,58 % | 33,56 % | −0,16 Pp (p = 0,81) | −0,14 Pp (p = 0,84) |
| Nebel | 25,45 % | 25,15 % | 25,55 % | +0,30 Pp (p = 0,64) | −0,10 Pp (p = 0,89) |

Die eigenen Modelle **beheben die Miscalibrierung** des 4er-Modells (vorher rund −2 Pp), aber
PIMC bringt in beiden Varianten **keinen Vorteil**. Der bestätigte Nutzen bleibt auf das
klassische 4-Spieler-Spiel beschränkt.

## Strategische Merkmale und Gewichte

Der Arena-Export enthält seit dem Strategieblock **56 zusätzliche Merkmale** (239 insgesamt):
Inselbonus/`svp`/beanspruchte Inseln, Plätze auf neuen Inseln, Nebelgrenze und erwartete Beute
aus dem Restbeutel, Routenlücke, Ressourcen-Cluster, Hafenanbindung, fehlende Ressourcen und
Verdrängungspotenziale. Die 183 Grundmerkmale bleiben unverändert; Modelle mit 183 Merkmalen
funktionieren weiter, neue Modelle mit 239 nutzen den Block automatisch.

Vier Gewichte in `bot-params.json` (Standard 0 = aus):

- `island_w`: Siedlung auf einer neuen Insel (Inselpunkte und Fläche der neuen Insel).
- `discover_w`: Straße/Schiff, die/das Nebel aufdeckt (erwartete Erträge aus der Restverteilung).
- `block_route_w`: Straße/Schiff, die/das einem Gegner eine Routenverlängerung wegnimmt.
- `deny_res_w`: Siedlung, die einem Gegner eine fehlende Ressource wegnimmt.

Alle Angaben sind öffentlich; verdeckte Nebelfelder werden nur über die Restverteilung im
Beutel geschätzt, nie über ihre tatsächliche Lage.

### Erster A/B (5.000 Partien je Arm)

Startwerte `island_w = 2`, `discover_w = 1`, `block_route_w = 1`, `deny_res_w = 0,5`,
gleiche Seeds, erster Platz Strategie gegen Standard-Bot:

| Variante | Strategie | Kontrolle | Differenz | McNemar |
|---|---:|---:|---:|---:|
| Nebel | 25,74 % | 25,14 % | +0,60 Pp | p = 0,37 |
| Inseln | **29,14 %** | 24,94 % | **+4,20 Pp** | p < 0,00001 |
| Klassisch | **26,16 %** | 24,48 % | **+1,68 Pp** | p = 0,0078 |

Die Inselpunkte und die Verdrängung wirken in Inseln besonders stark; klassisch profitiert
vermutlich von Routen-/Ressourcenverdrängung und den Inselboni auf dem dortigen Brett. Nebel
zeigt einen positiven, aber noch nicht signifikanten Trend.

### Isolierung der Gewichte (je 5.000 Partien)

| Gewicht allein | Inseln | Klassisch | Nebel |
|---|---:|---:|---:|
| `island_w = 2` | **+3,04 Pp** | **+0,76 Pp** | +0,04 Pp |
| `deny_res_w = 0,5` | **+1,30 Pp** | **+0,97 Pp** | **+0,79 Pp** |
| `discover_w = 1` | 0,00 | 0,00 | 0,00 |
| `block_route_w = 1` | −0,12 Pp | +0,03 Pp | −0,20 Pp |

In Inseln und Klassisch ist `discover_w` exakt wirkungslos (kein Nebel); in Nebel ist der
Effekt mit Gewicht 1 nicht messbar, die reine Kanten-Routenblockade ist in dieser Form neutral.
**Standard sind daher `island_w = 2` und `deny_res_w = 0,5`; `discover_w` und `block_route_w`
bleiben verfügbar, stehen aber auf 0.**

### Validierung (10.000 Partien je Arm)

Ein neuer Platz mit den Standardgewichten gegen drei alte Plätze, gegen vier alte Plätze als
Kontrolle, gleiche Seeds:

| Variante | Neu | Alt | Differenz | Gepaartes 95-%-CI | McNemar |
|---|---:|---:|---:|---:|---:|
| Inseln | **27,57 %** | 25,07 % | **+2,50 Pp** | +1,70 bis +3,30 | p < 0,00001 |
| Klassisch | 25,38 % | 24,75 % | +0,63 Pp | −0,12 bis +1,38 | p = 0,10 |
| Nebel | 25,19 % | 24,66 % | +0,53 Pp | −0,18 bis +1,24 | p = 0,15 |

Die 5.000er-Werte waren Screening; maßgeblich ist diese 10.000er-Validierung. In Inseln bleibt
ein deutlicher, signifikanter Gewinn; in Klassisch und Nebel sind es positive, aber nicht
signifikante Trends. Die 5k-Screeningwerte (Inseln +4,2, Klassisch +1,7) waren optimistisch.

Grenzen des ersten Schritts:

- Nur die **Wahl des Bauplatzes** wird verglichen; ob überhaupt gebaut, gehandelt oder eine
  Entwicklungskarte gespielt wird, entscheidet weiterhin der Strategie-Bot.
- Die Entwicklungskarten der Gegner werden nicht neu gezogen (die Welten sind dadurch etwas
  zu gut informiert); die Reihenfolge des Entwicklungskartenstapels wird dagegen neu gemischt.
- Der Aufbau (`place_settlement`/`place_road`) bleibt unverändert; verglichen werden nur die
  Bauaktionen der Hauptphase.
- Das Netz kennt nur Zustände zu Zugbeginn; Rollouts werden deshalb genau dort ausgewertet.
- Eigene Modelle für 3 Spieler und Nebel beheben die Miscalibrierung (Phase E), aber PIMC
  bringt dort keinen Vorteil; der normale Bot bleibt gleichwertig.
- Für den Live-Server müsste der Wert-Bot noch eingebettet werden; die Inferenz ist mit dem
  JSON bereits lauffähig. Acht Welten bringen gegenüber vier Welten nichts (20.000 Partien:
  +0,03 Pp, p = 0,87); vier Welten sind der Standard.
