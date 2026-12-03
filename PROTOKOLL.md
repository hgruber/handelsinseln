# Protokoll Client ⇄ Server

Server: `rust/target/release/handelsinseln` (Port 8080, optional TLS auf 8443 mit selbstsigniertem Zertifikat). Statische Dateien aus
`public/`, dazu `shared/` unter `/shared/` (`geom.js`, `rules.js`, `avatars.js`); alle mit `ETag`/`Last-Modified` und
`Cache-Control: no-cache` (unverändert → `304`). Der Server führt beliebig viele Spiele parallel (siehe „Erweiterung v2“);
dieser erste Teil beschreibt das Grundprotokoll. Der Ereignisstrom wird unkomprimiert geliefert.

## Transport
- `GET  /api/games` (Alias `/api/lobby`) → Liste der Spiele (ohne Anmeldung), Felder siehe „Mehrere parallele Spiele“.
- `POST /api/join` `{name, color, game?, create?, token?}` → `{token, pid, game}` oder `{error}` (HTTP 400), Details siehe v2. Mit bekanntem `token`
  wird die Sitzung wieder aufgenommen (Reconnect). Token im `localStorage` speichern.
- `GET  /api/events?token=T[&table=1]` → Server-Sent-Events (mit `table=1` und `settings.table`, nur Spielleiter: zusätzlich Event `table` {views:[View je Spieler]}; `act` darf dann `as:<Spieler>` mitsenden = Handeln im Namen eines Mitspielers). Event `state` (JSON = View, siehe unten) bei jeder Änderung,
  sofort nach Verbindungsaufbau einmal. Event `ping` alle 20 s. `EventSource` verbindet selbst neu.
  Ist der Token unbekannt (Spiel beendet o. Ä.), antwortet der Server mit HTTP 401 → Client zurück zum Anmeldebildschirm.
  Der Ereignisstrom wird unkomprimiert geliefert (der Client versteht auch gzip; die Rust-Implementierung komprimiert derzeit nicht).
- `POST /api/act` `{token, type, ...params}` → `{ok:true}` oder `{error:"deutscher Text"}` (HTTP 400, als Toast zeigen).
- `POST /api/leave` `{token}` → Spieler verlässt die Lobby (im laufenden Spiel nur "getrennt").

Bei jedem Fehlerfall ändert sich der Zustand nicht. Alle Texte sind deutsch.

## Bezeichner
- Ressourcen `RES = ['holz','lehm','wolle','getreide','erz']`. Gold ist keine Karte.
- Gelände: `wald`(Holz) `huegel`(Lehm) `weide`(Wolle) `acker`(Getreide) `gebirge`(Erz) `wueste` `gold` `meer`.
- Entwicklungskarten: `ritter`, `siegpunkt`, `strassenbau`, `erfindung`, `monopol`, `stadtmauer` (Hausregel, standardmäßig nicht im Stapel; bleibt wie `siegpunkt` verdeckt und ist nie `playable`),
  `bergbau`, `bewaesserung`, `alchemie` (Hausregeln, standardmäßig nicht im Stapel). Im Auto-Ablauf würfelt der Server nicht, solange der Spieler am Zug
  eine spielbare Alchemie hat; dann ist `roll` erlaubt.
  Steht `ritter` auf `'standard'`, kommt je Hausregel-Karte im Stapel ein Ritter hinzu.
- Farben: `rot`, `blau`, `orange`, `weiss`, `gruen`, `violett`. Spieler-ID `pid` = Index 0..5 in `players`.
- Schlüssel: Hex `"q,r"`, Kante `"h|h"`, Ecke `"h|h|h"` — siehe `shared/geom.js` (Pixelposition/Nachbarn: dort).
  Der Client berechnet daraus Positionen selbst (`Geom.hexCenter/vertPos/edgePos`). Axial, pointy-top.

## View (Event `state`)
```
{
 v: Zahl,                          // steigt bei jeder Änderung
 phase: 'lobby'|'setup'|'main'|'ended',
 you: pid,                         // eigene ID
 host: pid,                        // darf starten
 minPlayers: 2, maxPlayers: 6, winPoints: 14,
 players: [{ id, name, color, connected, vp /*öffentliche Punkte*/, svp /*Inselpunkte (Inselbonus)*/, vpParts /*{settlements,cities,islands,islandCount,longest,largest,cards} – Punkte nach Quellen; cards nur eigene bzw. nach Spielende, sonst null; in der Lobby null*/,
             resCount, devCount, walls /*Stadtmauern, öffentlich*/, knightsPlayed, longestRoute /*Länge*/,
             hasLongest: bool, hasLargest: bool,
             left: {road, ship, settlement, city},        // noch verfügbare Figuren
             discarding?: n,  pickingGold?: n }],          // offene Pflichten
 order: [pid...],                  // Spielreihenfolge
 turn: pid,                        // wer ist dran (im Aufbau: wer platziert; in der Sonderbauphase: wer baut)
 step: 'roll'|'main'|'robber'|'steal'|'sbp'|'setup_settlement'|'setup_road'|'road_building'|'discard'|'gold'|'ended',
 dice: [a,b]|null, diceSeq: Zahl,  // diceSeq steigt bei jedem Wurf (für Animation)
 hexes: [{k:'q,r', t:Gelände, n:Zahl|null}],     // alle aufgedeckten Hexe
 fog:   ['q,r',...],               // unentdeckte Hexe am Rand (Nebel); Entdeckung beim Anlegen eines Weges/Schiffs
 harbors: [{e:Kante, kind:'any'|RES, land:'q,r', sea:'q,r'}],
 verts: { Ecke: {p:pid, k:'s'|'c'} },            // Siedlung/Stadt
 edges: { Kante: {p:pid, k:'r'|'s'} },           // Straße/Schiff
 robber: 'q,r', pirate: 'q,r'|null,
 me: { hand:{holz:n,...}, dev:[{id, type, playable:bool, fresh:bool}], hiddenVp:n, handLimit:n|null },   // nur eigene Daten; handLimit = Einstellung + 1 je Stadtmauer
 afford: { road, ship, settlement, city, dev: bool },                                 // genug Rohstoffe (und Figuren übrig)
 legal: { settlement:[Ecke], city:[Ecke], road:[Kante], ship:[Kante],
          shipFrom:[Kante], shipTo:{Kante:[Kante]},   // verschiebbare Schiffe und deren Ziele
          robber:['q,r'], pirate:['q,r'], steal:[pid] },   // nur was JETZT erlaubt ist (leer sonst)
 rates: { holz:4|3|2, ... },       // eigene Bankkurse (so viele Karten pro erhaltener Karte)
 trade: null | { id, from:pid, give:{res:n}, want:{res:n},     // Sicht des Anbieters: er gibt `give`, erhält `want`
                 responses:{ pid:{s:'accept'|'decline'|'counter', give?, want?} } },
 prompt: 'Text, was der Spieler (you) jetzt tun soll' | null,   // fertig formulierter deutscher Hinweis
 pending: { discard:{pid:n}, gold:{pid:n} },                     // wer muss noch abwerfen / Gold wählen
 log: [{id, p:pid|null, text, kind:'info'|'roll'|'build'|'trade'|'steal'|'award'|'sys'}],   // letzte 100
 chat: [{id, p, text}],
 winner: pid|null,
 bank: { dev: Zahl },              // Restkarten im Entwicklungskartenstapel
 longestHolder: pid|null, largestHolder: pid|null,
 sbp: bool                         // 5–6 Spieler: Sonderbauphase aktiv
}
```
In der Lobby (`phase:'lobby'`) sind nur `players`, `host`, `you`, `minPlayers`, `maxPlayers`, `winPoints`, `log` sinnvoll gefüllt.
`legal` ist autoritativ: der Client hebt genau diese Ecken/Kanten/Hexe als klickbar hervor.
Gold-Wahl (`step:'gold'`) und Abwerfen (`step:'discard'`) gelten für alle Betroffenen gleichzeitig: `pending` zeigt, wer noch fehlt.

## Aktionen (`type` + Parameter)
Lobby: `start` (nur Host, ≥ 2 Spieler), `new_game` (Host, nach Spielende → zurück in die Lobby).
Aufbau: `place_settlement {v}`, `place_road {e}`, `place_ship {e}`.
Zug: `roll`, `build_settlement {v}`, `build_city {v}`, `build_road {e}`, `build_ship {e}`, `move_ship {from, to}`,
`buy_dev`, `play_knight`, `play_roadbuilding`, `play_yop {a,b}`, `play_monopoly {res}`, `play_mining`, `play_irrigation`,
`play_alchemy {a,b}` (Würfelaugen 1..6, nur vor dem Wurf, ersetzt `roll`), `end_turn`.
Bergbau/Bewässerung: je Gebirgs- bzw. Ackerfeld mit eigener Siedlung oder Stadt 2 Erz bzw. Getreide (höchstens der
Bank-Vorrat); `playable` nur mit mindestens einem solchen Feld.
`build_road`/`build_ship` im Schritt `road_building` sind kostenlos; `skip_roadbuilding` beendet das vorzeitig.
Handel: `bank_trade {give:res, get:res}` (Kurs = `rates[give]`), `trade_offer {give:{}, want:{}}`,
`trade_respond {accept:true}|{accept:false}|{counter:{give:{},want:{}}}`, `trade_confirm {with:pid}`
(auch auf ein Gegenangebot: dann gelten dessen give/want), `trade_cancel`.
Pflichten: `discard {cards:{res:n}}`, `gold_pick {cards:{res:n}}`, `move_robber {hex}`, `move_pirate {hex}`, `steal {target}`.
Sonderbau: `sbp_done`. Sonstiges: `chat {text}`.

---
# Erweiterung v2 (mehrere Spiele, Einstellungen, Statistik, Auto-Modus, Sprachchat)

## Mehrere parallele Spiele
Der Server verwaltet beliebig viele Spiele („Räume“). Ein Spieler ist genau einem Spiel zugeordnet (über seinen Token).
- `GET /api/games` → `{games:[{id, name, host:'Name', phase, closed, joinable, variant, players:[{name,color,avatar,bot,botLevel}], plannedPlayers, maxPlayers:6}]}`.
  `joinable` = Lobby-Phase, nicht voll, nicht `closed`. Der Client zeigt dem Neuankömmling alle `joinable`-Spiele zur Auswahl
  (+ Schaltfläche „Neues Spiel eröffnen“). Gibt es keins, eröffnet er automatisch ein neues. Die Farbwahl ist pro Spiel
  (belegte Farben aus `players` des gewählten Spiels ausgrauen). Alle 2–3 s neu abfragen, solange der Anmeldebildschirm offen ist.
- `POST /api/join {name, color, game?:id, create?:true, token?}` → `{token, pid, game}`.
  Ohne `game` und ohne `create`: genau ein joinbares Spiel → beitreten, keins → neues anlegen, mehrere → Fehler
  `{error, games:[…]}` (Client zeigt Auswahl). Mit `create:true` wird immer ein neues Spiel angelegt (Beitretender = Spielleiter).
  Mit `token` (Reconnect) werden die übrigen Felder ignoriert.
- **Zuschauer:** `GET /api/games` liefert zusätzlich `watchable` (Phase `setup`/`main`). `POST /api/watch {game}` → `{token, game, watch:true}` oder
  `{error}` (Lobby/beendet/unbekannt, höchstens 8 Zuschauer je Spiel). Mit dem Zuschauer-Token verbindet `GET /api/events?token=T` und liefert Ereignis
  `state` mit der **öffentlichen Sicht** (`watch:true`, `you:-1`, `host:-1`, `me:{hand:{},dev:[],hiddenVp:0}`, `chat:[]`, `legal` leer, `fx` nur öffentlich,
  `players[].seat` immer gesetzt: ohne feste Sitzordnung reihum verteilt). `POST /api/act` und `/api/signal` mit Zuschauer-Token → 403; `POST /api/leave` beendet das
  Zuschauen. Ein getrennter Zuschauer-Token verfällt nach 60 s; ein Zuschauer hält kein Spiel am Leben. Wird das Spiel gelöscht: Ereignis `closed`; kehrt es in die Lobby
  zurück, beendet der Client das Zuschauen.
- **Controller-Ansicht (Standortwahl am Tisch):** Spieler-Sichten enthalten `display` (true, solange mindestens eine Tisch-Anzeige verbunden ist; bei einem über `offer_table` eingerichteten Tisch nur für Spieler mit `amTisch:true`, Ablehnende bleiben normal) und `arm`
  (nur für den freigebenden Spieler bzw. die Tisch-Anzeige). `POST /api/act` mit `type` `arm {mode}` (`settlement|city|road|ship|takeover|move`; in Pflichtschritten
  – Aufbau, Straßenbau, Räuber – ohne `mode`), `disarm`, `cancel_pick`, `confirm_pick` (nur der Spieler am Zug; Rechte wie bei jeder Aktion). Die Tisch-Anzeige (Zuschauer-Token) bekommt in
  ihrer Sicht `arm:{pid,mode,moveFrom,step,targets:[{t:'v|e|h|sf',k,kinds:[…]}],pick}` und wählt mit `POST /api/pick {token,t,k,kind}` ein Ziel (Spieler-Token → 403, ohne
  Freigabe → 400). Der Freigeber sieht `arm.pick` samt `label`/`where` zur Rückfrage; erst `confirm_pick` führt die passende Aktion aus (Fehler wie bei jeder Aktion). Die Freigabe
  verfällt, sobald sich Phase, Schritt, Spieler am Zug oder Zugnummer ändern; sie liegt im Raum (`room.arm`), nicht im Spielstand.
- **Gerätekopplung (Tisch-Partien im Spiel):** `POST /api/pair {token (Spielleiter am Tisch), pid}` erzeugt ein Angebot für einen Platz (`{nonce, secret, ttl}`); `POST /api/pair/claim {nonce, token?}` gibt dem einlösenden Gerät den Raum-Token des Platzes. Ein Platz ohne Sitzung (Bot) bekommt beim Koppeln einen Token und wird zum menschlichen Spieler (`bot:null`). Details am Ende: „Gerätekopplung und Spielerpass“.
- `GET /api/config` → `{stun: null|'stun:…', httpsPort: null|Zahl, version}` (`stun` für WebRTC, meist null → nur lokale Kandidaten; `httpsPort` für den
  Hinweis auf https beim Mikrofon; `version` wie im Menü angezeigt).
- `POST /api/leave {token}` = Menüpunkt „Spiel verlassen“: In der Lobby wird der Spieler entfernt; im laufenden Spiel übernimmt für ihn
  der Auto-Modus (siehe unten) und sein Token wird ungültig (Client → Anmeldebildschirm). Das Spiel endet vollständig (wird gelöscht),
  sobald der letzte Mensch es verlässt oder seinen Tab schließt (≈ 20 s Kulanz für Neuladen). Das Schließen des Tabs allein macht den Spieler
  zunächst nur „getrennt“; nach 60 s Abwesenheit spielt der Auto-Modus für ihn, bei Rückkehr (gleicher Token) übernimmt er wieder.
- SSE-Event `kicked` (Daten leer): Spielleiter hat dich entfernt → Token verwerfen, Hinweis „Du wurdest vom Spielleiter entfernt“, zurück zum Anmeldebildschirm.

## Neue View-Felder (zusätzlich zu v1)
```
gameId, gameName,
closed: bool,                 // Spielleiter hat die Plätze als „fertig besetzt“ erklärt (nur Lobby)
settings: {                   // gilt in Lobby und im Spiel; änderbar durch den Spielleiter (im Spiel alles außer variant/plannedPlayers/dense)
  variant: 'klassisch'|'nebel'|'inseln',   // klassisch: Hauptinsel + Inseln + Nebel; nebel: kleine Startinsel in dichtem Nebel; inseln: jeder Spieler eigene Heimatinsel
  dense: true,                 // true (Standard): Inseln dicht beieinander, false: „Weiter“ größere Abstände (nur inseln/archipel), ändert das Brett → nur in der Lobby
  plannedPlayers: 2..6,        // Spielerzahl, für die das Brett erzeugt wird (wächst automatisch, wenn mehr beitreten)
  dice: 'manuell'|'auto',      // auto: Server würfelt am Zugbeginn selbst
  robber: 'manuell'|'auto',    // auto: Räuber/Pirat und Opfer werden zufällig/sinnvoll vom Server gewählt
  winPoints: 14,               // 3..30
  handLimit: 7|null,           // null = unbegrenzt (bei einer 7 wirft ab, wer MEHR als handLimit Karten hat; Hälfte)
  bankRate: 4,                 // 2..6 Standard-Bankkurs
  playerTrade: true,           // false: nur Handel mit der Bank
  buildHints: true,            // Bauplatz-Hinweise (grün/rot, Tooltip) für alle Spieler; false = nur Erträge und Rang
  islandBonus: 2, islandBonusMax: 2,   // Sonderpunkte je neuer Insel / für höchstens so viele Inseln pro Spieler
  longestMin: 5, armyMin: 3,
  leaver: 'uebernahme'|'verschwinden', vanishRounds: 5,   // Verhalten bei verlassenem Spiel (siehe Auto-Modus)
  devReturn: false,                    // Entwicklungskarten mit Zurücklegen ziehen (Stapel nie leer, bank.dev = 999; Verhältnis aus limits.dev)
  limits: {
    road:15, ship:15, settlement:5, city:4,   // Zahl 1..99 oder null = unbegrenzt
    dev: {ritter:'standard', siegpunkt:'standard', strassenbau:'standard', erfindung:'standard', monopol:'standard', stadtmauer:0, bergbau:0, bewaesserung:0, alchemie:0},
      // Entwicklungskarten je Art: 'standard' (Grundspiel 14/5/2/2/2, ab 5 Spielern Erweiterung 20/5/3/3/3; Hausregel-Karten 0), Zahl 0..99.
      // Teiländerungen je Art möglich; eine Gesamtzahl 1..99 oder 'standard' (älteres Format) gilt für den ganzen Stapel.
    bank: {holz:null, lehm:null, wolle:null, getreide:null, erz:null},   // Rohstoff-Vorrat der Bank je Sorte: Zahl 1..99 oder null=unbegrenzt
    fogTerrain: {wald:null, huegel:null, weide:null, acker:null, gebirge:null, gold:null, wueste:null, meer:null},  // Vorrat an aufdeckbaren Feldern je Sorte (null = unbegrenzt)
    fogChips: {"2":null,"3":null,…,"12":null}   // Vorrat an Wertechips je Zahl für aufgedeckte Felder (null = unbegrenzt)
  }
}
players[].auto: bool          // Auto-Modus aktiv (verlassen oder länger abwesend)
players[].gone: bool          // hat das Spiel verlassen (endgültig)   (ACHTUNG: `players[].left` bleibt der Figurenzähler {road,ship,settlement,city})
players[].seat: 'bl'|'b'|'br'|'tl'|'t'|'tr'|'l'|'r'|null, players[].tableGuest: bool,
players[].amTisch: true|false|null   // Tischspieler ohne Gerät (tableGuest) bzw. am angebotenen Spieltisch (amTisch; false = abgelehnt)
unbegrenzte Limits erscheinen als 999 in `players[].left:{road,…}` – im Client als „∞“ anzeigen
bank: { dev: Zahl (999 = unbegrenzt), stock: {holz:n,…} }   // Bank-Vorrat je Rohstoff (999 = unbegrenzt)
phase 'lobby': hexes/fog/harbors/robber/pirate enthalten die VORSCHAU des Spielfelds (gleiche Struktur wie im Spiel) → Brett darstellen.
stats: null | { durationSec, turns /*Züge*/, rounds /*Runden (Hauptphase)*/, aborted: bool, rolls:{"2":n,…,"12":n}, history:[{round, vp:[pid-Reihenfolge…]}],
  players:[{id,name,color,vp,svp,vpParts,built:{road,ship,settlement,city,dev},produced:{holz,lehm,wolle,getreide,erz,total},
            tradesPlayer,tradesBank,stolenFrom,stolenBy,discarded,knights,maxRoute,walls,discovered,robberMoves,sevens}] }   // nur phase 'ended'
legal.takeover: {edges:[Kante…], verts:[Ecke…]}    // übernehmbare Infrastruktur verlassener Spieler (nur wenn du am Zug im Schritt 'main' bist und noch nichts versetzt/übernommen hast)
```
`winner` ist bei vom Spielleiter beendetem Spiel `null` (`stats.aborted:true`); `view.endedBy`: `'win'|'host'|null`.
`step` in der Lobby = `'lobby'`; `prompt` wie bisher.

## Neue Aktionen (`POST /api/act`)
Nur Spielleiter, nur Lobby: `add_table_player {name,color,avatar}` (der erste Tischspieler schaltet `settings.table` ein), Plätze am Tisch werden erst beim Start abgefragt: `step:'setup_seat'` (Spielleiter zuerst, dann Anlegereihenfolge), Aktion `place_seat {seat:'bl|b|br|tl|t|tr|l|r'}` (Spieltisch: `as`), danach ergibt sich `order` im Uhrzeigersinn; `players[].seat` in der View. `settings.aspect` (Seitenverhältnis des Spielleiter-Bildschirms, 0,5–3, nur Lobby) formt die Karte; Tischspieler werden mit `kick` entfernt, mit dem letzten ist der Tisch wieder aus. `settings.table` ist nicht per `set_settings` änderbar. Tisch-Partien lassen Bots und Online-Beitritt zu (gemischte Lobby): Nur der Spielleiter und die Tischspieler (`tableGuest`) sind Tischspieler; `step:'setup_seat'` fragt nur sie, Online-Spieler und Bots bekommen beim Start automatisch freie Plätze. Das Ereignis `table` liefert für Nicht-Tischspieler die öffentliche Sicht (`watch:true`); `as` ist nur für Tischspieler erlaubt; Karten für Angebote werden nur bei Nicht-Tischspielern geprüft. Der laufende Spieltisch des Spielleiters zählt als Tisch-Anzeige (`display` in den Spieler-Sichten; `POST /api/pick` mit dem Token des Spielleiters). `players[].seat` / `tableGuest` stehen in der View.
Spieltisch anbieten (Spielleiter, Lobby/Aufbau/Hauptphase, nicht bei `settings.table`): `offer_table` startet ein Angebot an alle anderen Menschen; `table_offer {accept, id}` antwortet, `table_offer_seat {seat, id}` wählt den Platz (Host und Annehmer), `table_offer_cancel {id}` zieht zurück. Der Host wählt im selben Angebot seinen Platz. In der Spieler-Sicht steht `tableOffer: {id, mode:'ask'|'seat'|'wait'|'declined', askAgain, seats, allowed, accepted, declined, pending, ms, canCancel}` (nicht in Zuschauer-/Tisch-Kopien). Frist `TABLE_OFFER_MS` (Standard 60 s); bei Mitglieder-, Host- oder Phasenwechsel verfällt das Angebot. Erfolg: `settings.table=true`, `amTisch=true` für Host und Annehmer, `false` für ablehnende Eingeladene, Sitze gesetzt. Im laufenden Spiel bleibt `order` unverändert; die Sitzordnung läuft im Uhrzeigersinn mit `order`, unpassende Wünsche werden mit `allowed` erneut gefragt. `display` ist bei einem so eingerichteten Tisch nur für `amTisch`-Spieler true; Legacy-Tische und Zuschauer verhalten sich wie bisher.
Nur Spielleiter: `set_settings {settings:{…}}` (im Spiel und nach Spielende ohne Spielfeld-Einstellungen `variant`, `plannedPlayers`, `dense`; Siegpunkte nur über dem höchsten Stand) (Teilobjekt, wird tief gemischt und serverseitig geprüft → bei Fehler `{error}`),
`regen_board` (neue Vorschau mit denselben Einstellungen), `kick {pid}`, `close_seats {closed:true|false}`,
`add_bot {kind:'baumeister'|'haendler'|'ritter', level?:'leicht'|'mittel'|'stark'}` (nur Lobby, Standard `stark`), `bot_level {pid, level}`
(auch im laufenden Spiel); `players[].botLevel` steht in der View (nur bei Bots). Der je Partie gewürfelte Zufallsanteil des Spielstils (`botStyle`) bleibt im Server.
`rename {name}` (Spielname, höchstens 40 Zeichen, leer stellt den Standardnamen „Spiel N“ wieder her; in der Spieleliste als `name`, in der Sicht als `gameName`).
Nur Spielleiter, im laufenden Spiel: `end_game` (beendet das Spiel sofort, alle bekommen `stats`).
Im Spiel: `take_over {kind:'edge'|'vert', key}` (Infrastruktur eines Verlassenen übernehmen, braucht Nachbarschaft zur eigenen Infrastruktur, belegt den „Schiff versetzen“-Zug).
`start` verlangt ≥ 2 Spieler. Nach `phase:'ended'` bringt `new_game` (Spielleiter) alle zurück in die Lobby (Einstellungen bleiben).

## Auto-Modus (Verlassene / Abwesende)
Spieler mit `auto:true` erhalten weiter Erträge, nehmen jedes Angebot an, das genau 1 Karte gegen 1 Karte tauscht (wenn sie die verlangte Karte haben),
werfen zufällig ab, wählen Gold zufällig, versetzen den Räuber auf ein Zufallsfeld, würfeln und beenden ihren Zug selbst; ihre Infrastruktur bleibt.
Bei `leaver:'uebernahme'` kann ein Mitspieler Teile der Infrastruktur eines **Verlassenen** (`gone`) übernehmen (`legal.takeover`), bei `'verschwinden'`
wird alle Infrastruktur und Hand eines Verlassenen nach `vanishRounds` seiner Züge entfernt.

## Sprachchat (WebRTC, Mesh über den Server-Signalweg)
- `POST /api/signal {token, to:pid|'all', data:{…}}` → Server leitet an die Mitspieler desselben Spiels als SSE-Event `signal` `{from:pid, data}` weiter (≤ 16 KB, Ratenbegrenzung).
  Genutzt für `hello`/`bye`, SDP `offer`/`answer` und ICE-Kandidaten. Ablauf-Vorschlag: wer den Sprachchat betritt, sendet `{t:'hello'}` an `'all'`;
  jeder Empfänger mit aktiver Sprache antwortet mit `{t:'hello'}` an den Absender; der mit der kleineren pid sendet das Offer.
- `getUserMedia` funktioniert nur in sicherem Kontext (https oder localhost). Der Server kann selbst https sprechen (`HTTPS_PORT`, Standard 8443;
  `TLS_HOSTS`, `TLS_CERT`/`TLS_KEY`; Zertifikat in `DATA_DIR/tls`).

## Gerätekopplung und Spielerpass
- `POST /api/pair {token?, game?, pid?}` → `{nonce, secret, game, pid, ms}`. Mit `token` hängt das Angebot am eigenen Platz (der Spielleiter am Tisch darf `pid` für einen anderen Platz angeben); ohne Sitzung ist `game` Pflicht und `pid` offen. `secret` bleibt beim anzeigenden Gerät, `nonce` steht im QR (`#k=<nonce>`).
- `POST /api/pair/claim {nonce, token?}` → `{role:'receiver', token, game, pid}` (das anzeigende Gerät hatte die Sitzung; das einlösende Gerät bekommt den Token) oder `{role:'giver', game, pid}` (das einlösende Gerät hatte die Sitzung; das Angebot ist jetzt an seinen Platz gebunden, der Anzeigende holt den Token über `check`). Ein Angebot gilt `PAIR_MS` (Standard 60000) und nur einmal; `/api/pair/claim` ist mengenbegrenzt.
- `POST /api/pair/check {nonce, secret}` → `{claimed, game, pid?, token?, expired?}`; nur mit dem passenden `secret`.
- `POST /api/person/link {token, personId}` verknüpft den Platz mit der Personen-ID (64 Hex-Zeichen = HMAC-SHA256 aus Spielerpass und `serverId`).
- `POST /api/person {personId}` → `{partien:[…]}`: laufende Partien (mit `token`, wenn der Platz noch spielbar ist; pausierte mit `paused: true` und ohne `token`) aus den Räumen und beendete aus `partien.jsonl` (Feld `personId` je Spieler). Beendete Partien tragen `startedAt`, `endedAt`, `minutes`, `rounds`, `result`, `reason`, `winner`, `settings`, `history` (Punkte je Platz und Runde) und `players` mit allen Plätzen (`name`, `color`, `kind`, `vp`; `you: true` beim eigenen Platz) für den Rückblick in „Meine Partien“. `admin: true`, wenn der Pass für die Verwaltung freigeschaltet ist. `GET /api/config` liefert `serverId`; die Datei `DATA_DIR/server.json` hält sie stabil.
- `POST /api/person/resume {personId, game}` → `{ok, token, game, pid}`: setzt eine pausierte Partie fort, wenn ein menschlicher Platz mit dieser Personen-ID existiert, und gibt einen neuen Sitzungstoken aus.
- Alle drei Pass-Anfragen dürfen `profil: {name, color, avatar}` mitschicken (Name, Lieblingsfarbe und Avatar aus dem Browser). Wird der Zugriff vermerkt, speichert der Server gültige Felder am Pass in `DATA_DIR/personen.json`; ungültige bleiben unverändert.
- `/api/person`, `/api/person/resume` und `/api/admin*` sind zusammen auf 300 Anfragen pro Minute begrenzt (global, 429); sonst wäre die Personen-ID ein Orakel für den Pass aus vier Wörtern.

## Verwaltung
- Zugang haben Spielerpässe, deren Personen-ID in `DATA_DIR/admins.json` steht (`{"admins":[{id, notiz, seit}]}`); gepflegt mit dem Hilfsprogramm `admin` (`admin liste | hinzu "<vier Wörter>" [Notiz] | entfernen "<vier Wörter>"`, `DATA_DIR` wie beim Server). Der Server liest die Datei bei jeder Anfrage. Seite: `/verwaltung.html`.
- `POST /api/admin {personId}` → 403 ohne Freischaltung, sonst `{partien, berichte, passe, jetzt}`: alle Räume (Zusammenfassung wie `/api/lobby` plus `paused`, `pausedAt`, `createdAt`, `startedAt`, `rounds`, `watchers`, `players[]` mit `bot`, `left`, `connected`, `pass`), alle Abschlussberichte (neueste zuerst, `key` = `room|endedAt`) und alle bekannten Spielerpässe (`id` = die ersten 12 Hex-Zeichen der Personen-ID, `erst`, `zuletzt`, `bis`, `name`, `color`, `avatar` aus dem Profil des Passes, ersatzweise vom jüngsten Platz bzw. der meistgespielten Farbe, `namen`, `laufend`, `pausiert`, `beendet`, `admin`, `du`). Volle fremde Personen-IDs verlassen den Server nicht.
- `POST /api/admin/loeschen {personId, art, ziel}` mit `art: 'partie'` (Raum-ID; sofort entfernt, ohne Abschlussbericht), `'bericht'` (`key`) oder `'pass'` (gekürzte ID; entfernt den Pass wie nach Ablauf der Aufbewahrung: Register, seine pausierten Partien, Verweise in laufenden Partien und Berichten). Pässe der Verwaltung lassen sich so nicht löschen.
- `POST /api/admin/zusammenlegen {personId, von, nach}` (beide gekürzte IDs) → `{ok, plaetze, berichte}`: ersetzt die Personen-ID `von` durch `nach` an allen Plätzen laufender und pausierter Partien und in den Abschlussberichten (`personIds`, auch das alte Feld `personId`); `von` verschwindet aus dem Register, die Aufbewahrung von `nach` übernimmt die frühere Anlage und den späteren Zugriff. Ein Pass der Verwaltung kann nur `nach` sein.
- Eine laufende Partie pausiert, wenn kein Mensch mehr verbunden ist und **alle** menschlichen Plätze einen Spielerpass haben; sonst wird sie abgeräumt. Pausierte Partien ruhen (`PAUSE_MS`, Standard 7 Tage), stehen nicht in `/api/lobby`, behalten ihre Plätze und werden nach der Frist als abgebrochen berichtet.
