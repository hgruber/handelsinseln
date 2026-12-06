#!/usr/bin/env python3
"""Bot-Vergleich und Stufenmessung über die Arena.

Beispiele:
  # Neuer Stand gegen den eingefrorenen alten Stand (4er-Feld, fair 25 %)
  python3 scripts/vergleich.py --partien 5000

  # Leicht/Mittel/Stark untereinander (3er-Feld, fair 33 %)
  python3 scripts/vergleich.py --stufen --partien 5000

  # Beliebig viele Kandidaten gegen einen festen Anker
  python3 scripts/vergleich.py --kandidat "neu=rust/src/bot-params.json" \
      --kandidat "alt=scripts/bot-params-alt.json" --anker scripts/bot-params-alt.json

Die Arena schreibt JSON mit Siegen, 95-%-Bereich und Punkten; dieses Skript
startet die Felder nacheinander mit denselben Seeds und fasst sie als Tabelle
zusammen. Es ist reines Python ohne Zusatzpakete.
"""
import argparse
import json
import os
import subprocess
import sys
import tempfile


def wilson(k, n):
    """95-%-Wilson-Bereich eines Anteils (nur für die Tabelle, die Arena liefert ihn auch)."""
    if n <= 0:
        return (0.0, 0.0)
    z = 1.959963984540054
    p = k / n
    d = 1.0 + z * z / n
    c = p + z * z / (2.0 * n)
    s = z * (p * (1.0 - p) / n + z * z / (4.0 * n * n)) ** 0.5
    return ((c - s) / d, (c + s) / d)


def arena(arena_pfad, spieler, partien, seed, jobs, zeitlimit):
    cmd = [
        arena_pfad,
        "--partien", str(partien),
        "--seed", str(seed),
        "--spieler", spieler,
        "--json",
        "--zeitlimit", str(zeitlimit),
    ]
    if jobs > 0:
        cmd += ["--jobs", str(jobs)]
    lauf = subprocess.run(cmd, capture_output=True, text=True)
    if lauf.returncode != 0:
        sys.stderr.write(lauf.stderr)
        raise SystemExit(f"Arena fehlgeschlagen (Code {lauf.returncode})")
    return json.loads(lauf.stdout)


def tabelle(zeilen, fair, titel):
    print(f"\n{titel}  (fair je Platz: {100 * fair:.1f} %)")
    print(f"{'Typ':<26} {'Partien':>8} {'Siege':>7} {'Quote':>8} {'±95 %':>7} {'Ø Punkte':>9}")
    for typ, t in zeilen:
        lo, hi = t.get("quote_ci95", wilson(t["siege"], t["partien"]))
        halb = 50.0 * (hi - lo)
        print(f"{typ:<26} {t['partien']:>8} {t['siege']:>7} "
              f"{100 * t['quote']:>7.1f}% {halb:>6.1f} {t['punkte']:>9.2f}")


def kurzname(typ):
    """`name@datei.json` → `name`; Stufen bleiben `leicht/leicht`."""
    return typ.split("@", 1)[0]


def live_kopie(pfad, tmpdir):
    """Parameterdatei mit `style: null` – der Server würfelt den Stil je Partie.

    Die Tuning-Dateien tragen einen festen Stil (für SPSA); im Spiel und damit im
    Vergleich soll der Bot wie im Server spielen, also ohne festen Stil.
    """
    with open(pfad, encoding="utf-8") as f:
        daten = json.load(f)
    daten["style"] = None
    fd, ziel = tempfile.mkstemp(prefix="bot-", suffix=".json", dir=tmpdir)
    with os.fdopen(fd, "w", encoding="utf-8") as f:
        json.dump(daten, f)
    return ziel


def main():
    ap = argparse.ArgumentParser(description="Bot-Vergleich und Stufenmessung")
    ap.add_argument("--arena", default="rust/target/release/arena")
    ap.add_argument("--partien", type=int, default=5000)
    ap.add_argument("--seed", type=int, default=500000)
    ap.add_argument("--jobs", type=int, default=0, help="0 = alle Kerne")
    ap.add_argument("--zeitlimit", type=int, default=20)
    ap.add_argument("--neu", default="rust/src/bot-params.json")
    ap.add_argument("--alt", default="scripts/bot-params-alt.json")
    ap.add_argument("--stufen", action="store_true", help="leicht/mittel/stark im 3er-Feld")
    ap.add_argument("--kandidat", action="append", default=[], metavar="NAME=DATEI")
    ap.add_argument("--anker", default=None, help="Ankerdatei für --kandidat (Standard: --alt)")
    ap.add_argument("--json-ausgabe", default=None)
    args = ap.parse_args()

    tmpdir = tempfile.mkdtemp(prefix="vergleich-")
    gesamt = []
    if args.stufen:
        feld = "leicht/leicht,mittel/mittel,stark/stark"
        daten = arena(args.arena, feld, args.partien, args.seed, args.jobs, args.zeitlimit)
        zeilen = [(kurzname(t["typ"]), t) for t in daten["typen"]]
        tabelle(zeilen, 1.0 / 3.0, "Stufen (3er-Feld)")
        gesamt.append({"feld": "stufen", "daten": daten})

    if args.neu and args.alt:
        neu = live_kopie(args.neu, tmpdir)
        alt = live_kopie(args.alt, tmpdir)
        feld = f"neu@{neu},alt@{alt},alt@{alt},alt@{alt}"
        daten = arena(args.arena, feld, args.partien, args.seed + 100_000, args.jobs, args.zeitlimit)
        zeilen = [(kurzname(t["typ"]), t) for t in daten["typen"]]
        tabelle(zeilen, 0.25, "Neu gegen alt (4er-Feld, neu auf einem Platz)")
        gesamt.append({"feld": "neu_alt", "daten": daten})

    for spec in args.kandidat:
        if "=" not in spec:
            raise SystemExit(f"--kandidat erwartet NAME=DATEI, bekam {spec!r}")
        name, datei = spec.split("=", 1)
        anker = live_kopie(args.anker or args.alt, tmpdir)
        datei = live_kopie(datei, tmpdir)
        feld = f"{name}@{datei},anker@{anker},anker@{anker},anker@{anker}"
        daten = arena(args.arena, feld, args.partien, args.seed + 200_000, args.jobs, args.zeitlimit)
        zeilen = [(kurzname(t["typ"]), t) for t in daten["typen"]]
        tabelle(zeilen, 0.25, f"Kandidat {name} gegen Anker")
        gesamt.append({"feld": name, "daten": daten})

    if args.json_ausgabe:
        with open(args.json_ausgabe, "w", encoding="utf-8") as f:
            json.dump(gesamt, f, indent=2, ensure_ascii=False)
        print(f"\nRohdaten: {args.json_ausgabe}")


if __name__ == "__main__":
    main()
