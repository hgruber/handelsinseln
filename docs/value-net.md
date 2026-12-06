# Value-Net

Ein kleines neuronales Netz schätzt aus der Sicht eines Spielers dessen Siegwahrscheinlichkeit.
Es ist noch **nicht im Spiel** eingebaut; es dient als Bewertungsfunktion für Suchverfahren
(PIMC/Rollouts) und als möglicher Lehrmeister für eine spätere schnelle Policy.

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

## Grenzen und nächster Schritt

- Das Netz bewertet **Zustände**, keine Züge. Es ersetzt den Heuristik-Bot nicht von selbst.
- Der nächste sinnvolle Schritt ist ein PIMC-/Rollout-Bewerter: aus dem Kartenwissen mehrere
  plausible Welten ziehen, die Kandidatenzüge kurz vorausspielen und mit dem Value-Net bewerten.
- Für den Live-Server wäre die Inferenz als kleiner MLP in Rust möglich (Gewichte einbetten,
  keine Laufzeitdatei); das Modell ist mit 164 KB klein genug.
- Die Daten stammen aus der klassischen Variante mit vier Spielern; für Nebel/Inseln und andere
  Spielerzahlen braucht es zusätzliche Partien.
