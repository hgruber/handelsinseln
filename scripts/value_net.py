#!/usr/bin/env python3
"""Value-Net auf Arena-Partien.

Die Arena schreibt mit `--export DATEI` je Zug des aktiven Spielers eine Zeile:
`game,pid,turn,y_win,y_vp,f0,...`. `game` ist der Seed der Partie; die Aufteilung
in Training und Prüfung erfolgt deshalb **nach Partie**, damit Zeilen derselben
Partie nicht auf beiden Seiten landen.

Aufruf (auf dem Threadripper mit der PyTorch-Umgebung):
  /tmp/venv-bot/bin/python scripts/value_net.py --csv value.csv --out value-net

Ziele: `--ziel win` (Standard, BCE, Sigmoid), `vp` (Siegpunkte, MSE, Rohwert) oder
`rang` (`n + 1 - Rang` je Partie, MSE, Rohwert). `--verlust paar` trainiert stattdessen
ein Ranking aus zeitlich benachbarten Zeilen verschiedener Spieler derselben Partie
(Bradley-Terry, Ausgabe roh). `--merkmale 183` trainiert nur auf dem Grundblock, sonst
werden alle Spalten verwendet.

Für die Rust-Inferenz (Arena-Typ `wert`):
  ... --export-json value-net-rust.json
  Die Datei enthält Gewichte, Mittel/Streuung und einige Prüfzeilen samt
  PyTorch-Wahrscheinlichkeit; `rust/tests/value_net.rs` prüft die Parität.
"""
import argparse
import json
import os
import time

import numpy as np
import torch
import torch.nn.functional as F
from torch import nn


def auc_roc(y, p):
    """AUC über Rangsummen (Mann-Whitney), mit gemittelten Rängen bei Gleichstand."""
    y = np.asarray(y)
    p = np.asarray(p, dtype=np.float64)
    pos = y >= 0.5
    n1 = int(pos.sum())
    n0 = int((~pos).sum())
    if n1 == 0 or n0 == 0:
        return 0.5
    _, inv, counts = np.unique(p, return_inverse=True, return_counts=True)
    order = np.argsort(p, kind="mergesort")
    rang = np.empty(len(p), dtype=np.float64)
    rang[order] = np.arange(1, len(p) + 1)
    summen = np.bincount(inv, weights=rang)
    mittel = summen / counts
    rang = mittel[inv]
    return float((rang[pos].sum() - n1 * (n1 + 1) / 2.0) / (n0 * n1))


def log_loss(y, p):
    p = np.clip(np.asarray(p, dtype=np.float64), 1e-6, 1.0 - 1e-6)
    y = np.asarray(y, dtype=np.float64)
    return float(-(y * np.log(p) + (1.0 - y) * np.log(1.0 - p)).mean())


def mittlere_raenge(v):
    """1-basierte Ränge mit Mittelwert bei Gleichstand (wie in `auc_roc`)."""
    v = np.asarray(v, dtype=np.float64)
    _, inv, counts = np.unique(v, return_inverse=True, return_counts=True)
    cum = np.cumsum(counts)
    mittel = (cum - counts + 1 + cum) / 2.0
    return mittel[inv]


def spearman(y, p):
    """Rangkorrelation über gemittelte Ränge."""
    y = np.asarray(y, dtype=np.float64)
    p = np.asarray(p, dtype=np.float64)
    if len(y) < 2:
        return 0.0
    ry = mittlere_raenge(y)
    rp = mittlere_raenge(p)
    ry = ry - ry.mean()
    rp = rp - rp.mean()
    nenner = np.sqrt((ry * ry).sum() * (rp * rp).sum())
    return float((ry * rp).sum() / nenner) if nenner > 0 else 0.0


def rang_ziel(games, pids, vp):
    """Ziel `n + 1 - Rang` je Partie: Rang 1 = höchste Siegpunkte, Gleichstand gemittelt.

    Bewertet werden die Spieler (`n` = Zahl der Plätze), nicht die CSV-Zeilen; jede Zeile
    eines Spielers bekommt dessen Endrang. `pids` identifiziert den Spieler je Zeile.
    """
    games = np.asarray(games, dtype=np.int64)
    pids = np.asarray(pids, dtype=np.int64)
    vp = np.asarray(vp, dtype=np.float64)
    _, inv = np.unique(np.stack([games, pids], axis=1), axis=0, return_inverse=True)
    npairs = int(inv.max()) + 1 if len(inv) else 0
    pair_vp = np.zeros(npairs)
    pair_game = np.zeros(npairs, dtype=np.int64)
    pair_vp[inv] = vp
    pair_game[inv] = games
    idx = np.lexsort((pair_vp, pair_game))
    gs = pair_game[idx]
    starts = np.flatnonzero(np.r_[True, gs[1:] != gs[:-1]])
    ends = np.r_[starts[1:], len(gs)]
    ziel_paar = np.empty(npairs, dtype=np.float64)
    for s, e in zip(starts, ends):
        # `mittlere_raenge` ist aufsteigend (niedrigster Wert = 1). Rang 1 = bester, also
        # ist das Ziel n + 1 - Rang = aufsteigender Rang; höher = besser.
        ziel_paar[idx[s:e]] = mittlere_raenge(pair_vp[idx[s:e]])
    return ziel_paar[inv]


def rang_treffer(games, y_ziel, p):
    """Anteil der Partien, in denen der vorhergesagte Beste auch tatsächlich bester ist."""
    games = np.asarray(games, dtype=np.int64)
    y_ziel = np.asarray(y_ziel, dtype=np.float64)
    p = np.asarray(p, dtype=np.float64)
    if len(games) == 0:
        return 0.0
    idx = np.lexsort((p, games))
    gs, ys, ps = games[idx], y_ziel[idx], p[idx]
    starts = np.flatnonzero(np.r_[True, gs[1:] != gs[:-1]])
    ends = np.r_[starts[1:], len(gs)]
    treffer = 0
    for s, e in zip(starts, ends):
        yy = ys[s:e]
        pp = ps[s:e]
        echt = yy >= yy.max() - 1e-9
        gewaehlt = pp >= pp.max() - 1e-12
        if (echt & gewaehlt).any():
            treffer += 1
    return float(treffer / len(starts)) if len(starts) else 0.0


class MLP(nn.Module):
    def __init__(self, d_in, hidden):
        super().__init__()
        layers = []
        last = d_in
        for h in hidden:
            layers += [nn.Linear(last, h), nn.ReLU()]
            last = h
        layers.append(nn.Linear(last, 1))
        self.net = nn.Sequential(*layers)

    def forward(self, x):
        return self.net(x).squeeze(1)


def lade_csv(pfad):
    t0 = time.time()
    with open(pfad, encoding="utf-8") as f:
        kopf = f.readline().strip().split(",")
    # Distillation: `game,pid,turn,art,kandidat,y_pimc,f0...` (6 Meta-Spalten).
    nmeta = 6 if "y_pimc" in kopf else 5
    daten = np.loadtxt(pfad, delimiter=",", skiprows=1, dtype=np.float64)
    if daten.ndim == 1:
        daten = daten.reshape(1, -1)
    meta = daten[:, :nmeta]
    x = daten[:, nmeta:]
    print(f"{len(daten):,} Zeilen, {x.shape[1]} Merkmale, geladen in {time.time()-t0:.1f} s")
    return meta, x, nmeta


def aufteilung(games, val_frac, seed):
    uniq = np.unique(games)
    rng = np.random.default_rng(seed)
    rng.shuffle(uniq)
    nval = max(1, int(round(len(uniq) * val_frac)))
    pruef = set(uniq[:nval].tolist())
    maske = np.isin(games, list(pruef))
    return ~maske, maske, len(uniq), nval


def kennzahlen(y, p):
    p = np.clip(p, 1e-6, 1 - 1e-6)
    return {
        "n": int(len(y)),
        "basisrate": float(y.mean()) if len(y) else 0.0,
        "auc": auc_roc(y, p),
        "genauigkeit": float(((p >= 0.5) == (y >= 0.5)).mean()) if len(y) else 0.0,
        "brier": float(((p - y) ** 2).mean()) if len(y) else 0.0,
        "logloss": log_loss(y, p) if len(y) else 0.0,
    }


def kennzahlen_ziel(ziel, games, y_ziel, p, y_win=None):
    """Prüf-Metriken des Ziels; die Sieg-AUC bleibt als Referenz erhalten, wenn es sie gibt."""
    if ziel == "win":
        return kennzahlen(y_ziel, p)
    d = {
        "n": int(len(y_ziel)),
        "mae": float(np.abs(p - y_ziel).mean()) if len(y_ziel) else 0.0,
        "spearman": spearman(y_ziel, p),
    }
    if y_win is not None:
        d["win_auc"] = auc_roc(y_win, p)
    if ziel == "rang":
        d["rang_treffer"] = rang_treffer(games, y_ziel, p)
    return d


def phasen_kennzahlen(ziel, turn, y_ziel, p, y_win=None):
    """Prüf-Metriken je Viertel der Zugnummer (Früh-, Mittel-, Spätspiel)."""
    turn = np.asarray(turn)
    if len(turn) == 0:
        return []
    bins = np.digitize(turn, np.quantile(turn, [0.25, 0.5, 0.75]))
    out = []
    for b in range(4):
        m = bins == b
        if not m.any():
            continue
        d = {"von": int(turn[m].min()), "bis": int(turn[m].max()), "n": int(m.sum())}
        if ziel == "win":
            d["auc"] = auc_roc(y_ziel[m], p[m])
            d["brier"] = float(((p[m] - y_ziel[m]) ** 2).mean())
            d["basisrate"] = float(y_ziel[m].mean())
        else:
            d["mae"] = float(np.abs(p[m] - y_ziel[m]).mean())
            d["spearman"] = spearman(y_ziel[m], p[m])
            d["ziel"] = float(y_ziel[m].mean())
        d["vorhersage"] = float(p[m].mean())
        if y_win is not None:
            d["win_auc"] = auc_roc(y_win[m], p[m])
        out.append(d)
    return out


def paar_indizes(games, pids, turn, vp):
    """Paare für den Ranking-Verlust.

    Jede Zeile wird mit der nächsten Zeile einer **anderen Spieler-ID** derselben Partie
    gepaart (nach Zugnummer sortiert). So liegen die verglichenen Zustände zeitlich nah und
    die Präferenz kommt aus dem End-Siegpunktestand. `lab` ist 1, wenn die erste Zeile
    besser ist, sonst -1; Gleichstände entfallen.
    """
    games = np.asarray(games, dtype=np.int64)
    pids = np.asarray(pids, dtype=np.int64)
    turn = np.asarray(turn, dtype=np.int64)
    vp = np.asarray(vp, dtype=np.float64)
    order = np.lexsort((turn, games))
    gs = games[order]
    starts = np.flatnonzero(np.r_[True, gs[1:] != gs[:-1]])
    ends = np.r_[starts[1:], len(gs)]
    ia, ib, lab = [], [], []
    for s, e in zip(starts, ends):
        rows = order[s:e]
        for k in range(len(rows)):
            r = rows[k]
            for k2 in range(k + 1, len(rows)):
                j = rows[k2]
                if pids[j] == pids[r]:
                    continue
                if vp[r] > vp[j]:
                    ia.append(r)
                    ib.append(j)
                    lab.append(1.0)
                elif vp[r] < vp[j]:
                    ia.append(r)
                    ib.append(j)
                    lab.append(-1.0)
                break
    return (np.asarray(ia, dtype=np.int64),
            np.asarray(ib, dtype=np.int64),
            np.asarray(lab, dtype=np.float32))


def kennzahlen_paare(games, pids, vp, scores, ia, ib, lab):
    """Paar-Genauigkeit sowie Rangkorrelation und Treffer je Partie (Positionen)."""
    d = scores[ia] - scores[ib]
    genau = float(((d * lab) > 0).mean()) if len(lab) else 0.0
    _, inv = np.unique(np.stack([games, pids], axis=1), axis=0, return_inverse=True)
    npair = int(inv.max()) + 1 if len(inv) else 0
    summe = np.bincount(inv, weights=scores, minlength=npair)
    anzahl = np.bincount(inv, minlength=npair)
    mittel = summe / np.maximum(anzahl, 1)
    pair_vp = np.zeros(npair)
    pair_vp[inv] = vp
    pair_game = np.zeros(npair, dtype=np.int64)
    pair_game[inv] = games
    idx = np.argsort(pair_game, kind="mergesort")
    gs = pair_game[idx]
    starts = np.flatnonzero(np.r_[True, gs[1:] != gs[:-1]])
    ends = np.r_[starts[1:], len(gs)]
    rho, treffer, partien = [], 0, 0
    for s, e in zip(starts, ends):
        ii = idx[s:e]
        if len(ii) < 2:
            continue
        y = pair_vp[ii]
        p = mittel[ii]
        rho.append(spearman(y, p))
        partien += 1
        if ((y >= y.max() - 1e-9) & (p >= p.max() - 1e-12)).any():
            treffer += 1
    return {
        "n": int(len(scores)),
        "paare": int(len(lab)),
        "paar_genauigkeit": genau,
        "spearman": float(np.mean(rho)) if rho else 0.0,
        "rang_treffer": float(treffer / partien) if partien else 0.0,
    }


def exportiere_json(model, mittel, streuung, hidden, ziel, ziel_mittel, pfad, probe_x, probe_p):
    """Modell als JSON für die Rust-Inferenz schreiben (Gewichte in PyTorch-Reihenfolge)."""
    sd = model.state_dict()
    layers = []
    i = 0
    while f"net.{i}.weight" in sd:
        w = sd[f"net.{i}.weight"].detach().cpu().double().numpy().tolist()
        b = sd[f"net.{i}.bias"].detach().cpu().double().numpy().tolist()
        layers.append({"w": w, "b": b})
        i += 2
    daten = {
        "features": int(len(mittel)),
        "hidden": [int(h) for h in hidden],
        "ziel": ziel,
        "ziel_mittel": float(ziel_mittel),
        "mean": [float(x) for x in mittel],
        "std": [float(x) for x in streuung],
        "layers": layers,
        "probe": {
            "rows": [[float(x) for x in row] for row in probe_x],
            # bei win Wahrscheinlichkeit, bei vp/rang der Rohwert
            "p": [float(x) for x in probe_p],
        },
    }
    with open(pfad, "w", encoding="utf-8") as f:
        json.dump(daten, f, ensure_ascii=False)
    print(f"Rust-Modell: {pfad} ({len(layers)} Schichten, {len(probe_x)} Prüfzeilen)")


def trainiere_paar(args, games, pids, turn, y_vp, x, tr, va, nspiele, npruef,
                   mittel, streuung, xtr, xva, geraet):
    """Ranking-Modell: paarweise Präferenzen aus dem End-Siegpunktestand."""
    ia, ib, lab = paar_indizes(games, pids, turn, y_vp)
    trp, vap = tr[ia], va[ia]
    ia_tr, ib_tr, lab_tr = ia[trp], ib[trp], lab[trp]
    ia_va_raw, ib_va_raw, lab_va = ia[vap], ib[vap], lab[vap]
    pos_tr = np.full(len(games), -1, dtype=np.int64)
    pos_tr[tr] = np.arange(int(tr.sum()))
    pos_va = np.full(len(games), -1, dtype=np.int64)
    pos_va[va] = np.arange(int(va.sum()))
    ia_tr_p, ib_tr_p = pos_tr[ia_tr], pos_tr[ib_tr]
    ia_va_p, ib_va_p = pos_va[ia_va_raw], pos_va[ib_va_raw]
    print(f"Ranking-Paare: Training {len(ia_tr):,}, Prüfung {len(ia_va_p):,}")

    hidden = [int(h) for h in args.hidden.split(",") if h.strip()]
    model = MLP(x.shape[1], hidden).to(geraet)
    opt = torch.optim.AdamW(model.parameters(), lr=args.lr, weight_decay=1e-4)
    beste, beste_epoche, ohne, lauf = -1.0, 0, 0, []
    n = len(ia_tr_p)
    for epoche in range(1, args.epochs + 1):
        model.train()
        perm = torch.randperm(n)
        summe = 0.0
        for i in range(0, n, args.batch):
            idx = perm[i:i + args.batch]
            a = torch.from_numpy(ia_tr_p[idx])
            b = torch.from_numpy(ib_tr_p[idx])
            l = torch.from_numpy(lab_tr[idx]).to(geraet)
            opt.zero_grad()
            sa = model(xtr[a].to(geraet))
            sb = model(xtr[b].to(geraet))
            loss = -F.logsigmoid((sa - sb) * l).mean()
            loss.backward()
            opt.step()
            summe += float(loss) * len(idx)
        model.eval()
        with torch.no_grad():
            sva = model(xva.to(geraet)).cpu().numpy()
        met = kennzahlen_paare(games[va], pids[va], y_vp[va], sva, ia_va_p, ib_va_p, lab_va)
        lauf.append({"epoche": epoche, "verlust": summe / n, **met})
        print(f"Epoche {epoche:3d}: Verlust {summe/n:.4f}, Paar-Genauigkeit "
              f"{met['paar_genauigkeit']:.4f}, Spearman {met['spearman']:.4f}, "
              f"Rang-Treffer {met['rang_treffer']:.3f}")
        if met["paar_genauigkeit"] > beste + 1e-6:
            beste = met["paar_genauigkeit"]
            beste_epoche = epoche
            ohne = 0
            os.makedirs(os.path.dirname(args.out) or ".", exist_ok=True)
            torch.save({
                "state": model.state_dict(),
                "mean": mittel.tolist(),
                "std": streuung.tolist(),
                "hidden": hidden,
                "features": int(x.shape[1]),
                "ziel": "rang",
            }, args.out + ".pt")
        else:
            ohne += 1
            if ohne >= args.geduld:
                print(f"Keine Verbesserung seit {ohne} Epochen, Ende.")
                break

    stand = torch.load(args.out + ".pt", map_location=geraet, weights_only=False)
    model.load_state_dict(stand["state"])
    model.eval()
    with torch.no_grad():
        roh_tr = model(xtr.to(geraet)).cpu().numpy()
    # Der paarweise Verlust legt nur die Reihenfolge fest; die Ausgabe wird linear auf die
    # Skala des Rangziels (1..n) kalibriert, damit sie zum Endwert im PIMC passt.
    rang = rang_ziel(games, pids, y_vp).astype(np.float64)
    a, b = np.polyfit(roh_tr, rang[tr], 1)
    if not np.isfinite(a) or a <= 1e-9:
        a, b = 1.0, 0.0
    with torch.no_grad():
        letzte = model.net[-1]
        letzte.weight.mul_(float(a))
        letzte.bias.mul_(float(a)).add_(float(b))
    stand["state"] = model.state_dict()
    stand["kalibrierung"] = [float(a), float(b)]
    torch.save(stand, args.out + ".pt")
    with torch.no_grad():
        ptr = model(xtr.to(geraet)).cpu().numpy()
        pva = model(xva.to(geraet)).cpu().numpy()
    ziel_mittel = float(ptr.mean())
    if args.export_json:
        idx = np.where(va)[0][: max(0, args.probe)]
        probe_x = x[idx]
        if len(idx):
            px = torch.from_numpy(((probe_x - mittel) / streuung).astype(np.float32)).to(geraet)
            with torch.no_grad():
                probe_p = model(px).cpu().numpy()
        else:
            probe_p = np.zeros(0)
        exportiere_json(model, mittel, streuung, hidden, "rang", ziel_mittel,
                        args.export_json, probe_x, probe_p)
    bericht = {
        "csv": args.csv,
        "geraet": str(geraet),
        "features": int(x.shape[1]),
        "hidden": hidden,
        "ziel": "rang",
        "verlust": "paar",
        "kalibrierung": [float(a), float(b)],
        "ziel_mittel": ziel_mittel,
        "partien": nspiele,
        "pruefpartien": npruef,
        "zeilen_training": int(tr.sum()),
        "zeilen_pruefung": int(va.sum()),
        "beste_epoche": beste_epoche,
        "beste_pruef_metrik": float(beste),
        "training": kennzahlen_paare(
            games[tr], pids[tr], y_vp[tr], ptr, ia_tr_p, ib_tr_p, lab_tr),
        "pruefung": kennzahlen_paare(
            games[va], pids[va], y_vp[va], pva, ia_va_p, ib_va_p, lab_va),
        "verlauf": lauf,
    }
    with open(args.out + ".json", "w", encoding="utf-8") as f:
        json.dump(bericht, f, indent=2, ensure_ascii=False)
    print(json.dumps({k: bericht[k] for k in
                      ("ziel", "verlust", "beste_epoche", "beste_pruef_metrik", "pruefung")},
                     indent=2, ensure_ascii=False))
    print(f"Modell: {args.out}.pt, Bericht: {args.out}.json")


def kandidat_paare(meta, y):
    """Paare innerhalb einer Entscheidung: Präferenz aus dem Suchwert.

    Ein Block beginnt bei `kandidat == 0` (jede PIMC-Entscheidung schreibt ihre Kandidaten
    zusammenhängend). Gleichstände entfallen.
    """
    kandidat = meta[:, 4].astype(np.int64)
    starts = np.flatnonzero(kandidat == 0)
    if len(starts) == 0 or starts[0] != 0:
        starts = np.r_[0, starts]
    ends = np.r_[starts[1:], len(meta)]
    ia, ib, lab = [], [], []
    for s, e in zip(starts, ends):
        ys = y[s:e]
        m = len(ys)
        for a in range(m):
            for b in range(a + 1, m):
                if ys[a] > ys[b] + 1e-9:
                    ia.append(s + a)
                    ib.append(s + b)
                    lab.append(1.0)
                elif ys[b] > ys[a] + 1e-9:
                    ia.append(s + b)
                    ib.append(s + a)
                    lab.append(1.0)
    return (np.asarray(ia, dtype=np.int64),
            np.asarray(ib, dtype=np.int64),
            np.asarray(lab, dtype=np.float32))


def kandidat_kennzahlen(meta, y, s):
    """Kandidaten-Treffer, Platzverteilung und Spearman innerhalb der Entscheidung."""
    kandidat = meta[:, 4].astype(np.int64)
    starts = np.flatnonzero(kandidat == 0)
    if len(starts) == 0 or starts[0] != 0:
        starts = np.r_[0, starts]
    ends = np.r_[starts[1:], len(meta)]
    treffer = 0
    geprueft = 0
    rho = []
    platz = np.zeros(8, dtype=np.int64)
    for a, e in zip(starts, ends):
        if e - a < 2:
            continue
        yg, sg = y[a:e], s[a:e]
        if yg.max() - yg.min() < 1e-9:
            continue
        geprueft += 1
        if yg[int(np.argmax(sg))] >= yg.max() - 1e-9:
            treffer += 1
        best = int(np.argmax(yg))
        platz[min(7, int((sg > sg[best] + 1e-6).sum()))] += 1
        rho.append(spearman(yg, sg))
    return {
        "n": int(geprueft),
        "kandidat_treffer": treffer / geprueft if geprueft else 0.0,
        "platz": (platz / geprueft * 100).round(2).tolist() if geprueft else [],
        "spearman": float(np.mean(rho)) if rho else 0.0,
    }


def trainiere_kandidat(args, meta, x, tr, va, y_pimc, nspiele, npruef,
                       mittel, streuung, xtr, xva, geraet):
    """Ranking-Destillation: paarweise Kandidaten derselben Entscheidung."""
    meta_tr, y_tr = meta[tr], y_pimc[tr]
    meta_va, y_va = meta[va], y_pimc[va]
    ia, ib, lab = kandidat_paare(meta_tr, y_tr)
    ia_va, ib_va, lab_va = kandidat_paare(meta_va, y_va)
    print(f"Kandidaten-Paare: Training {len(ia):,}, Pruefung {len(ia_va):,}")

    hidden = [int(h) for h in args.hidden.split(",") if h.strip()]
    model = MLP(x.shape[1], hidden).to(geraet)
    opt = torch.optim.AdamW(model.parameters(), lr=args.lr, weight_decay=1e-4)
    beste, beste_epoche, ohne, lauf = -1.0, 0, 0, []
    n = max(len(ia), 1)
    for epoche in range(1, args.epochs + 1):
        model.train()
        perm = torch.randperm(len(ia))
        summe = 0.0
        for i in range(0, len(ia), args.batch):
            idx = perm[i:i + args.batch]
            a = torch.from_numpy(ia[idx])
            b = torch.from_numpy(ib[idx])
            l = torch.from_numpy(lab[idx]).to(geraet)
            opt.zero_grad()
            sa = model(xtr[a].to(geraet))
            sb = model(xtr[b].to(geraet))
            loss = -F.logsigmoid((sa - sb) * l).mean()
            loss.backward()
            opt.step()
            summe += float(loss) * len(idx)
        model.eval()
        with torch.no_grad():
            sva = model(xva.to(geraet)).cpu().numpy()
        met = kandidat_kennzahlen(meta_va, y_va, sva)
        d = sva[ia_va] - sva[ib_va]
        paar = float(((d * lab_va) > 0).mean()) if len(lab_va) else 0.0
        lauf.append({"epoche": epoche, "verlust": summe / n,
                     "paar_genauigkeit": paar, **met})
        print(f"Epoche {epoche:3d}: Verlust {summe/n:.4f}, Paar-Genauigkeit {paar:.4f}, "
              f"Kandidaten-Treffer {met['kandidat_treffer']:.4f}, "
              f"Spearman {met['spearman']:.4f}")
        if paar > beste + 1e-6:
            beste = paar
            beste_epoche = epoche
            ohne = 0
            os.makedirs(os.path.dirname(args.out) or ".", exist_ok=True)
            torch.save({
                "state": model.state_dict(),
                "mean": mittel.tolist(),
                "std": streuung.tolist(),
                "hidden": hidden,
                "features": int(x.shape[1]),
                "ziel": "pimc",
            }, args.out + ".pt")
        else:
            ohne += 1
            if ohne >= args.geduld:
                print(f"Keine Verbesserung seit {ohne} Epochen, Ende.")
                break

    stand = torch.load(args.out + ".pt", map_location=geraet, weights_only=False)
    model.load_state_dict(stand["state"])
    model.eval()
    with torch.no_grad():
        ptr = model(xtr.to(geraet)).cpu().numpy()
        pva = model(xva.to(geraet)).cpu().numpy()
    ziel_mittel = float(y_tr.mean())
    if args.export_json:
        idx = np.where(va)[0][: max(0, args.probe)]
        probe_x = x[idx]
        if len(idx):
            px = torch.from_numpy(((probe_x - mittel) / streuung).astype(np.float32)).to(geraet)
            with torch.no_grad():
                probe_p = model(px).cpu().numpy()
        else:
            probe_p = np.zeros(0)
        exportiere_json(model, mittel, streuung, hidden, "pimc", ziel_mittel,
                        args.export_json, probe_x, probe_p)
    bericht = {
        "csv": args.csv,
        "geraet": str(geraet),
        "features": int(x.shape[1]),
        "hidden": hidden,
        "ziel": "pimc",
        "verlust": "kandidat",
        "ziel_mittel": ziel_mittel,
        "partien": nspiele,
        "pruefpartien": npruef,
        "zeilen_training": int(tr.sum()),
        "zeilen_pruefung": int(va.sum()),
        "beste_epoche": beste_epoche,
        "beste_pruef_metrik": float(beste),
        "training": kandidat_kennzahlen(meta_tr, y_tr, ptr),
        "pruefung": kandidat_kennzahlen(meta_va, y_va, pva),
        "verlauf": lauf,
    }
    with open(args.out + ".json", "w", encoding="utf-8") as f:
        json.dump(bericht, f, indent=2, ensure_ascii=False)
    print(json.dumps({k: bericht[k] for k in
                      ("ziel", "verlust", "beste_epoche", "beste_pruef_metrik", "pruefung")},
                     indent=2, ensure_ascii=False))
    print(f"Modell: {args.out}.pt, Bericht: {args.out}.json")


def main():
    ap = argparse.ArgumentParser(description="Value-Net auf Arena-Partien trainieren")
    ap.add_argument("--csv", required=True)
    ap.add_argument("--out", default="value-net")
    ap.add_argument(
        "--ziel", choices=("win", "vp", "rang", "pimc"), default="win",
        help="Ziel: Sieg (BCE), Siegpunkte (MSE), Rang (MSE, n+1-Rang) oder "
             "PIMC-Suchwert (MSE, Distillation)",
    )
    ap.add_argument("--verlust", choices=("punkt", "paar", "kandidat"), default="punkt",
                    help="punkt: Zielwert je Zeile; paar: paarweises Ranking "
                         "(Präferenz aus den End-Siegpunkten); kandidat: paarweises "
                         "Ranking der Kandidaten derselben PIMC-Entscheidung")
    ap.add_argument("--merkmale", type=int, default=0,
                    help="nur die ersten N Merkmale nutzen (0 = alle, 183 = ohne Strategieblock)")
    ap.add_argument("--epochs", type=int, default=30)
    ap.add_argument("--batch", type=int, default=2048)
    ap.add_argument("--lr", type=float, default=1e-3)
    ap.add_argument("--hidden", default="128,128")
    ap.add_argument("--val", type=float, default=0.2)
    ap.add_argument("--seed", type=int, default=7)
    ap.add_argument("--threads", type=int, default=24)
    ap.add_argument("--geduld", type=int, default=6, help="Epochen ohne bessere Prüf-Metrik")
    ap.add_argument("--export-json", default=None, help="Modell als JSON für Rust schreiben")
    ap.add_argument("--probe", type=int, default=8, help="Prüfzeilen im Modell-JSON")
    args = ap.parse_args()

    torch.manual_seed(args.seed)
    np.random.seed(args.seed)
    torch.set_num_threads(args.threads)
    geraet = torch.device("cuda" if torch.cuda.is_available() else "cpu")

    meta, x, nmeta = lade_csv(args.csv)
    if args.merkmale:
        if args.merkmale > x.shape[1]:
            raise SystemExit(f"--merkmale {args.merkmale}: CSV hat nur {x.shape[1]} Merkmale")
        x = x[:, :args.merkmale]
        print(f"Nutze {x.shape[1]} Merkmale")
    games = meta[:, 0].astype(np.int64)
    pids = meta[:, 1].astype(np.int64)
    turn = meta[:, 2].astype(np.int64)
    hat_win = nmeta == 5
    if hat_win:
        y_win = meta[:, 3].astype(np.float32)
        y_vp = meta[:, 4].astype(np.float32)
        y_pimc = None
    else:
        y_win = None
        y_vp = None
        y_pimc = meta[:, 5].astype(np.float32)
    tr, va, nspiele, npruef = aufteilung(games, args.val, args.seed)
    if not tr.any() or not va.any():
        raise SystemExit("zu wenige Partien für Training und Prüfung")
    if args.ziel == "pimc" and y_pimc is None:
        raise SystemExit("--ziel pimc braucht --export-pimc-Daten")
    if args.ziel != "pimc" and y_pimc is not None:
        raise SystemExit("PIMC-Daten brauchen --ziel pimc")
    if args.verlust == "paar" and not hat_win:
        raise SystemExit("--verlust paar braucht win/vp/rang-Daten")
    if args.verlust == "paar":
        zielname = "rang (paarweise)"
    elif args.verlust == "kandidat":
        zielname = "pimc (Kandidaten-Ranking)"
    else:
        zielname = args.ziel
    print(f"Ziel: {zielname}, Partien: {nspiele} (Prüfung {npruef}), "
          f"Zeilen: Training {tr.sum():,}, Prüfung {va.sum():,}")

    mittel = x[tr].mean(axis=0)
    streuung = x[tr].std(axis=0)
    streuung[streuung < 1e-6] = 1.0
    xtr = torch.from_numpy(((x[tr] - mittel) / streuung).astype(np.float32))
    xva = torch.from_numpy(((x[va] - mittel) / streuung).astype(np.float32))
    if args.verlust == "kandidat":
        if y_pimc is None:
            raise SystemExit("--verlust kandidat braucht --export-pimc-Daten")
        trainiere_kandidat(args, meta, x, tr, va, y_pimc, nspiele, npruef,
                           mittel, streuung, xtr, xva, geraet)
        return
    if args.verlust == "paar":
        trainiere_paar(args, games, pids, turn, y_vp, x, tr, va, nspiele, npruef,
                       mittel, streuung, xtr, xva, geraet)
        return
    if args.ziel == "pimc":
        zielwerte = y_pimc
    elif args.ziel == "vp":
        zielwerte = y_vp
    elif args.ziel == "rang":
        zielwerte = rang_ziel(games, pids, y_vp).astype(np.float32)
    else:
        zielwerte = y_win
    ytr = torch.from_numpy(zielwerte[tr])
    yva = zielwerte[va]
    ziel_mittel = float(zielwerte[tr].mean())
    ywin_va = y_win[va] if hat_win else None
    games_va = games[va]
    turn_va = turn[va]

    hidden = [int(h) for h in args.hidden.split(",") if h.strip()]
    model = MLP(x.shape[1], hidden).to(geraet)
    opt = torch.optim.AdamW(model.parameters(), lr=args.lr, weight_decay=1e-4)
    verlust = nn.BCEWithLogitsLoss() if args.ziel == "win" else nn.MSELoss()

    # win/rang: höher ist besser; vp: MAE, niedriger ist besser.
    hoch_besser = args.ziel != "vp"
    beste = -np.inf if hoch_besser else np.inf
    beste_epoche = 0
    ohne = 0
    lauf = []
    n = len(xtr)
    for epoche in range(1, args.epochs + 1):
        model.train()
        perm = torch.randperm(n)
        summe = 0.0
        for i in range(0, n, args.batch):
            idx = perm[i:i + args.batch]
            xb = xtr[idx].to(geraet)
            yb = ytr[idx].to(geraet)
            opt.zero_grad()
            loss = verlust(model(xb), yb)
            loss.backward()
            opt.step()
            summe += float(loss) * len(idx)
        model.eval()
        with torch.no_grad():
            roh = model(xva.to(geraet)).cpu().numpy()
        pva = 1.0 / (1.0 + np.exp(-roh)) if args.ziel == "win" else roh
        win_auc = auc_roc(ywin_va, roh) if ywin_va is not None else None
        eintrag = {"epoche": epoche, "verlust": summe / n}
        if win_auc is not None:
            eintrag["win_auc"] = float(win_auc)
        if args.ziel == "win":
            metrik = auc_roc(yva, pva)
            eintrag.update({"auc": float(metrik), "brier": float(((pva - yva) ** 2).mean())})
            meldung = f"Prüf-AUC {metrik:.4f}, Brier {eintrag['brier']:.4f}"
        elif args.ziel == "vp":
            metrik = float(np.abs(pva - yva).mean())
            eintrag.update({"mae": metrik, "spearman": spearman(yva, pva)})
            meldung = f"Prüf-MAE {metrik:.4f}, Spearman {eintrag['spearman']:.4f}"
        elif args.ziel == "rang":
            metrik = spearman(yva, pva)
            eintrag.update({
                "mae": float(np.abs(pva - yva).mean()),
                "spearman": metrik,
                "rang_treffer": rang_treffer(games_va, yva, pva),
            })
            meldung = (f"Prüf-Spearman {metrik:.4f}, Rang-Treffer {eintrag['rang_treffer']:.3f}, "
                       f"MAE {eintrag['mae']:.4f}")
        else:
            metrik = spearman(yva, pva)
            eintrag.update({"mae": float(np.abs(pva - yva).mean()), "spearman": metrik})
            meldung = f"Prüf-MAE {eintrag['mae']:.4f}, Spearman {metrik:.4f}"
        eintrag["metrik"] = float(metrik)
        lauf.append(eintrag)
        win_text = f", Win-AUC {win_auc:.4f}" if win_auc is not None else ""
        print(f"Epoche {epoche:3d}: Verlust {summe/n:.4f}, {meldung}{win_text}")
        besser = metrik > beste + 1e-5 if hoch_besser else metrik < beste - 1e-6
        if besser:
            beste = metrik
            beste_epoche = epoche
            ohne = 0
            os.makedirs(os.path.dirname(args.out) or ".", exist_ok=True)
            torch.save({
                "state": model.state_dict(),
                "mean": mittel.tolist(),
                "std": streuung.tolist(),
                "hidden": hidden,
                "features": int(x.shape[1]),
                "ziel": args.ziel,
                "ziel_mittel": ziel_mittel,
            }, args.out + ".pt")
        else:
            ohne += 1
            if ohne >= args.geduld:
                print(f"Keine Verbesserung seit {ohne} Epochen, Ende.")
                break

    # Bestes Modell laden und auf beiden Seiten auswerten.
    stand = torch.load(args.out + ".pt", map_location=geraet, weights_only=False)
    model.load_state_dict(stand["state"])
    model.eval()
    with torch.no_grad():
        roh_tr = model(xtr.to(geraet)).cpu().numpy()
        roh_va = model(xva.to(geraet)).cpu().numpy()
    if args.ziel == "win":
        ptr = 1.0 / (1.0 + np.exp(-roh_tr))
        pva = 1.0 / (1.0 + np.exp(-roh_va))
    else:
        ptr = roh_tr
        pva = roh_va
    if args.export_json:
        idx = np.where(va)[0][: max(0, args.probe)]
        probe_x = x[idx]
        if len(idx):
            px = torch.from_numpy(((probe_x - mittel) / streuung).astype(np.float32)).to(geraet)
            with torch.no_grad():
                probe_roh = model(px).cpu().numpy()
            probe_p = 1.0 / (1.0 + np.exp(-probe_roh)) if args.ziel == "win" else probe_roh
        else:
            probe_p = np.zeros(0)
        exportiere_json(model, mittel, streuung, hidden, args.ziel, ziel_mittel,
                        args.export_json, probe_x, probe_p)
    bericht = {
        "csv": args.csv,
        "geraet": str(geraet),
        "features": int(x.shape[1]),
        "hidden": hidden,
        "ziel": args.ziel,
        "ziel_mittel": ziel_mittel,
        "partien": nspiele,
        "pruefpartien": npruef,
        "zeilen_training": int(tr.sum()),
        "zeilen_pruefung": int(va.sum()),
        "beste_epoche": beste_epoche,
        "beste_pruef_metrik": float(beste),
        "training": kennzahlen_ziel(args.ziel, games[tr], zielwerte[tr], ptr,
                                    y_win[tr] if hat_win else None),
        "pruefung": kennzahlen_ziel(args.ziel, games_va, yva, pva, ywin_va),
        "pruefung_phasen": phasen_kennzahlen(args.ziel, turn_va, yva, pva, ywin_va),
        "verlauf": lauf,
    }
    if args.ziel == "win":
        bericht["beste_pruef_auc"] = float(beste)
    with open(args.out + ".json", "w", encoding="utf-8") as f:
        json.dump(bericht, f, indent=2, ensure_ascii=False)
    print(json.dumps({k: bericht[k] for k in ("ziel", "beste_epoche", "beste_pruef_metrik", "pruefung")},
                     indent=2, ensure_ascii=False))
    print(f"Modell: {args.out}.pt, Bericht: {args.out}.json")


if __name__ == "__main__":
    main()
