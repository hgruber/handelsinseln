# Bot-Forschung: Wege und Erkenntnisse

Stand: 2026-12-10, Branch `value-net-pimc`. Diese Datei fasst alle untersuchten Wege
zusammen – auch die gescheiterten –, damit sie nicht wiederholt werden. Messreihen und
Details: `docs/value-net.md`. Rohdaten, Modelle und Auswertungsskripte liegen lokal unter
`~/Build/handelsinseln-bot-ergebnisse/` (nicht im Repo).

## Ausgangslage

Der Server ist maßgeblich; der Bot ist eine Heuristik (`rust/src/botplay.rs`), die Arena
kann sie mit PIMC-Lite (`rust/src/pimc.rs`) und einem Value-Net (`rust/src/value_net.rs`)
vergleichen. Die Bot-Stufen (leicht/mittel/stark) und der SPSA-Tuner sind eingefroren; der
Live-Bot arbeitet ohne Suche. Live-PIMC ist verworfen (zu teuer, besonders auf dem
Raspberry Pi, und der Bot-Takt hält den Server-Mutex).

## Beobachtungen am Bot (2026-12-09)

- **Straßen:** `edge_value` bewertet nur den Wert der Endpunkte
  (`botplay.rs:571-593`). Es gibt keine Routen-/Zielverfolgung, keine Kreislaufvermeidung
  und keinen Anschluss an entfernte Bauplätze – der Bot nimmt das beste Feld in Sichtweite.
- **Nebel/Inseln:** `discover_w = 0` (`bot-params.json`) schaltet die Nebelentdeckung ab;
  `island_wert` (`strategie.rs:80`) bewertet nur den Bauplatz auf einer neuen Insel, nicht
  den Weg dorthin. Inseln im Nebel (14 Siegpunkte) werden nicht systematisch gesucht.
- **Längste Straße:** `chase` (`botplay.rs:1399-1402`) ist reaktiv und eng: nur wenn
  `road_lust || late`, der Bot nicht selbst Halter ist, `mine_len + 2 >= longest_min` und
  der Abstand zum Halter höchstens zwei ist.
- **Folge:** Die Bots streben weder die längste Handelsstraße noch die Inseln im Nebel an;
  die Suche kann nur unter den vom Bot vorgeschlagenen Aktionen wählen.

## Weg 1: Value-Net mit 239 Merkmalen und y_vp/Rang

Das 239er-Ziel brachte +0,44 Pp gegen 183-win (CI −0,19 bis +1,07, p = 0,18), `vp` und
`rang` waren schlechter. Ein GNN/Self-Play wurde daraufhin nicht angeschlossen. Der
eigentliche Gewinn lag im PIMC (Weg 2). Details: `docs/value-net.md`, `docs/value-net-ausbau.md`.

## Weg 2: PIMC-Ausbau (bestätigt)

- Startaufstellung **+3,74 Pp**, Räuberwahl **+1,40 Pp**, zusammen **+5,76 Pp** (je 10.000
  Partien, gepaart, bestätigt).
- Stehlen-Ziel +0,87 Pp (p = 0,081) – positiv, aber nicht signifikant, bleibt opt-in.
- Kosten: rund 4,6 s CPU je Partie auf vier Kernen; der Räubervergleich ist der größte
  Einzelposten. Zwei Welten halbieren den Suchanteil (3,1 s) und waren im Screening gleich.
- Für die Arena ist das der stärkste Hebel; für den Live-Server ist es zu teuer.

## Weg 3: Voller Aktionsraum (Dezember 2026)

`--pimc-alle` bietet dem Wert-Bot alle legalen Aktionen an: Bau (Siedlung, Stadt, Straße,
Schiff), Räuber/Pirat, Stehlen, in der Hauptphase Entwicklungskarte kaufen und alle legalen
Banktauschaktionen. `end_turn` ist **kein** eigener Kandidat; die Suche kann den Zug nur
beenden, wenn der Bot ihn ohnehin gewählt hat. Banktausch wird nur bei Abwurfgefahr
angeboten (Handkarten über `hand_limit`), weil er sonst ein Kartenverlust ist.
`--pimc-alle-ohne LISTE` schließt Aktionen aus.

Gepaarte A/Bs (200 Partien je Arm, 2 Welten, Seed 9.000.000, altes 183er-Win-Modell):

| Arm | Aktionen | Siegquote | Abbrüche |
|---|---|---:|---:|
| A | Bot-Aktionsart, Top-6, alle sieben Arten | 23–25 % | 1/200 |
| B | alle inkl. `end_turn` | **9,3 %** | 27/200 |
| C | alle ohne `end_turn`/`karte` | 21,6 % | 23/200 |
| D | alle + Bankhandel bei Abwurfgefahr | 22,5 % | 40/200 |

Diagnose: `end_turn` wurde **547-mal** gegen den Bot gewählt (bei 1.216 Zugende-Entscheidungen),
`buy_dev` nur 12-mal. Das alte Modell überschätzt das Zugende massiv. Ohne `end_turn` ist der
volle Raum neutral – kein Schaden, aber auch kein Gewinn mit dem alten Modell, und deutlich
teurer. Der Bankhandel wird rege genutzt (754 von 1.242 Handelsaktionen gegen den Bot), ändert
die Siegquote aber nicht.

## Weg 4: Destillation der Suche

Frühere Formen (Doku): einfach 25,05 %, Q(s,a) 21,76 %, Ranking 23,82 %, jeweils gegen PIMC
31,54 %. Dezember 2026: 500 Partien, **431.127 Beispiele**, 197 Merkmale (183 Zustand + 14
Aktion), Ziel `y_pimc`, MLP (128,128), Prüf-MAE 0,088, globaler Spearman 0,831.

Im gepaarten A/B (`--direkt`): **2,5 %** gegen Arm A und **3,1 %** gegen Arm D. Die Diagnose
je Aktionsart erklärt das:

| Aktionsart | Kandidaten-Treffer | innerer Spearman |
|---|---:|---:|
| Bau (Siedlung, Stadt, Straße, Schiff) | **50,3 %** | 0,323 |
| Aufbau, Räuber, Stehlen | **17,8 %** | 0,195 |
| Karte, Zugende | 40,5 % | 0,143 |
| Handel | 35,8 % | 0,187 |

Die Bauarten sind distillierbar, die neuen Entscheidungen fast Zufall. Im Direkt-Arm wählt
das Modell sie trotzdem oft (Startaufstellung 73 %, Räuber 96 % Übersteuerungen) – und diese
Entscheidungen prägen die Partie.

## Weg 5: Hybrid (gescheitert)

`--direkt-bauten` bewertet nur Siedlung/Stadt/Straße/Schiff direkt, Aufbau/Räuber/Stehlen/
Karte über PIMC. Ein Q-Modell ist im Rollout nicht nutzbar (dort fehlt die Aktion); deshalb
zwei Netze: `--wert` (Zustandsmodell für Rollouts) und `--wert-bau` (Q-Modell für Bau).

Ergebnis: **3,5 %** gegen Arm A, **3,9 %** gegen Arm D, **143 von 200 Partien** im Zeitlimit.
Das Modell wählt fast nur Straßen/Schiffe (1.781) und kaum Siedlungen/Städte (488); die
Partien kommen nicht voran. Die Aktionsart-Wahl trägt nicht.

## Weg 6: Heuristik aus den PIMC-Daten (gescheitert)

Ziel: Die PIMC-Vorteile bei Startaufstellung/Räuber als billige Regel nachbilden. Dafür
wurden die PIMC-Entscheidungen mit den Bot-Entscheidungen verglichen (Merkmalsdifferenz
Such-Bester minus Bot-Zug).

Mit 2 Welten (431.127 Beispiele) und mit 4 Welten (61.037 Beispiele, gezielt Aufbau/Räuber,
Seed 9.300.000) sind die Differenzen winzig: Startaufstellung |z| < 0,35, Räuber |z| < 0,45,
teils kontraintuitiv (der Such-Beste raubt dem Führenden weniger). Die Übersteuerungsrate ist
hoch (Aufbau 54 %, Räuber 88 %), aber nicht durch einfache Merkmale erklärbar.

**Der PIMC-Vorteil ist der Lookahead selbst**, nicht eine Merkmalsregel.

## Was funktioniert

- PIMC-Ausbau für die Arena: +5,76 Pp (Startaufstellung + Räuber), bestätigt.
- Der volle Aktionsraum ohne `end_turn` schadet nicht – als Werkzeug nutzbar.
- Bankhandel nur bei Abwurfgefahr: die richtige Semantik, wird angenommen.
- Die Bot-Heuristik mit Tuner: rund 25 % im 4er-Feld, 29,6 % gegen den alten Champion.

## Was nicht funktioniert

- Destillation in allen Formen (2,5–25 %), auch mit Ranking und vollem Raum.
- Hybrid (3,5 %): Die Aktionsart-Wahl ist der harte Teil.
- Heuristik aus PIMC-Daten: kein Merkmalsmuster.
- `end_turn` als freier Kandidat (9,3 %): Das Modell überschätzt es.
- Live-PIMC: zu teuer für den Server/Pi.

## Offene Wege

1. **Bot so lassen** (empfohlen): Die Suche bleibt das Arena-Werkzeug, der Live-Bot
   heuristisch.
2. **`m239-win` wiederherstellen und die Destillation wiederholen**: Das Modell fehlt auf dem
   Threadripper; die frühere Fassung erreichte 25 %, also unter dem Bot. Wenig Aussicht.
3. **Self-Play/Policy-Netz**: großes neues Projekt, ungewiss; die bisherigen Daten dämpfen
   die Erwartung.
4. **Live-PIMC mit zwei Welten**: auf dem Pi weiterhin zu teuer.

## Technische Lehren

- Ein Q(s,a)-Modell (mit Aktionsmerkmalen) kann **nicht** im PIMC-Rollout genutzt werden;
  der Rollout braucht ein Zustandsmodell. Der Hybrid braucht zwei Netze.
- Zwei Welten verrauschen den Suchwert für Analysen; 4 Welten verwenden.
- Die Aktionsmerkmale für `bank_trade`/`buy_dev` sind 0 (`art_index` kennt sie nicht); das
  Modell kann sie nur über den Zustand unterscheiden.
- `art_index` (7 Arten, Q-Netz-Merkmale) und `zaehl_index` (10 Arten, Statistik/Export)
  getrennt halten.
- `end_turn` ist keine normale Aktion; als freier Kandidat überschätzt das Modell es. Nur
  Bot-Fallback.
- Ein Tausch vor Zugende ist nur bei Abwurfgefahr sinnvoll (sonst Kartenverlust).
- Der volle Regelraum ist mit Rollouts teuer (23–143 Abbrüche bei 200 Partien, je nach
  Bewertung).

## Ergebnisdateien

Verzeichnis `~/Build/handelsinseln-bot-ergebnisse/` (außerhalb des Repos):

- `pimc-alle.csv.gz` – 431.127 Beispiele, voller Raum, 2 Welten, Seed 9.200.000.
- `pimc-aufbau-raeuber.csv.gz` – 61.037 Beispiele, gezielt Aufbau/Räuber, 4 Welten, Seed
  9.300.000.
- `ab-art.csv`, `ab-alle.csv`, `ab-ohne.csv`, `ab-handel.csv`, `ab-q-alle.csv`,
  `ab-hybrid.csv`, `ab-direkt-bau.csv` samt Logs – die A/B-Arme.
- `kand-all.csv` – Kandidaten-Diagnose (alle legalen Orte).
- `q-alle.pt`, `q-alle.json`, `q-alle-rust.json` – Destillationsmodell (197 Merkmale).
- `value-net-rust.json` – 183er-Win-Modell für die Rollouts.
- `value_net_alle.py`, `ab.sh` … `hr.sh`, `skripte/` – Reproduktion und Auswertung.
