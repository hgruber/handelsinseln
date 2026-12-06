#!/usr/bin/env python3
"""SPSA-Tuner für die Bot-Arena.

Die Arena kann je Platz eine Parameterdatei laden (`typ@datei.json`). Dieses Skript
optimiert die numerischen Strategieparameter eines Kandidaten gegen einen festen
Champion: Kandidat an einem Platz, Champion an den übrigen Plätzen, gleiche Seeds für
beide Störungen (gepaarte Auswertung). Die Sitzreihenfolge rotiert wie in der Arena.

Aufruf:
  python3 scripts/tunen.py --champion rust/src/bot-params.json --ausgang /tmp/getunt.json
  python3 scripts/tunen.py --partien 400 --iterationen 40 --jobs 32   # Threadripper

Geschrieben wird nur `--ausgang`; der Champion bleibt unverändert. Übernehmen lässt sich
der beste Satz danach bewusst per `cp` (die Standardwerte in `rust/src/botplay.rs` zählen).
"""
import argparse
import copy
import json
import math
import os
import random
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor

# Grenzen der optimierten Parameter. Für Listen zählt der Schlüssel vor dem Index.
BOUNDS = {
    "res_w": (0.3, 3.0),
    "goal_pref": (0.0, 3.0),
    "var_w": (0.0, 5.0),
    "port_w": (0.0, 5.0),
    "exp_w": (0.0, 3.0),
    "edge_min": (0.0, 6.0),
    "dev_val": (0.0, 3.0),
    "dev_buy": (0.0, 12.0),
    "setup_zufall": (0.0, 1.0),
    "lage_zufall": (0.0, 1.0),
    "nutzen_neben": (0.0, 1.0),
    "goal_wait": (0.0, 10.0),
    "trade_gain": (-1.0, 1.0),
    "trade_loss": (-1.0, 0.0),
    "trade_net": (-1.0, 1.0),
    "trade_harm": (-1.0, 0.0),
    "trade_behind": (0.0, 2.0),
    "offer_net": (0.0, 2.0),
    "offer_gain": (-1.0, 1.0),
    "offer_loss": (-1.0, 0.0),
    "robber_own": (0.0, 10.0),
    "robber_lead": (0.5, 4.0),
    "robber_cards": (0.0, 0.5),
    "road_chase": (0.0, 12.0),
    "road_val": (0.0, 8.0),
    "road_factor": (0.0, 1.0),
    "vscore_fresh": (1.0, 2.0),
    "vscore_fresh_below": (0.0, 10.0),
    "vscore_gold": (0.0, 3.0),
    "harbor_any": (0.0, 5.0),
    "harbor_same": (0.0, 2.0),
    "exp_factor": (0.0, 3.0),
    "city_base": (5.0, 20.0),
    "settlement_base": (5.0, 20.0),
    "deny_w": (0.0, 2.0),
}


def flatten(doc, prefix=""):
    """Alle Blätter einer JSON-Struktur als (Pfad, Wert)."""
    if isinstance(doc, dict):
        for k, v in doc.items():
            yield from flatten(v, f"{prefix}.{k}" if prefix else k)
    elif isinstance(doc, list):
        for i, v in enumerate(doc):
            yield from flatten(v, f"{prefix}.{i}")
    else:
        yield prefix, doc


def get_path(doc, path):
    cur = doc
    for part in path.split("."):
        cur = cur[int(part)] if isinstance(cur, list) else cur[part]
    return cur


def set_path(doc, path, value):
    parts = path.split(".")
    cur = doc
    for part in parts[:-1]:
        cur = cur[int(part)] if isinstance(cur, list) else cur[part]
    last = parts[-1]
    if isinstance(cur, list):
        cur[int(last)] = value
    else:
        cur[last] = value


def tunable(path):
    parts = path.split(".")
    if parts[0] == "style":
        return False
    if parts[-1] == "offers":
        return False
    # Wirken nur beim Standard-Bot (style None) bzw. nur für die Stufen leicht/mittel;
    # der Kandidat spielt mit festem Stil und der Stufe stark.
    if parts[-1] in ("setup_zufall", "lage_zufall", "noise_leicht", "noise_mittel"):
        return False
    return True


def bounds_for(path):
    parts = path.split(".")
    key = parts[-2] if parts[-1].isdigit() else parts[-1]
    return BOUNDS.get(key)


def make_params(champion, paths, t):
    doc = copy.deepcopy(champion)
    for path, x in zip(paths, t):
        lo, hi = bounds_for(path)
        set_path(doc, path, lo + x * (hi - lo))
    return doc


def evaluate(arena, params, champion_path, partien, seed, jobs, zeitlimit, tmpdir, tag):
    pfad = os.path.join(tmpdir, f"kandidat-{tag}.json")
    with open(pfad, "w", encoding="utf-8") as f:
        json.dump(params, f)
    spieler = f"kandidat@{pfad},champion@{champion_path},champion@{champion_path},champion@{champion_path}"
    cmd = [
        arena,
        "--partien", str(partien),
        "--seed", str(seed),
        "--spieler", spieler,
        "--json",
        "--jobs", str(jobs),
        "--zeitlimit", str(zeitlimit),
    ]
    out = subprocess.run(cmd, capture_output=True, text=True)
    if out.returncode != 0:
        sys.stderr.write(out.stderr)
        raise SystemExit(f"arena fehlgeschlagen (Code {out.returncode})")
    data = json.loads(out.stdout)
    for t in data["typen"]:
        if t["typ"].startswith("kandidat@"):
            return t["siege"], t["partien"], data
    raise SystemExit("arena lieferte keinen Kandidaten-Eintrag")


def kandidat(data):
    """Eintrag des Kandidaten in der Arena-Ausgabe."""
    for t in data["typen"]:
        if t["typ"].startswith("kandidat@"):
            return t
    return {"punkte": 0.0}


def wilson(k, n):
    """95-%-Wilson-Bereich eines Anteils (k von n)."""
    if n <= 0:
        return (0.0, 0.0)
    z = 1.959963984540054
    p = k / n
    d = 1.0 + z * z / n
    c = p + z * z / (2.0 * n)
    s = z * math.sqrt(p * (1.0 - p) / n + z * z / (4.0 * n * n))
    return ((c - s) / d, (c + s) / d)


def main():
    ap = argparse.ArgumentParser(description="SPSA-Tuner für die Bot-Arena")
    ap.add_argument("--arena", default="rust/target/release/arena")
    ap.add_argument("--champion", default="rust/src/bot-params.json")
    ap.add_argument("--ausgang", required=True)
    ap.add_argument("--partien", type=int, default=300, help="Partien je Störung und Iteration")
    ap.add_argument("--iterationen", type=int, default=20)
    ap.add_argument("--jobs", type=int, default=0, help="0 = alle Kerne; plus/minus laufen parallel mit je der Hälfte")
    ap.add_argument("--zeitlimit", type=int, default=20, help="Sekunden je Partie (0 = ohne Grenze)")
    ap.add_argument("--seed", type=int, default=1000)
    ap.add_argument("--c", type=float, default=0.08, help="anfängliche Störweite (Anteil des Wertebereichs)")
    ap.add_argument("--a", type=float, default=0.15, help="anfängliche Schrittweite")
    ap.add_argument("--pruefung", type=int, default=1000, help="Partien der Abschlussprüfung")
    ap.add_argument("--trocken", action="store_true", help="nur Parameter und Grenzen zeigen")
    args = ap.parse_args()

    with open(args.champion, encoding="utf-8") as f:
        champion = json.load(f)
    paths = []
    for p, v in flatten(champion):
        if isinstance(v, bool) or not isinstance(v, (int, float)):
            continue
        if not tunable(p):
            continue
        if bounds_for(p) is None:
            sys.stderr.write(f"ohne Grenzen, wird nicht optimiert: {p}\n")
            continue
        paths.append(p)
    if not paths:
        raise SystemExit("keine optimierbaren Parameter gefunden")
    lo = []
    t = []
    for p in paths:
        a, b = bounds_for(p)
        v = get_path(champion, p)
        x = (v - a) / (b - a)
        if not 0.0 <= x <= 1.0:
            raise SystemExit(f"{p}={v} liegt außerhalb der Grenzen [{a}, {b}]")
        lo.append(a)
        t.append(x)
    if args.trocken:
        print(f"{len(paths)} Parameter")
        for p, x in zip(paths, t):
            a, b = bounds_for(p)
            print(f"  {p:44s} {a + x * (b - a):9.4f}  [{a}, {b}]")
        return

    rng = random.Random(args.seed)
    tmpdir = tempfile.mkdtemp(prefix="tunen-")
    jobs = args.jobs if args.jobs > 0 else (os.cpu_count() or 1)
    jobs_each = max(1, jobs // 2)
    print(f"{len(paths)} Parameter, {args.iterationen} Iterationen, {args.partien} Partien je Störung, "
          f"{jobs} Threads (je {jobs_each} für plus/minus), Zeitlimit {args.zeitlimit} s, "
          f"Champion {args.champion}", file=sys.stderr)
    for k in range(args.iterationen):
        c = args.c / (k + 1) ** 0.101
        a = args.a / (k + 1) ** 0.602
        delta = [1.0 if rng.random() < 0.5 else -1.0 for _ in paths]
        t_plus = [min(1.0, max(0.0, x + c * d)) for x, d in zip(t, delta)]
        t_minus = [min(1.0, max(0.0, x - c * d)) for x, d in zip(t, delta)]
        seed_k = args.seed + k * args.partien
        args_p = (args.arena, make_params(champion, paths, t_plus), args.champion,
                  args.partien, seed_k, jobs_each, args.zeitlimit, tmpdir, "plus")
        args_m = (args.arena, make_params(champion, paths, t_minus), args.champion,
                  args.partien, seed_k, jobs_each, args.zeitlimit, tmpdir, "minus")
        with ThreadPoolExecutor(max_workers=2) as ex:
            fp = ex.submit(evaluate, *args_p)
            fm = ex.submit(evaluate, *args_m)
            sp, cp, dp = fp.result()
            sm, cm, dm = fm.result()
        # Abgebrochene (zähe) Partien zählen als Niederlage des Kandidaten.
        jp = sp / args.partien
        jm = sm / args.partien
        g = [(jp - jm) / (2.0 * c) * d for d in delta]
        t = [min(1.0, max(0.0, x + a * gi)) for x, gi in zip(t, g)]
        with open(args.ausgang, "w", encoding="utf-8") as f:
            json.dump(make_params(champion, paths, t), f, indent=2)
        print(
            f"Iteration {k + 1:3d}/{args.iterationen}: Kandidat {100 * jp:5.1f} % / {100 * jm:5.1f} % "
            f"gegen Champion (je {args.partien} Partien, {cp}/{cm} gewertet, "
            f"{dp['abgebrochen']}/{dm['abgebrochen']} Abbrüche), "
            f"Ø Punkte {kandidat(dp)['punkte']:.2f}/{kandidat(dm)['punkte']:.2f}, "
            f"Schritt {a:.3f}, Störung {c:.3f}",
            file=sys.stderr,
        )

    # Abschlussprüfung mit größerer Partienzahl gegen den unveränderten Champion.
    sp, cp, e = evaluate(args.arena, make_params(champion, paths, t), args.champion,
                         args.pruefung, args.seed + 900_000, jobs, args.zeitlimit, tmpdir, "pruefung")
    j = sp / args.pruefung
    ci = wilson(sp, args.pruefung)
    print(f"Abschluss: {100 * j:.1f} % Siege (95 %: {100 * ci[0]:.1f}–{100 * ci[1]:.1f} %), "
          f"fair wären 25,0 %; {cp}/{args.pruefung} gewertet, {e['abgebrochen']} Abbrüche, "
          f"Ø Punkte {kandidat(e)['punkte']:.2f}", file=sys.stderr)
    with open(args.ausgang, "w", encoding="utf-8") as f:
        json.dump(make_params(champion, paths, t), f, indent=2)
    print(f"Ergebnis: {args.ausgang}")


if __name__ == "__main__":
    main()
