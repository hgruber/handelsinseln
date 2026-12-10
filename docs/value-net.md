# Value-Net

Ein kleines neuronales Netz schätzt aus der Sicht eines Spielers dessen Siegwahrscheinlichkeit.
Es ist als Bewertungsfunktion für den wertgeführten Bot (PIMC-Lite) in der Arena eingebaut,
aber noch nicht im Live-Server aktiv.

Eine komprimierte Übersicht aller untersuchten Bot-Wege – auch der gescheiterten – mit
Ergebnissen und Ergebnisdateien: `docs/bot-forschung.md`.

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

### Zielmodi

`--ziel` wählt das Lernziel (Standard `win`):

- `win`: `y_win`, BCEWithLogits, Ausgabe als Sigmoid-Wahrscheinlichkeit, Frühstopp nach Prüf-AUC.
- `vp`: `y_vp` (End-Siegpunkte geteilt durch `win_points`), MSE, Ausgabe roh, Frühstopp nach
  Prüf-MAE.
- `rang`: je Partie Rang aus `y_vp` (1 = bester, Gleichstand gemittelt), Ziel `n + 1 - Rang`,
  MSE, Frühstopp nach Prüf-Spearman; zusätzlich Rang-Treffer.

Zusätzlich gibt es `--verlust paar`: Statt eines Punktziels wird ein **Ranking** trainiert.
Jede Zeile wird mit der nächsten Zeile einer anderen Spieler-ID derselben Partie gepaart
(zeitlich nah, nach Zugnummer); die Präferenz kommt aus dem End-Siegpunktestand. Der Verlust
ist Bradley-Terry (`-log sigmoid(s_besser - s_schlechter)`), Ausgabe roh (`ziel = rang`).
Frühstopp nach Paar-Genauigkeit; der Bericht nennt zusätzlich Spearman und Rang-Treffer je
Partie. Nach dem Training wird die Ausgabe linear auf die Skala des Rangziels (1..n)
kalibriert, damit sie zum Endwert im PIMC passt; die Steigung und der Achsenabschnitt stehen
im Bericht, `ziel_mittel` ist der mittlere kalibrierte Wert.

Die Sieg-AUC wird bei allen Zielen als Referenz mitgeschrieben. `--merkmale 183` beschränkt
das Training auf den Grundblock, damit sich ein Vergleichsmodell auf denselben Partien
trainieren lässt. `--export-json` legt `ziel` und den Mittelwert des Trainingsziels
(`ziel_mittel`) ins Modell-JSON; die Prüfzeilen enthalten bei `win` eine Wahrscheinlichkeit,
bei `vp`/`rang` den Rohwert. `ziel_mittel` ist der neutrale Ersatzwert, wenn ein Rollout im
PIMC nicht zum eigenen Zugbeginn zurückkehrt.

## Inferenz in Rust

`scripts/value_net.py --export-json value-net-rust.json` schreibt das Modell als JSON (Gewichte,
Mittelwert/Streuung, Schichten, `ziel`, `ziel_mittel`) und einige Prüfzeilen mit der
PyTorch-Ausgabe.
Der Name unterscheidet sich bewusst vom Bericht `value-net.json`, den `--out value-net` anlegt.
`rust/src/value_net.rs` rechnet es ohne Laufzeitabhängigkeit nach; dieselben Merkmale baut
`value_net::features`, das auch der CSV-Export der Arena nutzt. Bei `ziel = win` gibt `wert`
eine Wahrscheinlichkeit zurück, bei `vp` und `rang` den Rohwert. Modelle ohne `ziel` gelten
als `win`. `rust/tests/value_net.rs`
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
Kandidat mit dem höchsten Mittel gewinnt. Kehrt ein Rollout nicht zum eigenen Zugbeginn
zurück, zählt bei `win` der neutrale Wert 0,5, bei `vp`/`rang` der Trainingsmittelwert
`ziel_mittel` – sonst läge der Abbruch außerhalb der Zielskala. `--kandidaten` begrenzt die Zahl der verglichenen
Plätze (der Zug des Strategie-Bots ist immer dabei), `--pimc-aktionen` die Aktionen je Rollout.
`--pimc-bauten` schränkt den Vergleich auf Entscheidungsarten ein (`siedlung,stadt,strasse,
schiff,aufbau,raeuber,stehlen`); `--kandidaten 0` schaltet ihn ganz ab, dann führt der Typ
`wert` nur den normalen Bot-Zug aus. `aufbau` vergleicht die Plätze der Startaufstellung
(`place_settlement`, `place_road`, `place_ship`), `raeuber` die Felder von Räuber und Pirat
(`move_robber`, `move_pirate`), `stehlen` das Ziel nach dem Räuberversatz (`steal`). Alle sind
abschaltbar und nicht im bisherigen Standard enthalten. `--json` meldet unter `pimc` je Art, wie oft der Vergleich entschieden und den
Bot-Zug übersteuert hat.

`--pimc-alle` erweitert den Vergleich auf den **vollen Regelraum**: alle legalen Aktionen
aus der Sicht (Siedlung, Stadt, Straße, Schiff, Räuber, Pirat, Stehlen), in der Hauptphase
Entwicklungskarte kaufen und alle legalen Banktauschaktionen (jede Ressource, die die Hand
in Kurshöhe hergibt, gegen jede vorrätige). Der Banktausch wird nur bei Abwurfgefahr
angeboten (Handkarten über `hand_limit`); außerhalb davon ist er ein Kartenverlust und kein
guter Zug. `end_turn` ist kein eigener Kandidat: Die Suche
kann den Zug nur beenden, wenn der Bot ihn ohnehin gewählt hat, und überstimmt ihn nur mit
Bau, Kauf oder Tausch. Der Bot-Zug bleibt erster Kandidat, ungültige Kandidaten scheiden bei
der Bewertung aus, `--pimc-bauten` wird ignoriert. Schiffbewegung, Übernahme, Mitspielerhandel
und das Ausspielen von Entwicklungskarten sind noch nicht enthalten. Der volle Regelraum
übersteuert den Bot deutlich häufiger (erste Diagnose: Räuber rund 84 %, Stadt rund 51 %) und
ist mit Rollouts spürbar teurer; für A/B-Läufe ein höheres `--zeitlimit` wählen.

### Ergebnis des vollen Regelraums (Dezember 2026)

Gepaarter A/B, 200 Partien je Arm, Seed 9.000.000, klassisch, vier Spieler, 2 Welten,
Zeitlimit 300 s, Modell `value-net-rust.json` (183 Merkmale, Ziel `win`). Arm A vergleicht
wie bisher nur die Orte der Bot-Aktion (Top-6) über alle sieben Arten, Arm B bietet mit
`--pimc-alle` alle legalen Aktionen an.

Auf den 172 gemeinsamen Seeds gewinnt Arm A 23,3 %, Arm B 9,3 % (−13,95 Pp, 95-%-CI
−21,40 bis −6,51, McNemar p = 0,00054; 35 Seeds nur für A, 11 nur für B). Arm B bricht
zusätzlich 27 von 200 Partien am Zeitlimit ab (Arm A: 1).

Das Ergebnis ist kein Beleg gegen den vollen Regelraum, sondern gegen die Kombination mit
dem alten Modell: Es wurde nie mit diesen Aktionen trainiert und bewertet Zustände, nicht
Aktionen. Besonders `end_turn` und `buy_dev` sind verdächtig; der Zähler erfasst sie noch
nicht, deshalb ist die Ursache nicht isoliert. Ein aussagekräftiger Test braucht ein auf dem
vollen Regelraum trainiertes Modell (Destillation) oder Arme ohne `end_turn`/`buy_dev`.

### Diagnose und A/B ohne Karte/Zugende (Dezember 2026)

Der Zähler kennt jetzt auch `karte` (`buy_dev`) und `zugende` (`end_turn`). Eine Diagnose
über 50 Partien mit vollem Regelraum zeigt, dass `end_turn` das Ergebnis dominiert: In 547
von 1.216 Zugende-Entscheidungen wählt die Suche den Zug zu beenden, obwohl der Bot etwas
anderes wollte; `buy_dev` wird nur 12-mal übersteuert. Das alte 183er-Modell überschätzt den
Zustand nach dem Zugende offenbar massiv.

`--pimc-alle-ohne buy_dev,end_turn` schließt beide Aktionen aus. Im gepaarten A/B (200
Partien je Arm, Seed 9.000.000, 2 Welten) ist der volle Regelraum ohne diese Aktionen
gegenüber Arm A (Bot-Aktionsart, Top-6) neutral: 21,6 % gegen 22,7 % auf 176 gemeinsamen
Seeds (−1,14 Pp, 95-%-CI −9,47 bis +7,20, McNemar p = 0,89; 29 Seeds nur für A, 27 nur für
C). Der volle Regelraum bleibt aber teurer: 23 Abbrüche gegen 1.

Damit ist der starke Verlust aus dem ersten A/B (−13,95 Pp) auf `end_turn` zurückzuführen,
nicht auf die freie Aktionsartenwahl. Mit dem alten Modell ist der volle Regelraum neutral;
ob ein darauf trainiertes Modell Gewinn bringt, ist offen.

### Ergebnis mit Bankhandel (Dezember 2026)

Gepaarter A/B, 200 Partien je Arm, Seed 9.000.000, 2 Welten, Zeitlimit 300 s, altes
183er-Modell. Arm A wie zuvor (Bot-Aktionsart, Top-6, alle sieben Arten), Arm D der volle
Regelraum mit Bankhandel bei Abwurfgefahr (ohne eigene `end_turn`-Kandidaten).

Auf den 160 gemeinsamen Seeds gewinnt Arm A 23,1 %, Arm D 22,5 % (−0,62 Pp, 95-%-CI −9,02
bis +7,77, McNemar p = 1,0; 24 Seeds nur für A, 23 nur für D). Arm D bricht 40 von 200
Partien am Zeitlimit ab (Arm A: 1). Die Suche nutzt den Bankhandel rege: 754 von 1.242
Handelsaktionen wählen den Tausch gegen den Bot.

Mit dem alten Modell ist der volle Regelraum damit neutral: Er schadet nicht, bringt aber
auch keinen messbaren Gewinn und ist deutlich teurer. Ob ein darauf trainiertes Modell
Gewinn bringt, ist offen; die hohe Abbruchzahl spricht für eine billigere Inferenz.

### Destillation des vollen Regelraums (Dezember 2026)

Daten: 500 Partien (388 beendet, 112 Zeitlimits), Seed 9.200.000, 2 Welten, voller
Regelraum; 431.127 Beispiele mit 197 Merkmalen (183 Zustand nach der Aktion + 14
Aktionsmerkmale). Modell: MLP (128,128), Ziel `pimc` (MSE), beste Epoche 6, Prüf-MAE 0,088,
globaler Spearman 0,831.

Im gepaarten A/B (`--direkt`, 200 Partien, Seed 9.000.000) gewinnt das direkte Modell nur
**2,5 %** gegen Arm A (25,1 %) und **3,1 %** gegen Arm D (22,5 %). Die Diagnose erklärt das:
Die Kandidaten-Trefferquote liegt insgesamt bei 36,6 %, aber je Aktionsart sehr
unterschiedlich:

| Aktionsart | Kandidaten-Treffer | innerer Spearman |
|---|---:|---:|
| Bau (Siedlung, Stadt, Straße, Schiff) | 50,3 % | 0,323 |
| Aufbau, Räuber, Stehlen | **17,8 %** | 0,195 |
| Karte, Zugende | 40,5 % | 0,143 |
| Handel | 35,8 % | 0,187 |

Die Bauarten sind distillierbar (besser als die frühere Fassung mit 47,3 %), die neuen
Entscheidungen – besonders Startaufstellung, Räuber und Stehlen – nicht. Im Direkt-Arm
wählt das Modell sie trotzdem oft (Startaufstellung 73 % Übersteuerungen, Räuber 96 %), und
diese Entscheidungen prägen die Partie. Deshalb der Einbruch.

**Folge:** Die Destillation wird auf die Bauarten beschränkt; Aufbau, Räuber, Stehlen und
Karte bleiben bei PIMC (dort ist die Suche bestätigt stark: +3,74 bzw. +1,40 Pp). Das ist
der Hybrid-Weg: billige Inferenz für die häufigen Bauentscheidungen, Suche für die seltenen
entscheidenden.

### Hybrid-Ergebnis (Dezember 2026)

Der Hybrid (`--direkt-bauten`: Q-Modell für die Bauarten, PIMC für Aufbau/Räuber/Stehlen/
Karte; gleicher Rollout und Kandidatenraum wie Arm D) ist im gepaarten A/B gescheitert:
2/57 = **3,5 %** gegen Arm A (24,6 %) und 2/51 = **3,9 %** gegen Arm D (21,6 %); 143 von
200 Partien laufen ins Zeitlimit. Die Statistik zeigt, warum: Das Modell wählt fast nur
Straßen und Schiffe (1.781 Entscheidungen) und kaum Siedlungen/Städte (488); die Partien
kommen nicht voran.

Die Ursache ist die Aktionsart-Wahl: Die Kandidaten-Trefferquote von 50 % gilt für die
Ortswahl, aber der Hybrid lässt das Modell auch zwischen Siedlung, Straße, Schiff und Stadt
entscheiden. Diese Entscheidung trägt nicht; das Modell bevorzugt systematisch Straßen. Die
frühere Destillation verglich nur die Orte der Bot-Aktion und erreichte damit rund 25 %.

**Folge:** Die Destillation ist für die Aktionsart-Wahl tot. Für die Ortswahl innerhalb der
Bot-Aktion bleibt sie der einzige funktionierende Fall (rund 25 %, nicht besser als der
Bot). Der Live-Bot bleibt heuristisch; die Suche bleibt die Stärkequelle.

### Direkt nur Bot-Aktion (Dezember 2026)

Auch die Ortswahl innerhalb der Bot-Aktion ist mit dem Q-Modell nicht zu halten: 24/199 =
12,1 % gegen Arm A (25,1 %, −13,07 Pp, McNemar p = 0,0022) und 13,1 % gegen Arm D (22,5 %,
−9,38 Pp, p = 0,0275). Es gibt keine Abbrüche (200 beendet), die Inferenz ist also billig,
aber die Qualität reicht nicht.

**Fazit der Destillation:** Alle Formen scheitern mit dem 183er-Lehrer und 2 Welten. Das
frühere Ergebnis (25,05 %) nutzte das stärkere m239-win-Modell und 4 Welten; ohne diesen
Lehrer bleibt die Destillation deutlich unter dem Bot. Die Suche bleibt die Stärkequelle.
Billige Inferenz durch Destillation ist mit den vorhandenen Merkmalen nicht zu erreichen.

### Heuristik-Analyse (Dezember 2026)

Ziel: Die PIMC-Vorteile bei Startaufstellung und Räuber (+3,74/+1,40 Pp) als billige
Heuristik nachbilden. Dafür wurden die PIMC-Entscheidungen mit den Bot-Entscheidungen
verglichen (Merkmalsdifferenz Such-Bester minus Bot-Zug).

Mit 2 Welten (431.127 Beispiele) und mit 4 Welten (61.037 Beispiele, gezielt Aufbau/Räuber,
Seed 9.300.000) sind die Differenzen winzig: Startaufstellung |z| < 0,35, Räuber |z| < 0,45,
teils kontraintuitiv (der Such-Beste raubt dem Führenden weniger). Die Übersteuerungsrate
ist hoch (Startaufstellung 54 %, Räuber 88 %), aber nicht durch einfache Merkmale erklärbar.

**Fazit:** Die PIMC-Vorteile kommen aus dem Lookahead selbst, nicht aus einer Merkmalsregel.
Eine billige Heuristik kann sie nicht nachbilden. Die Suche bleibt die Stärkequelle; der
Live-Bot bleibt heuristisch.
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

## 239er-Modelle und Zielmodi (Dezember 2026)

Daten und Modelle wurden auf dem verbesserten Bot (Standardgewichte `island_w = 2`,
`deny_res_w = 0,5`) neu erzeugt: 20.000 Partien klassisch, vier Spieler, Seed 5.000.000,
239 Merkmale. Das CSV hat 1.976.039 Zeilen und 4,30 GB; vier zähe Partien brachen am
Zeitlimit ab. Alle vier Modelle nutzen dieselbe Aufteilung (80/20 nach Partie, Seed 7):

| Modell | Merkmale | Ziel | Frühstopp-Metrik | Weitere Kennzahlen (Prüfung) |
|---|---:|---|---:|---|
| m183-win | 183 | win | AUC 0,7839 | Brier 0,1497 |
| m239-win | 239 | win | AUC 0,7899 | Brier 0,1482 |
| m239-vp | 239 | vp | MAE 0,1263 | Spearman 0,574, Win-AUC 0,7732 |
| m239-rang | 239 | rang | Spearman 0,572 | Rang-Treffer 0,720, MAE 0,727, Win-AUC 0,7814 |

Die 56 strategischen Merkmale verbessern die Sieg-AUC leicht (0,7839 → 0,7899). `vp` und
`rang` erreichen eine niedrigere Win-AUC, bewerten die Endlage aber feiner (Spearman rund
0,57; Rang-Treffer 72 %). Ein Modell ohne `ziel` gilt weiterhin als `win`.

### PIMC-A/B: Screening (5.000 Partien je Arm)

Klassisch, vier Spieler, Seed 3.000.000, `--pimc-bauten siedlung,stadt --welten 4
--kandidaten 4`, Standardgewichte in allen Armen; Probe = `--kandidaten 0`.

| Arm | Siege | Quote | gegen Probe | McNemar |
|---|---:|---:|---:|---:|
| Probe | 1.244 / 4.996 | 24,90 % | — | — |
| m183-win | 1.255 / 4.996 | 25,12 % | +0,22 Pp (−0,85 bis +1,29) | p = 0,71 |
| m239-win | 1.264 / 4.996 | 25,30 % | +0,40 Pp (−0,62 bis +1,42) | p = 0,47 |
| m239-vp | 1.239 / 4.996 | 24,80 % | −0,10 Pp (−1,13 bis +0,93) | p = 0,88 |
| m239-rang | 1.215 / 4.996 | 24,32 % | −0,58 Pp (−1,57 bis +0,41) | p = 0,27 |

Gegen das 183er-Modell: **239-win +0,18 Pp** (−0,69 bis +1,05, p = 0,72), 239-vp −0,32 Pp
(p = 0,55), 239-rang −0,80 Pp (p = 0,11). Kein neues Modell erreicht das Erfolgskriterium
(+0,5 Pp mit CI ohne 0). Auffällig: Das mit den neuen Standardgewichten trainierte
183er-Modell liegt nur +0,22 Pp vor der Probe; der frühere Effekt von +0,74 Pp überträgt
sich nicht auf den verbesserten Bot.

### Bestätigung (10.000 Partien je Arm)

Für die beiden besten Arme wurde derselbe Aufbau mit 10.000 Partien wiederholt:

| Arm | Siege | Quote | Differenz | Gepaartes 95-%-CI | McNemar |
|---|---:|---:|---:|---:|---:|
| m183-win | 2.534 / 9.996 | 25,35 % | — | — | — |
| m239-win | 2.578 / 9.996 | **25,79 %** | **+0,44 Pp** | −0,19 bis +1,07 | p = 0,18 |

Der Vorsprung der 239 Merkmale bleibt positiv, liegt aber unter dem Kriterium von rund
0,5 Prozentpunkten und ist nicht signifikant (543 Partien nur für 239-win, 499 nur für
183-win; je vier Abbrüche). **Damit ist der 239er/y_vp-Schritt nicht bestätigt.** Die
glatteren Ziele `vp` und `rang` helfen im PIMC nicht; ein GNN oder Self-Play wird auf
dieser Grundlage nicht angeschlossen. Die Zielmodi und die 239er-Inferenz bleiben als
Werkzeug erhalten.

## Aufbau- und Räubervergleich (Dezember 2026)

Der bisherige Platzvergleich deckte nur Siedlung und Stadt in der Hauptphase ab. Zwei
folgenreiche Entscheidungen blieben Heuristik: die Startaufstellung und die Wahl von
Räuber/Pirat. Beide sind jetzt opt-in im PIMC (`--pimc-bauten ... aufbau,raeuber`); der
bisherige Standard aus vier Bauarten bleibt unverändert. Für die Diagnose meldet `--json`
je Entscheidungsart, wie oft der Vergleich zum Zug kam und den Bot-Zug übersteuerte.

### Diagnose (5.000 Partien je Arm, Modell m239-win)

| Entscheidungsart | Entscheidungen | je Partie | übersteuert |
|---|---:|---:|---:|
| Siedlung | 6.361 | 1,3 | 29,1 % |
| Stadt | 11.909 | 2,4 | 28,8 % |
| Aufbau (Siedlung + Weg) | 20.000 | 4,0 | 22,0 % |
| Räuber/Pirat | 36.258 | 7,3 | **70,9 %** |

Die Phasenkalibrierung desselben Modells auf den 20.000 Prüfpartien zeigt, wo der Kritiker
schwach ist: Die Prüf-AUC liegt in den Zügen 1–24 bei **0,66**, in 25–49 bei 0,76, in 50–74
bei 0,83 und ab Zug 75 bei 0,86. Aufbauentscheidungen werden also in der schwächsten Phase
bewertet; der Räubervergleich trifft über das ganze Spiel verteilt auf stärkere Zustände.

### A/B-Screening (5.000 Partien je Arm)

Klassisch, vier Spieler, Seed 3.000.000, Modell m239-win, `--welten 4 --kandidaten 4`.

| Arm | Siege | Quote | gegen Basis | McNemar | gegen Probe |
|---|---:|---:|---:|---:|---:|
| Probe | 1.244 / 4.996 | 24,90 % | — | — | — |
| Basis (Siedlung/Stadt) | 1.263 / 4.996 | 25,29 % | — | — | +0,40 Pp (p = 0,47) |
| + Aufbau | 1.436 / 4.995 | **28,75 %** | **+3,46 Pp** (+2,04 bis +4,89) | p = 2,2·10⁻⁶ | +3,84 Pp |
| + Räuber | 1.330 / 4.996 | 26,62 % | +1,32 Pp (−0,18 bis +2,82) | p = 0,090 | +1,72 Pp (p = 0,027) |
| + beide | 1.532 / 4.992 | **30,69 %** | **+5,39 Pp** (+3,72 bis +7,06) | p = 3,4·10⁻¹⁰ | +5,81 Pp |

Der Aufbauvergleich bringt den größten Einzelgewinn; der Räubervergleich ist positiv, aber
im Screening noch nicht signifikant. Zusammen erreichen sie rund 5,4 Prozentpunkte gegen
die bisherige PIMC-Konfiguration. Die Kombination ist deutlich teurer (langsamste Partie
43 s statt 26 s), weil je Partie rund sieben Räuberentscheidungen dazukommen.

### Bestätigung (10.000 Partien je Arm)

Derselbe Aufbau mit 10.000 Partien bestätigt das Screening:

| Arm | Siege | Quote | gegen Basis | Gepaartes 95-%-CI | McNemar |
|---|---:|---:|---:|---:|---:|
| Basis (Siedlung/Stadt) | 2.577 / 9.994 | 25,79 % | — | — | — |
| + Aufbau | 2.951 / 9.994 | **29,53 %** | **+3,74 Pp** | +2,74 bis +4,75 | p = 3,7·10⁻¹³ |
| + Räuber | 2.718 / 9.995 | **27,19 %** | **+1,40 Pp** | +0,33 bis +2,47 | p = 0,011 |
| + beide | 3.151 / 9.990 | **31,54 %** | **+5,76 Pp** | +4,56 bis +6,95 | p = 5,7·10⁻²¹ |

Die Kombination liegt auch gegen die Einzelarme vorn: +2,03 Pp gegen Aufbau (p = 4,2·10⁻⁴)
und +4,35 Pp gegen Räuber (p = 1,8·10⁻¹⁶). Beide Effekte bestätigen sich; der Aufbau bleibt
der größte Einzelgewinn. Die Kombination ist der teuerste Arm (langsamste Partie 61 s, sechs
Abbrüche am Zeitlimit). Der Basisarm erreicht mit 2.578 Siegen exakt den früheren 10k-Lauf
des 239-win-Modells – die Erweiterung verändert den Basisarm also nicht.

### Stehlen-Ziel (10.000 Partien)

Zusätzlich zum Stehlen-Ziel, sonst derselbe Aufbau:

| Arm | Siege | Quote | Differenz | Gepaartes 95-%-CI | McNemar |
|---|---:|---:|---:|---:|---:|
| ohne Stehlen | 3.152 / 9.991 | 31,55 % | — | — | — |
| mit Stehlen | 3.239 / 9.991 | **32,42 %** | **+0,87 Pp** | −0,10 bis +1,84 | p = 0,081 |

Rund 4,15 Stehlentscheidungen je Partie, 47 % davon übersteuert der Vergleich. Der Effekt ist
positiv, aber nicht signifikant; das Stehlen-Ziel bleibt opt-in und ist **nicht** Teil der
See-Varianten-Konfiguration.

Wegen der sehr ungleichen Kosten der Arme lohnt sich bei Wiederholungen ein **serieller Lauf
mit allen Kernen** statt paralleler Arme mit festen Job-Zahlen: Die leichten Arme sind
früher fertig, ihre Kerne lägen parallel aber brach.

### See-Varianten (5.000 Partien je Arm)

Dieselbe Kombination in Nebel und Inseln, mit je eigenem 239er-Win-Modell (Prüf-AUC 0,754
bzw. 0,756), sonst gleicher Aufbau: vier Spieler, Seed 3.000.000, `--welten 4
--kandidaten 4`.

| Variante | Arm | Siege | Quote | Differenz | Gepaartes 95-%-CI | McNemar |
|---|---|---:|---:|---:|---:|---:|
| Nebel | Basis | 1.296 / 4.996 | 25,94 % | — | — | — |
| Nebel | Kombination | 1.667 / 4.992 | **33,39 %** | **+7,42 Pp** | +5,71 bis +9,12 | p = 2,4·10⁻¹⁷ |
| Inseln | Basis | 1.328 / 5.000 | 26,56 % | — | — | — |
| Inseln | Kombination | 1.620 / 5.000 | **32,40 %** | **+5,84 Pp** | +4,13 bis +7,55 | p = 2,8·10⁻¹¹ |

Differenz, CI und McNemar sind gepaart über die gemeinsamen Seeds (Nebel 4.988, Inseln
5.000); die Quoten stammen aus den beendeten Partien. Abbrüche: Nebel 4 bzw. 8, Inseln
keine. Die Kombination wirkt in beiden See-Varianten mindestens so stark wie klassisch
(+5,76 Pp). Der frühere Befund, PIMC bringe in Nebel keinen Vorteil (Phase E), galt für den
engen Suchraum Siedlung/Stadt; auf Startaufstellung und Räuber trifft er nicht zu.

## Kosten (Dezember 2026)

Gemessen lokal (Intel i5-6400, vier Kerne, 24 Partien, Seed 9.100.000, `--jobs 4`,
Zeitlimit 120 s); CPU-Zeit aus GNU `time -v`. Die absoluten Werte hängen von der Maschine
ab, die Verhältnisse sind der Punkt. Die Entscheidungszahlen stammen aus den 10.000er-Läufen
(Seed 3.000.000); „Wall/Partie“ ist der Durchsatz bei vier parallelen Partien.

| Variante | Entscheidungen/Partie | CPU-Zeit/Partie | Wall/Partie | Max. RSS |
|---|---:|---:|---:|---:|
| Strategie-Bot (ohne Netz) | – | 1,7 s | 0,50 s | 6,3 MB |
| Wert-Bot Basis `siedlung,stadt` | 3,7 | 4,6 s | 1,3 s | 7,7 MB |
| + `aufbau` | +4,0 | 6,7 s | 2,1 s | 7,6 MB |
| + `raeuber` | +7,6 | 12,9 s | 3,7 s | 7,5 MB |
| + `aufbau,raeuber` | 15,3 | 14,7 s | 4,4 s | 7,6 MB |
| + `aufbau,raeuber,stehlen` | +4,15 | 15,8 s | 4,6 s | 7,5 MB |
| Basis, 2 Welten | 3,7 | 3,1 s | 0,9 s | 7,8 MB |

Das Modell selbst ist billig: 1,06 MB JSON (239 Merkmale) bzw. 0,89 MB (183), im Image
+1 MB, im RAM rund 0,4 MB Parameter. Ein Netzaufruf kostet wenige Mikrosekunden. Die
Rechenzeit entsteht durch die Suche: Je Entscheidung stehen bis zu vier Kandidaten × vier
Welten; jeder Rollout determinisiert eine Welt, führt den Kandidaten aus und spielt bis zum
nächsten Zugbeginn des Spielers (höchstens 200 Aktionen), wobei der Strategie-Bot für alle
Plätze entscheidet. Das sind bei der Kombination rund 250 Rollouts pro Partie; jeder spielt
je nach Phase einige Aktionen bis mehrere Züge weit.

Grobe Zerlegung je Entscheidung (Differenz der Arme): Siedlung/Stadt ~1,2 s, Aufbau ~0,5 s
(kurze Rollouts in der Startphase), Räuber ~1,1 s (viele und lange Rollouts), Stehlen
~0,3 s (nur ein bis drei Kandidaten). Der Räubervergleich ist der größte Einzelposten:
7,6 Entscheidungen je Partie kosten mehr als die 3,7 Bauentscheidungen der Basis.

Für den Live-Server ist damit die Rechenzeit der Engpass, nicht der Speicher. Zwei Welten
statt vier halbieren den Suchanteil (2,9 auf 1,4 s; insgesamt 3,1 statt 4,6 s CPU/Partie)
und waren im 5.000er-Screening mit dem älteren Modell stärkemäßig gleich (24,47 % gegen
24,45 %); für die Kombination ist das nicht geprüft. Der größte Hebel wäre ein Netz, das
die Entscheidung direkt trifft – Aktion oder Aktionswert je Kandidat – statt sie über
Rollouts zu bewerten: ein Forward-Pass pro Kandidat statt 16 Rollouts. Die Rollouts liefern
dafür die Trainingsdaten; ob ein so destilliertes Netz die Stärke der Suche hält, ist offen.

## Distillation der Suche (Dezember 2026)

Die Suche bewertet jeden Kandidaten, bevor sie sich entscheidet. Diesen Wert kann ein Netz
direkt vorhersagen: Statt bis zu 16 Rollouts (4 Kandidaten × 4 Welten) genügt ein
Forward-Pass je Kandidat. Das Werkzeug ist vorhanden; die Auswertung steht noch aus.

- `arena --export-pimc DATEI` schreibt je PIMC-Entscheidung und Kandidat eine Zeile
  `game,pid,turn,art,kandidat,y_pimc,f0,...` (6 Meta-Spalten + Merkmale). Die Merkmale
  entstehen nach der Aktion auf dem echten Spiel aus eigener Sicht und öffentlichem Wissen;
  `y_pimc` ist der Mittelwert der Suche über die Welten.
- `arena --direkt` bewertet die Kandidaten ohne Rollouts: Aktion ausführen, Merkmale
  berechnen, Netz anwenden, höchster Wert gewinnt. `--welten` wird dabei ignoriert.
  `--direkt-bauten` beschränkt das auf Siedlung, Stadt, Straße und Schiff; Aufbau, Räuber,
  Stehlen und Karte bleiben bei den Rollouts (Hybrid). Dafür lädt `--wert-bau` das
  Q-Modell für die Bauentscheidungen, `--wert` bleibt das Zustandsmodell für die Rollouts;
  ein Q-Modell mit Aktionsmerkmalen ist für den Rollout nicht geeignet, weil dort die
  Aktion fehlt.
- `scripts/value_net.py --ziel pimc` trainiert auf den Suchwert (MSE, Rohwert, Frühstopp
  nach Spearman). Das Modell-JSON trägt `ziel = pimc`; die Rust-Inferenz gibt den Rohwert
  zurück, ältere Modelle bleiben gültig.

Der geplante Ablauf (nach dem See-A/B):

```bash
# Suchwerte als Trainingsdaten (PIMC-Arm mit Netz m239-win)
arena --partien 10000 --seed 4000000 --spieler wert,baumeister,haendler,ritter \
  --jobs 24 --zeitlimit 120 --wert m239-win-rust.json --welten 4 --kandidaten 4 \
  --pimc-bauten siedlung,stadt,aufbau,raeuber --export-pimc pimc-samples.csv --json
# Destillation
python3 scripts/value_net.py --csv pimc-samples.csv --ziel pimc --out q-net \
  --export-json q-net-rust.json
# A/B: direktes Q-Netz gegen PIMC und gegen den Strategie-Bot
arena --partien 10000 --seed 3000000 --spieler wert,baumeister,haendler,ritter \
  --jobs 24 --zeitlimit 120 --wert q-net-rust.json --direkt --kandidaten 4 \
  --pimc-bauten siedlung,stadt,aufbau,raeuber --json
```

Verglichen wird gegen denselben Arm mit PIMC (`--welten 4 --kandidaten 4`) und gegen den
Strategie-Bot; maßgeblich ist die gepaarte Siegquote.

### Ergebnis (Dezember 2026)

Daten: 9.998 Partien, 552.971 Beispiele (Seed 4.000.000, Kombination, m239-win als Lehrer).
Das Q-Netz (128,128, Ziel `pimc`) erreicht auf den Prüfpartien MAE 0,061 und einen globalen
Spearman von 0,910 – **innerhalb einer Entscheidung** aber nur 0,286. Den von der Suche
gewählten Kandidaten trifft es in **47,3 %** der Entscheidungen; der Such-Beste landet in
49,4 % auf Platz 1, in 23,9 % auf Platz 2, in 16,0 % auf Platz 3 und in 10,7 % auf Platz 4.

Im gepaarten A/B (10.000 Partien, Seed 3.000.000, gleiche Konfiguration) erreicht der
direkte Arm **25,05 %** gegen **31,54 %** des PIMC-Arms: **−6,49 Pp** (95-%-CI −7,68 bis
−5,29, McNemar p = 2,6·10⁻²⁶). Das direkte Netz ist damit nicht besser als der Strategie-Bot
(rund 25 %).

**Fazit:** Die Distillation in dieser Form hält die Suchstärke nicht. Der Hauptgrund ist der
fehlende Lookahead: Die Merkmale beschreiben den Zustand direkt nach der Aktion, die Suche
bewertet aber den Zustand nach dem Rollout bis zum nächsten Zugbeginn. Zudem kodiert der
Merkmalsvektor die Aktion selbst nicht.

### Q(s,a) mit Aktionsmerkmalen (Dezember 2026)

Die nächste Fassung kodiert die Aktion explizit. Zu den 239 Zustandsmerkmalen nach der
Aktion kommen **14 Aktionsmerkmale**: die Art als One-hot (7), bis zu drei Ziel-Hexe als
`(q, r)` (6) und das Stehlziel (1). Die CSV hat damit 253 Merkmale. Das Modell-JSON trägt
`features = 253`; `arena --direkt` erkennt den Zustandsblock (239) und hängt die
Aktionsmerkmale an. ### Ergebnis der Q(s,a)-Fassung (Dezember 2026)

Daten: 4.999 Partien, 276.937 Beispiele. Das Netz (253 Merkmale) erreicht MAE 0,066 und
einen globalen Spearman von 0,888; innerhalb der Entscheidung nur 0,253, und den
Such-Kandidaten trifft es in **44,6 %** der Entscheidungen (der Such-Beste landet in 43,0 %
auf Platz 1). Im gepaarten A/B (10.000 Partien, Seed 3.000.000) erreicht der direkte Arm
**21,76 %** gegen **31,54 %** des PIMC-Arms: **−9,78 Pp** (95-%-CI −10,95 bis −8,60,
McNemar p = 9,6·10⁻⁵⁹). Die explizite Aktionskodierung macht den Vergleich also schlechter
als die erste Fassung (25,05 %) und schlechter als den Strategie-Bot (rund 25 %).

**Fazit:** Auch mit expliziten Aktionsmerkmalen hält das Netz die Suchstärke nicht. Das
Netz nutzt die Aktionsmerkmale offenbar als Abkürzung, statt den Zustandswert zu schätzen;
der fehlende Lookahead bleibt.

### Ranking-Destillation (Dezember 2026)

Dritte Form: Statt den Suchwert zu regressieren, lernt ein paarweiser Ranking-Verlust
(Bradley-Terry) die Reihenfolge der Kandidaten derselben Entscheidung; Präferenz ist der
höhere Suchwert (`--verlust kandidat`). Diagnose: Paar-Genauigkeit 0,622, Kandidaten-Treffer
**46,9 %**, Spearman innerhalb **0,303** – der beste Spearman der drei Varianten, die
Trefferquote bleibt aber unter der einfachen Regression (47,3 %). Im gepaarten A/B (10.000
Partien, Seed 3.000.000): **23,82 %** gegen **31,54 %** (−7,75 Pp, CI −8,94 bis −6,55,
p = 1,1·10⁻³⁶). Besser als Q(s,a) (21,76 %), aber schlechter als die einfache Regression
(25,05 %) und weiter unter Fairniveau.

**Fazit der drei Varianten:** Keine erreicht die Suchstärke; die billige Inferenz bildet
den Lookahead mit den vorhandenen Merkmalen nicht ausreichend ab. Die Suche bleibt vorerst
die Stärkequelle und wird **nicht live eingebettet** (Dezember 2026): Sie ist für den
Container zu teuer, besonders auf dem Raspberry Pi, und der Bot-Takt hält den
Server-Mutex. Die Bot-Stufen bleiben unverändert. Ziel ist ein starker Bot mit billiger
Inferenz; dafür braucht es einen neuen Ansatz (etwa Merkmale, die den Lookahead
approximieren), nicht die Suche live.
