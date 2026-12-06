#!/usr/bin/env python3
"""Value-Net auf Arena-Partien.

Die Arena schreibt mit `--export DATEI` je Zug des aktiven Spielers eine Zeile:
`game,pid,turn,y_win,y_vp,f0,...`. `game` ist der Seed der Partie; die Aufteilung
in Training und Prüfung erfolgt deshalb **nach Partie**, damit Zeilen derselben
Partie nicht auf beiden Seiten landen.

Aufruf (auf dem Threadripper mit der PyTorch-Umgebung):
  /tmp/venv-bot/bin/python scripts/value_net.py --csv value.csv --out value-net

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
    daten = np.loadtxt(pfad, delimiter=",", skiprows=1, dtype=np.float64)
    if daten.ndim == 1:
        daten = daten.reshape(1, -1)
    meta = daten[:, :5]
    x = daten[:, 5:]
    print(f"{len(daten):,} Zeilen, {x.shape[1]} Merkmale, geladen in {time.time()-t0:.1f} s")
    return meta, x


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


def exportiere_json(model, mittel, streuung, hidden, pfad, probe_x, probe_p):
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
        "mean": [float(x) for x in mittel],
        "std": [float(x) for x in streuung],
        "layers": layers,
        "probe": {
            "rows": [[float(x) for x in row] for row in probe_x],
            "p": [float(x) for x in probe_p],
        },
    }
    with open(pfad, "w", encoding="utf-8") as f:
        json.dump(daten, f, ensure_ascii=False)
    print(f"Rust-Modell: {pfad} ({len(layers)} Schichten, {len(probe_x)} Prüfzeilen)")


def main():
    ap = argparse.ArgumentParser(description="Value-Net auf Arena-Partien trainieren")
    ap.add_argument("--csv", required=True)
    ap.add_argument("--out", default="value-net")
    ap.add_argument("--epochs", type=int, default=30)
    ap.add_argument("--batch", type=int, default=2048)
    ap.add_argument("--lr", type=float, default=1e-3)
    ap.add_argument("--hidden", default="128,128")
    ap.add_argument("--val", type=float, default=0.2)
    ap.add_argument("--seed", type=int, default=7)
    ap.add_argument("--threads", type=int, default=24)
    ap.add_argument("--geduld", type=int, default=6, help="Epochen ohne bessere Prüf-AUC")
    ap.add_argument("--export-json", default=None, help="Modell als JSON für Rust schreiben")
    ap.add_argument("--probe", type=int, default=8, help="Prüfzeilen im Modell-JSON")
    args = ap.parse_args()

    torch.manual_seed(args.seed)
    np.random.seed(args.seed)
    torch.set_num_threads(args.threads)
    geraet = torch.device("cuda" if torch.cuda.is_available() else "cpu")

    meta, x = lade_csv(args.csv)
    games = meta[:, 0].astype(np.int64)
    y = meta[:, 3].astype(np.float32)
    y_vp = meta[:, 4].astype(np.float32)
    tr, va, nspiele, npruef = aufteilung(games, args.val, args.seed)
    if not tr.any() or not va.any():
        raise SystemExit("zu wenige Partien für Training und Prüfung")
    print(f"Partien: {nspiele} (Prüfung {npruef}), Zeilen: Training {tr.sum():,}, Prüfung {va.sum():,}")

    mittel = x[tr].mean(axis=0)
    streuung = x[tr].std(axis=0)
    streuung[streuung < 1e-6] = 1.0
    xtr = torch.from_numpy(((x[tr] - mittel) / streuung).astype(np.float32))
    xva = torch.from_numpy(((x[va] - mittel) / streuung).astype(np.float32))
    ytr = torch.from_numpy(y[tr])
    yva = y[va]

    hidden = [int(h) for h in args.hidden.split(",") if h.strip()]
    model = MLP(x.shape[1], hidden).to(geraet)
    opt = torch.optim.AdamW(model.parameters(), lr=args.lr, weight_decay=1e-4)
    verlust = nn.BCEWithLogitsLoss()

    beste = -1.0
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
            pva = torch.sigmoid(model(xva.to(geraet))).cpu().numpy()
        auc = auc_roc(yva, pva)
        brier = float(((pva - yva) ** 2).mean())
        lauf.append({"epoche": epoche, "verlust": summe / n, "auc": float(auc), "brier": brier})
        print(f"Epoche {epoche:3d}: Verlust {summe/n:.4f}, Prüf-AUC {auc:.4f}, Brier {brier:.4f}")
        if auc > beste + 1e-5:
            beste = auc
            beste_epoche = epoche
            ohne = 0
            os.makedirs(os.path.dirname(args.out) or ".", exist_ok=True)
            torch.save({
                "state": model.state_dict(),
                "mean": mittel.tolist(),
                "std": streuung.tolist(),
                "hidden": hidden,
                "features": int(x.shape[1]),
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
        ptr = torch.sigmoid(model(xtr.to(geraet))).cpu().numpy()
        pva = torch.sigmoid(model(xva.to(geraet))).cpu().numpy()
    if args.export_json:
        idx = np.where(va)[0][: max(0, args.probe)]
        probe_x = x[idx]
        if len(idx):
            px = torch.from_numpy(((probe_x - mittel) / streuung).astype(np.float32)).to(geraet)
            with torch.no_grad():
                probe_p = torch.sigmoid(model(px)).cpu().numpy()
        else:
            probe_p = np.zeros(0)
        exportiere_json(model, mittel, streuung, hidden, args.export_json, probe_x, probe_p)
    bericht = {
        "csv": args.csv,
        "geraet": str(geraet),
        "features": int(x.shape[1]),
        "hidden": hidden,
        "partien": nspiele,
        "pruefpartien": npruef,
        "zeilen_training": int(tr.sum()),
        "zeilen_pruefung": int(va.sum()),
        "beste_epoche": beste_epoche,
        "beste_pruef_auc": beste,
        "training": kennzahlen(y[tr], ptr),
        "pruefung": kennzahlen(yva, pva),
        "verlauf": lauf,
    }
    with open(args.out + ".json", "w", encoding="utf-8") as f:
        json.dump(bericht, f, indent=2, ensure_ascii=False)
    print(json.dumps({k: bericht[k] for k in ("beste_epoche", "beste_pruef_auc", "pruefung")},
                     indent=2, ensure_ascii=False))
    print(f"Modell: {args.out}.pt, Bericht: {args.out}.json")


if __name__ == "__main__":
    main()
