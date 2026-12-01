// person.js – Spielerpass: anlegen, eingeben, Partien wiederfinden.
// Der Pass bleibt auf dem Gerät; an den Server geht nur HMAC(pass, serverId).
// Kontext von app.js: { post, toast, esc, token(), joined() }
(function (root) {
  'use strict';
  const KEY = 'handelsinseln.pass';
  const AKTIV = 'handelsinseln.passAktiv';
  let C = null, serverId = null, serverP = null, box = null;

  function init(ctx) {
    C = ctx;
    // Der Pass liegt im Hintergrund bereit; sichtbar wird er erst mit dem ersten Spiel.
    ensurePass();
    syncLabel();
    ensureServer();
  }

  function ensurePass() {
    if (!getPass() && root.Woerter) setPass(root.Woerter.pass());
    return getPass();
  }

  // Ist Name, Avatar und Farbe schon mit dem Pass verdrahtet?
  function aktiv() {
    try { return localStorage.getItem(AKTIV) === '1'; } catch (e) { return false; }
  }
  // Beim Beitritt: Pass sicherstellen und die sichtbare Identität an ihn binden.
  function binden() {
    ensurePass();
    try { localStorage.setItem(AKTIV, '1'); } catch (e) { /* egal */ }
    syncLabel();
    refreshLogin();
  }
  function loesen() {
    try { localStorage.removeItem(AKTIV); } catch (e) { /* egal */ }
    syncLabel();
    refreshLogin();
  }
  function refreshLogin() {
    const l = document.getElementById('login');
    if (l && !l.hidden && root.Lobby && root.Lobby.loginShown) root.Lobby.loginShown();
  }

  function ensureServer() {
    if (serverId) return Promise.resolve(serverId);
    if (!serverP) {
      serverP = fetch('/api/config').then((r) => r.json())
        .then((c) => { serverId = c && c.serverId ? c.serverId : null; return serverId; })
        .catch(() => null);
    }
    return serverP;
  }

  function getPass() {
    try { return localStorage.getItem(KEY) || ''; } catch (e) { return ''; }
  }
  function setPass(p) {
    try { if (p) localStorage.setItem(KEY, p); else localStorage.removeItem(KEY); } catch (e) { /* egal */ }
    syncLabel();
  }

  // Beschriftung auf der Anmeldung: vor dem ersten Spiel nur der Pass-Eingang.
  function label() {
    return aktiv() ? 'Meine Partien' : 'Ich habe einen Spielerpass';
  }
  function syncLabel() {
    const b = document.getElementById('myGamesBtn');
    if (b) b.textContent = label();
  }
  function normalize(p) {
    return String(p || '').toLowerCase().replace(/[^a-z]+/g, ' ').trim();
  }

  // Personen-ID: HMAC-SHA256(pass, serverId), lokal berechnet. Der Pass verlässt das Gerät nie.
  async function personId(pass) {
    const sid = await ensureServer();
    if (!sid || !root.crypto || !root.crypto.subtle) return null;
    const enc = new TextEncoder();
    const key = await root.crypto.subtle.importKey('raw', enc.encode(pass), { name: 'HMAC', hash: 'SHA-256' }, false, ['sign']);
    const sig = await root.crypto.subtle.sign('HMAC', key, enc.encode(sid));
    return Array.from(new Uint8Array(sig), (b) => b.toString(16).padStart(2, '0')).join('');
  }

  // Name, Lieblingsfarbe und Avatar aus diesem Browser; der Server hält sie am Pass (Verwaltung).
  const lies = (k) => { try { return localStorage.getItem('handelsinseln.' + k) || ''; } catch (e) { return ''; } };
  const profil = () => ({ name: lies('name'), color: lies('color'), avatar: lies('avatar') });

  // Die laufende Partie mit dem Pass verknüpfen (damit „Meine Partien“ sie findet).
  async function link() {
    const pass = ensurePass();
    if (!pass || !C.token()) return;
    const id = await personId(pass);
    if (!id) return;
    const r = await C.post('/api/person/link', { token: C.token(), personId: id, profil: profil() });
    if (r && r.error) console.warn('Spielerpass nicht verknüpft:', r.error);
  }

  // ---------------------------------------------------------------- Fenster
  // Ein Fenster zur Zeit. Escape und Klick daneben schließen; der Fokus bleibt im Fenster und kehrt danach
  // zum auslösenden Element zurück (auch über mehrere Ansichten hinweg).
  let back = null;
  function open(html, cls, label) {
    const prev = box ? back : document.activeElement;
    close(true);
    back = prev;
    box = document.createElement('div');
    box.className = 'passback';
    box.innerHTML = '<div class="passbox ' + (cls || '') + '" role="dialog" aria-modal="true" aria-label="' + C.esc(label || 'Spielerpass') + '">' + html + '</div>';
    document.body.appendChild(box);
    box.addEventListener('click', (e) => { if (e.target === box) close(); });
    document.addEventListener('keydown', onKey, true);
    const b = box.querySelector('.passbox');
    const f = b.querySelector('[data-focus]') || b.querySelector('.ptab.on') || b.querySelector('button');
    if (f) f.focus({ preventScroll: true });
    return b;
  }
  function onKey(e) {
    if (!box) return;
    if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); close(); return; }
    if (e.key !== 'Tab') return;
    const fs = [...box.querySelectorAll('button, a[href], input')].filter((x) => !x.disabled && x.offsetParent !== null);
    if (!fs.length) return;
    const i = fs.indexOf(document.activeElement);
    if (e.shiftKey ? i <= 0 : i === fs.length - 1) { e.preventDefault(); fs[e.shiftKey ? fs.length - 1 : 0].focus(); }
  }
  function close(keep) {
    if (!box) return;
    box.remove(); box = null;
    document.removeEventListener('keydown', onKey, true);
    if (keep === true) return;
    if (back && back.isConnected) back.focus({ preventScroll: true });
    back = null;
  }

  const X = '<button type="button" class="pclose" data-p="close" aria-label="Schließen" title="Schließen">✕</button>';
  const kopfzeile = (titel) => '<header class="phead"><h2>' + titel + '</h2>' + X + '</header>';
  const woerter = (p, cls) => '<div class="passwords' + (cls ? ' ' + cls : '') + '">' + p.split(' ').map((w) => '<span class="pw">' + C.esc(w) + '</span>').join(' ') + '</div>';
  const ersetzt = () => (getPass() && aktiv()
    ? '<p class="phint">Dein bisheriger Pass wird auf diesem Gerät ersetzt. Notiere ihn vorher, wenn du ihn noch brauchst.</p>' : '');

  function dialog() {
    const pass = getPass();
    if (!pass) { return choose(); }
    const b = open(
      kopf() + tabs('pass') +
      '<section class="psec"><h3 class="pq">Deine vier Wörter</h3>' + woerter(pass) +
      '<p class="pnote">Mit diesen Wörtern findest du deine Partien auf jedem Gerät wieder. Behandle sie wie ein Passwort – wer sie kennt, sieht deine Partien.</p>' +
      '<p class="phint">Notiere sie dir, bevor du eine Partie pausierst: Verliert der Browser seine Daten, kommt sonst niemand mehr an die Partie.</p>' +
      '<p class="pnote small">Ein Spielerpass samt seinen Partien wird nach 30 Tagen ohne Zugriff gelöscht.</p></section>' +
      '<section class="psec"><h3 class="pq">Anderer Pass</h3><div class="pact">' +
      '<button type="button" class="btn ghostb" data-p="in">Vorhandenen Pass eingeben</button>' +
      '<button type="button" class="btn ghostb" data-p="new">Neuen Pass anlegen</button></div></section>' +
      '<footer class="pfoot"><button type="button" class="pdanger" data-p="clear">Pass von diesem Gerät entfernen …</button></footer>',
      '', 'Mein Spielerpass'
    );
    adminLink(b);
    b.addEventListener('click', (e) => {
      const x = e.target.closest('[data-p]'); if (!x) return;
      const what = x.dataset.p;
      if (what === 'list') list();
      else if (what === 'pass') { /* schon offen */ }
      else if (what === 'new') anew();
      else if (what === 'in') enter();
      else if (what === 'clear') entfernen();
      else close();
    });
  }

  // Entfernen ist der einzige Schritt, nach dem die Partien ohne die Wörter verloren sind: erst bestätigen.
  function entfernen() {
    const b = open(
      kopfzeile('Pass entfernen?') +
      '<p class="pnote">Ohne diese vier Wörter kommst du danach nicht mehr an deine Partien – auch nicht an pausierte. Hast du sie notiert?</p>' +
      woerter(getPass()) +
      '<div class="pact end"><button type="button" class="btn ghostb" data-p="back" data-focus>Abbrechen</button>' +
      '<button type="button" class="btn red" data-p="clearok">Entfernen</button></div>',
      'warnbox', 'Spielerpass entfernen'
    );
    b.addEventListener('click', (e) => {
      const x = e.target.closest('[data-p]'); if (!x) return;
      if (x.dataset.p === 'clearok') {
        setPass(''); loesen(); istAdmin = null; close();
        C.toast('Spielerpass von diesem Gerät entfernt.', 'ok');
      } else if (x.dataset.p === 'back') dialog();
      else close();
    });
  }

  function choose() {
    const b = open(
      kopfzeile('Spielerpass') +
      '<p class="pnote">Mit einem Spielerpass findest du deine Partien wieder – auch nach dem Löschen der Browserdaten oder auf einem anderen Gerät. Normalerweise legt der Browser ihn von selbst an. Nach 30 Tagen ohne Zugriff wird er samt seinen Partien gelöscht.</p>' +
      '<div class="pact"><button type="button" class="btn ghostb" data-p="in">Vorhandenen eingeben</button>' +
      '<button type="button" class="btn gold" data-p="new" data-focus>Neuen Pass anlegen</button></div>',
      '', 'Spielerpass'
    );
    b.addEventListener('click', (e) => {
      const x = e.target.closest('[data-p]'); if (!x) return;
      if (x.dataset.p === 'new') anew();
      else if (x.dataset.p === 'in') enter();
      else close();
    });
  }

  function anew() {
    const p = root.Woerter.pass();
    const zurueck = aktiv() ? dialog : close;
    const b = open(
      kopfzeile('Dein neuer Spielerpass') + woerter(p, 'big') +
      '<p class="pnote">Notiere dir diese vier Wörter jetzt. Sie werden nicht wieder angezeigt. Wer sie kennt, sieht deine Partien. Nach 30 Tagen ohne Zugriff wird der Pass samt seinen Partien gelöscht.</p>' +
      ersetzt() +
      '<div class="pact end"><button type="button" class="btn ghostb" data-p="no">Abbrechen</button>' +
      '<button type="button" class="btn gold" data-p="ok" data-focus>Ich habe sie notiert</button></div>',
      '', 'Neuer Spielerpass'
    );
    b.addEventListener('click', (e) => {
      const x = e.target.closest('[data-p]'); if (!x) return;
      if (x.dataset.p === 'ok') {
        setPass(p); istAdmin = null; binden(); close(); link();
        C.toast('Spielerpass angelegt.', 'ok');
      } else if (x.dataset.p === 'no') zurueck();
      else close();
    });
  }

  function enter() {
    const zurueck = aktiv() ? dialog : close;
    const b = open(
      kopfzeile('Spielerpass eingeben') +
      '<label class="pfield"><span class="pnote">Gib die vier Wörter ein, getrennt durch Leerzeichen.</span>' +
      '<input class="passin" type="text" maxlength="80" autocomplete="off" autocapitalize="none" spellcheck="false" placeholder="wort wort wort wort" data-focus></label>' +
      ersetzt() +
      '<div class="pact end"><button type="button" class="btn ghostb" data-p="no">Abbrechen</button>' +
      '<button type="button" class="btn gold" data-p="ok">Weiter</button></div>',
      '', 'Spielerpass eingeben'
    );
    const inp = b.querySelector('.passin');
    const go = async () => {
      const p = normalize(inp.value);
      if (p.split(' ').length !== 4) { C.toast('Bitte alle vier Wörter eingeben.', 'warn'); inp.focus(); return; }
      setPass(p); istAdmin = null; binden(); close(); await link(); list();
    };
    b.addEventListener('click', (e) => {
      const x = e.target.closest('[data-p]'); if (!x) return;
      if (x.dataset.p === 'ok') go();
      else if (x.dataset.p === 'no') zurueck();
      else close();
    });
    inp.addEventListener('keydown', (e) => { if (e.key === 'Enter') { e.preventDefault(); go(); } });
  }

  // Laufende Partien des Passes für die Startseite – ohne Dialog, ohne Fehlermeldung.
  async function laufende() {
    if (!aktiv()) return [];
    const pass = getPass();
    if (!pass) return [];
    const id = await personId(pass);
    if (!id) return [];
    const r = await C.post('/api/person', { personId: id, profil: profil() });
    if (!r || r.error) return [];
    return (r.partien || []).filter((p) => p.running);
  }

  // Partie wieder betreten: vorhandenen Sitzungstoken nehmen oder den Platz über den Pass zurückholen.
  async function fortsetzen(p) {
    if (!p) return { error: 'Keine Partie gewählt.' };
    if (!p.paused && p.token) return { token: p.token, game: p.game };
    const pass = getPass();
    if (!pass) return { error: 'Kein Spielerpass vorhanden.' };
    const id = await personId(pass);
    if (!id) return { error: 'Der Spielerpass braucht HTTPS oder localhost.' };
    const r = await C.post('/api/person/resume', { personId: id, game: p.game, profil: profil() });
    if (r && r.error) return r;
    return { token: r.token, game: r.game };
  }

  // Kopf von „Meine Partien“/„Mein Spielerpass“: Avatar mit Farbring, Name und Farbe aus diesem Browser.
  function kopf() {
    const { avatar: av, color: col } = profil(), name = lies('name') || 'Spieler';
    const hex = (root.Art && root.Art.COLORS[col]) || '#8a93a6';
    const colName = (root.Art && root.Art.COLOR_NAMES[col]) || '';
    const avName = ((root.Avatars && root.Avatars.HUMAN.find((a) => a.id === av)) || {}).name || '';
    return '<header class="phead"><div class="passid"><span class="pidav" style="--pc:' + hex + '">' +
      (av ? '<img src="img/av/' + encodeURIComponent(av) + '.webp" alt="' + C.esc(avName) + '" draggable="false">' : '') +
      '</span><span class="pidtx"><b>' + C.esc(name) + '</b><small>' + (aktiv() ? 'Spielerpass aktiv' : 'Spielerpass') +
      (colName ? ' · ' + C.esc(colName) : '') +
      '<span class="padmin"' + (istAdmin ? '' : ' hidden') + '> · <a href="/verwaltung.html">Verwaltung</a></span></small></span></div>' +
      X + '</header>';
  }
  function tabs(active) {
    return '<div class="ptabs" role="tablist">' +
      '<button type="button" role="tab" aria-selected="' + (active === 'list') + '" class="ptab' + (active === 'list' ? ' on' : '') + '" data-p="list">Meine Partien</button>' +
      '<button type="button" role="tab" aria-selected="' + (active === 'pass') + '" class="ptab' + (active === 'pass' ? ' on' : '') + '" data-p="pass">Mein Spielerpass</button>' +
      '</div>';
  }

  // Eintrag „Verwaltung“ nur für freigeschaltete Pässe (/api/person meldet admin). Einmal je Pass nachfragen.
  let istAdmin = null;
  async function adminLink(b) {
    if (istAdmin === null) {
      const pass = getPass();
      const id = pass && await personId(pass);
      if (!id) return;
      const r = await C.post('/api/person', { personId: id, profil: profil() });
      if (!r || r.error || getPass() !== pass) return;
      istAdmin = r.admin === true;
    }
    const a = b.querySelector('.padmin');
    if (a) a.hidden = !istAdmin;
  }

  // Platz in einer beendeten Partie (gleiche Punkte teilen sich den Platz).
  function platz(p) {
    const P = p.players || [], me = P.find((q) => q.you);
    if (!me) return null;
    return 1 + P.filter((q) => (q.vp || 0) > (me.vp || 0)).length;
  }

  async function list() {
    // Vor dem ersten Spiel gibt es keine Partienliste, nur den Pass-Eingang.
    if (!aktiv()) return enter();
    const pass = getPass();
    if (!pass) return choose();
    const id = await personId(pass);
    if (!id) { C.toast('Der Spielerpass braucht HTTPS oder localhost.', 'err'); return; }
    const r = await C.post('/api/person', { personId: id, profil: profil() });
    if (r.error) { C.toast(r.error, 'err'); return; }
    istAdmin = r.admin === true;
    const P = r.partien || [];
    const offen = [], fertig = [];
    P.forEach((p, i) => (p.running ? offen : fertig).push([p, i]));
    const PHASE = { lobby: 'Lobby', setup: 'Aufbau', main: 'Läuft' };
    // Offene Partien: Status, Mitspieler und eine deutliche Fortsetzen-Aktion.
    const offenHTML = offen.map(([p, i]) => {
      const others = (p.players || []).filter((q) => !q.you).map((q) => q.name).join(', ');
      // Dieselbe Sitzung (gleicher Token) braucht keinen Fortsetzen-Knopf.
      const hier = !p.paused && !!p.token && p.token === C.token();
      const tag = hier ? '<span class="ptag here">Du spielst gerade</span>'
        : p.paused ? '<span class="ptag paused">Pausiert</span>' : '<span class="ptag run">' + (PHASE[p.phase] || 'Läuft') + '</span>';
      return '<div class="prow open' + (p.paused ? ' paused' : '') + '"><span class="pmain">' + tag +
        '<b>' + C.esc(others ? 'Mit ' + others : 'Ohne Mitspieler') + '</b><span class="psub">als ' + C.esc(p.name) + '</span></span>' +
        (hier ? '' : '<button type="button" class="btn gold small" data-i="' + i + '">Fortsetzen</button>') + '</div>';
    }).join('');
    // Beendete Partien: kompakt mit Datum, Ergebnis und Platz; ein Klick öffnet den Rückblick.
    const fertigHTML = fertig.map(([p, i]) => {
      const d = p.endedAt ? new Date(p.endedAt) : null;
      const others = (p.players || []).filter((q) => !q.you).map((q) => q.name).join(', ');
      const pl = platz(p), n = (p.players || []).length;
      const sieg = p.result === 'sieg' && p.winner && p.winner === p.name;
      const ergebnis = p.result !== 'sieg' ? 'Ohne Sieger' : sieg ? 'Sieg' : pl ? pl + '. Platz' + (n ? ' von ' + n : '') : 'Beendet';
      const sub = [others ? 'mit ' + others : '', p.result === 'sieg' && !sieg && p.winner ? 'Sieger: ' + p.winner : ''].filter(Boolean).join(' · ');
      return '<button type="button" class="prow end" data-i="' + i + '" title="Endstand, Punkteverlauf und Regeln ansehen">' +
        '<span class="pdate">' + (d ? '<b>' + d.toLocaleDateString('de-DE', { day: '2-digit', month: '2-digit' }) + '</b><small>' + d.getFullYear() + '</small>' : '<b>–</b>') + '</span>' +
        '<span class="pmain"><b class="' + (sieg ? 'win' : '') + '">' + C.esc(ergebnis) + (p.vp != null ? '<span class="pvp"> · ' + p.vp + ' Punkte</span>' : '') + '</b>' +
        (sub ? '<span class="psub">' + C.esc(sub) + '</span>' : '') + '</span><span class="pchev" aria-hidden="true">›</span></button>';
    }).join('');
    const gruppe = (titel, n, html) => '<section class="pgroup"><h3 class="pq">' + titel + ' <small>' + n + '</small></h3>' + html + '</section>';
    const b = open(
      kopf() + tabs('list') +
      (P.length ? '<div class="plist">' + (offen.length ? gruppe('Offene Partien', offen.length, offenHTML) : '') +
        (fertig.length ? gruppe('Beendet', fertig.length, fertigHTML) : '') + '</div>'
        : '<p class="pempty">Keine Partien gefunden. Laufende Partien erscheinen hier, sobald dieses Gerät mit dem Pass verknüpft ist.</p>'),
      '', 'Meine Partien'
    );
    b.addEventListener('click', async (e) => {
      const c = e.target.closest('[data-p]');
      if (c) {
        if (c.dataset.p === 'pass') dialog();
        else if (c.dataset.p !== 'list') close();
        return;
      }
      const x = e.target.closest('[data-i]'); if (!x) return;
      const p = P[Number(x.dataset.i)];
      if (!p) return;
      if (!p.running) { detail(p); return; }
      const res = await fortsetzen(p);
      if (res.error) { C.toast(res.error, 'err'); return; }
      close(); C.joined(res);
    });
  }

  // Punkteverlauf der Partie als kleine Linien (history: je Eintrag die Punkte pro Platz).
  function curve(p) {
    const hist = (p.history || []).filter((h) => Array.isArray(h) || (h && Array.isArray(h.vp)));
    const P = p.players || [];
    if (hist.length < 2 || !P.length) return '';
    const COL = (root.Art && root.Art.COLORS) || {};
    const vpOf = (h, i) => (Array.isArray(h) ? h[i] : (h.vp || [])[i]) || 0;
    const W = 380, H = 170, ml = 26, mr = 96, mt = 12, mb = 24, pw = W - ml - mr, ph = H - mt - mb;
    const maxV = Math.max(1, (p.settings && p.settings.winPoints) || 0, ...hist.map((h) => Math.max(0, ...P.map((_, i) => vpOf(h, i)))));
    const step = maxV <= 10 ? 2 : maxV <= 20 ? 4 : 5, top = Math.ceil(maxV / step) * step;
    const x = (k) => ml + k / (hist.length - 1) * pw, y = (v) => mt + ph - v / top * ph;
    let g = '';
    for (let t = 0; t <= top; t += step) g += `<line class="grid" x1="${ml}" x2="${ml + pw}" y1="${y(t).toFixed(1)}" y2="${y(t).toFixed(1)}"/><text class="ax" x="${ml - 6}" y="${(y(t) + 4).toFixed(1)}" text-anchor="end">${t}</text>`;
    const xs = Math.max(1, Math.ceil(hist.length / 6));
    for (let k = 0; k < hist.length; k += xs) g += `<text class="ax" x="${x(k).toFixed(1)}" y="${mt + ph + 16}" text-anchor="middle">${k + 1}</text>`;
    g += `<text class="ax" x="${ml + pw / 2}" y="${H - 4}" text-anchor="middle">Runde</text>`;
    let lines = '';
    const labels = P.map((q, i) => {
      const col = COL[q.color] || '#ccc';
      const pts = hist.map((h, k) => `${x(k).toFixed(1)},${y(vpOf(h, i)).toFixed(1)}`);
      lines += `<g style="--c:${col}"><polyline class="vl" points="${pts.join(' ')}"/></g>`;
      const vp = vpOf(hist[hist.length - 1], i);
      return { y: y(vp), name: q.name, vp, col };
    }).sort((a, b) => a.y - b.y);
    for (let i = 1; i < labels.length; i++) if (labels[i].y - labels[i - 1].y < 13) labels[i].y = labels[i - 1].y + 13;
    const lab = labels.map((l) => `<text class="dl" x="${ml + pw + 9}" y="${(l.y + 4).toFixed(1)}" style="fill:${l.col}"><tspan>${C.esc(l.name.length > 9 ? l.name.slice(0, 8) + '…' : l.name)}</tspan> <tspan class="dv">${l.vp}</tspan></text>`).join('');
    return '<h4>Punkteverlauf</h4><svg class="chart" viewBox="0 0 ' + W + ' ' + H + '" role="img" aria-label="Siegpunkte pro Runde"><line class="axis" x1="' + ml + '" x2="' + (ml + pw) + '" y1="' + (mt + ph) + '" y2="' + (mt + ph) + '"/>' + g + lines + lab + '</svg>';
  }

  // Rückblick auf eine beendete Partie: Endstand, Punkteverlauf und die Regeln dieser Partie.
  function detail(p) {
    const P = (p.players || []).slice().sort((a, b) => (b.vp || 0) - (a.vp || 0));
    const COL = (root.Art && root.Art.COLORS) || {};
    const aborted = p.result !== 'sieg';
    const dt = p.endedAt ? new Date(p.endedAt).toLocaleDateString('de-DE') : '';
    const meta = [aborted ? 'Ohne Sieger' : 'Sieger: ' + (p.winner || '–'),
      p.minutes != null ? p.minutes + ' Min.' : '', p.rounds != null ? p.rounds + ' Runden' : ''].filter(Boolean).join(' · ');
    const rank = P.length ? '<ol class="rank">' + P.map((q, i) =>
      '<li class="' + (!aborted && q.name === p.winner ? 'first' : '') + '" style="--pc:' + (COL[q.color] || '#888') + '">' +
      '<span class="pos">' + (i + 1) + '.</span><span class="nm">' + C.esc(q.name) + (q.you ? ' <small>(du)</small>' : '') + '</span><b>' + (q.vp || 0) + ' ★</b></li>'
    ).join('') + '</ol>' : '';
    const regeln = root.Lobby && root.Lobby.deviationsHTML && p.settings
      ? '<div class="pregeln"><h4>Regeln dieser Partie</h4>' + root.Lobby.deviationsHTML(p.settings) + '</div>' : '';
    const b = open(
      kopfzeile('Partie' + (dt ? ' vom ' + dt : '')) +
      '<p class="pnote">' + C.esc(meta) + '</p>' + rank + curve(p) + regeln +
      '<div class="pact start"><button type="button" class="btn ghostb" data-p="back" data-focus>‹ Zurück zu meinen Partien</button></div>',
      'wide', 'Rückblick auf die Partie'
    );
    b.addEventListener('click', (e) => {
      const x = e.target.closest('[data-p]'); if (!x) return;
      if (x.dataset.p === 'back') list(); else close();
    });
  }

  root.Person = { init, dialog, list, link, personId, getPass, close, aktiv, binden, loesen, label, laufende, fortsetzen };
})(window);
