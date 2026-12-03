// lobby.js – Anmeldung mit Spieleliste, Lobby-Bildschirm und Spieleinstellungen.
// Kontext von app.js: {view(), act(), post(), toast(), esc(), Art, avatar(pid,size), colorOf(pid), setHTML(el,html), joined(j), mock}
(function (root) {
  'use strict';
  const { RES, TERRAINS: TER, CHIPS } = window.Rules;
  let C = null;
  const $ = (id) => document.getElementById(id);
  const VARIANTS = [
    { id: 'klassisch', name: 'Klassisch', desc: 'Eine große Hauptinsel, dazu kleine Inseln – dahinter wartet der Nebel.' },
    { id: 'nebel', name: 'Nebelinseln', desc: 'Eine kleine Startinsel in dichtem Nebel. Alles Weitere muss erst entdeckt werden.' },
    { id: 'inseln', name: 'Vier Heimatinseln', desc: 'Jeder Spieler startet auf einer eigenen Heimatinsel. Dazwischen liegen Meer und Nebel.' },
    { id: 'archipel', name: 'Archipel', desc: 'Viele kleine Inseln im Meer – jeder startet auf einer eigenen, überall wartet Gold und Nebel.' },
  ];
  const VNAME = Object.fromEntries(VARIANTS.map((x) => [x.id, x.name]));

  // ======================================================================================
  // Anmeldung: Name, Farbe, Spieleliste
  // ======================================================================================
  const L = { botsOpen: false, addLvl: {}, games: [], mine: new Map(), sel: null, color: null, avatar: null, timer: 0, notice: '', err: '' };
  const AVS = root.Avatars;
  const joinable = () => L.games.filter((g) => g.joinable !== false);
  const selGame = () => L.games.find((g) => g.id === L.sel) || null;
  const watchable = (g) => !!g && g.joinable === false && !!g.watchable; // läuft: nur zuschauen
  const watchSel = () => watchable(selGame());
  const resumeOf = (g) => (g && L.mine.get(g.id)) || null; // eigene laufende Partie (Spielerpass)
  const resumeSel = () => resumeOf(selGame());
  const selPlayers = () => (selGame() ? selGame().players || [] : []);
  const menschHatFarbe = (c) => selPlayers().some((p) => p.color === c && !p.bot);
  const gespeicherteFarbe = () => localStorage.getItem('handelsinseln.color') || '';
  const farbKollision = () => { const c = gespeicherteFarbe(); return !!c && menschHatFarbe(c); };
  const passAktiv = () => !!(root.Person && root.Person.aktiv && root.Person.aktiv());

  function normalizeSel() {
    const j = joinable();
    if (L.sel !== 'new' && !j.some((g) => g.id === L.sel) && !watchable(selGame())) L.sel = null;
    if (L.sel === 'new' && j.length) L.sel = null; // offene Spiele da: Auswahl wieder offen
    if (!j.length && !watchSel()) L.sel = 'new';
  }
  const takenAvatars = () => { const g = selGame(); return g ? (g.players || []).map((p) => p.avatar).filter(Boolean) : []; };
  const gespeicherterAvatar = () => localStorage.getItem('handelsinseln.avatar') || '';
  // Avatar: gemerkter oder zufälliger Vorschlag; ist er im gewählten Spiel schon vergeben, wird ein freier zufällig gewählt
  function pickAvatar() {
    const t = takenAvatars(), fest = passAktiv() ? gespeicherterAvatar() : '';
    if (fest && AVS.HUMAN_IDS.includes(fest) && !t.includes(fest)) { L.avatar = fest; return; }
    if (L.avatar && (t.includes(L.avatar) || !AVS.HUMAN_IDS.includes(L.avatar))) L.avatar = null;
    if (!L.avatar) { const free = AVS.HUMAN_IDS.filter((a) => !t.includes(a)); L.avatar = free[Math.floor(Math.random() * free.length)] || AVS.HUMAN_IDS[0]; }
  }
  function renderAvatars() {
    const fest = passAktiv() && !!gespeicherterAvatar(), cur = AVS.HUMAN.find((a) => a.id === L.avatar) || AVS.HUMAN[0];
    const lab = $('avLabel'); if (lab) lab.textContent = fest ? 'Dein Avatar (festgelegt)' : 'Dein Avatar';
    if (fest) {
      C.setHTML($('avatars'), `<button type="button" class="avsel" disabled title="Dein Avatar ist festgelegt."><img src="img/av/${cur.id}.webp" alt="" draggable="false"><span class="avn">${C.esc(cur.name)}</span></button>`);
      return;
    }
    const t = takenAvatars();
    const opt = (a) => { const tk = t.includes(a.id); return `<button type="button" class="avo${L.avatar === a.id ? ' on' : ''}${tk ? ' taken' : ''}" data-a="${a.id}" role="option" aria-selected="${L.avatar === a.id}" ${tk ? 'disabled' : ''} title="${tk ? 'In diesem Spiel vergeben' : C.esc(a.name)}"><img src="img/av/${a.id}.webp" alt="" draggable="false"><span>${C.esc(a.name)}</span></button>`; };
    const grp = (g) => `<div class="avg">${g}</div><div class="avgrid">${AVS.HUMAN.filter((a) => a.g === g).map(opt).join('')}</div>`;
    C.setHTML($('avatars'), `<button type="button" class="avsel" aria-haspopup="listbox" aria-expanded="${!!L.avOpen}"><img src="img/av/${cur.id}.webp" alt="" draggable="false"><span class="avn">${C.esc(cur.name)}</span><i class="chev" aria-hidden="true"></i></button>` +
      (L.avOpen ? `<div class="avpanel glass" role="listbox" aria-label="Avatar wählen">${grp('Menschen')}${grp('Tiere')}</div>` : ''));
  }
  // Feste Farbe gilt, solange kein anderer Mensch sie belegt; bei Kollision weicht zuerst ein Bot.
  function pickColor() {
    const saved = gespeicherteFarbe();
    if (!passAktiv()) {
      if (!L.color || menschHatFarbe(L.color)) {
        L.color = (saved && !menschHatFarbe(saved)) ? saved : (Object.keys(C.Art.COLORS).find((c) => !menschHatFarbe(c)) || null);
      }
      return;
    }
    if (saved && !menschHatFarbe(saved)) { L.color = saved; return; }
    if (!L.color || menschHatFarbe(L.color)) {
      L.color = Object.keys(C.Art.COLORS).find((c) => !menschHatFarbe(c)) || null;
    }
  }
  function renderSwatches() {
    const saved = gespeicherteFarbe(), aktiv = passAktiv(), kollision = aktiv && farbKollision(), fest = aktiv && !!saved && !kollision;
    const sel = L.color, lab = $('swLabel'), feld = $('colorFld');
    if (feld) feld.hidden = aktiv && !!saved && !kollision; // mit gebundenem Pass zeigt der Kopf die Farbe
    if (lab) lab.textContent = kollision ? 'Deine Farbe (vergeben – bitte wählen)' : 'Deine Farbe';
    C.setHTML($('swatches'), Object.entries(C.Art.COLORS).map(([c, hex]) => {
      const tk = menschHatFarbe(c), off = fest ? c !== sel : tk;
      return `<button type="button" class="sw${sel === c ? ' on' : ''}${tk ? ' taken' : ''}${fest && c !== sel ? ' fest' : ''}" data-c="${c}" role="radio" aria-checked="${sel === c}" ${off ? 'disabled' : ''} title="${C.Art.COLOR_NAMES[c]}${fest ? ' (festgelegt)' : tk ? ' (in diesem Spiel vergeben)' : ''}" style="--c:${hex};--c2:${C.Art.darken(hex, .35)}"><span>${tk ? '✕' : ''}</span></button>`;
    }).join(''));
    renderLoginId();
  }
  // Kopf der Anmeldung: fester Name und Avatar mit der aktuellen Farbe als Ring.
  function renderLoginId() {
    const name = localStorage.getItem('handelsinseln.name') || '';
    const av = gespeicherterAvatar();
    const fest = passAktiv() && !!(name && av);
    $('nameFld').hidden = fest;
    $('avatarFld').hidden = fest;
    $('loginId').hidden = !fest;
    $('loginIdNav').hidden = !fest;
    $('myGamesBtn').hidden = fest; // mit Kopf übernimmt die Leiste darunter
    lockIdentity();
    if (!fest) return;
    const col = L.color || gespeicherteFarbe();
    const hex = C.Art.COLORS[col] || '#8a93a6';
    const colName = C.Art.COLOR_NAMES[col] || '';
    const avName = (AVS.HUMAN.find((a) => a.id === av) || {}).name || '';
    $('loginId').style.setProperty('--pc', hex);
    C.setHTML($('loginIdAv'), `<img src="img/av/${encodeURIComponent(av)}.webp" alt="${C.esc(avName)}" draggable="false">`);
    $('loginIdName').textContent = name;
    C.setHTML($('loginIdSub'), '<a href="#" class="lid-pass">Spielerpass aktiv</a>' + (colName ? ' · ' + C.esc(colName) : ''));
  }
  function gameCard(g) {
    const n = (g.players || []).length, plan = Math.max(g.plannedPlayers || 0, n), max = g.maxPlayers || 6;
    const pn = (p) => C.esc(AVS.botDisplayName(p));
    const dots = (g.players || []).map((p) => `<i class="gd" style="--c:${C.Art.COLORS[p.color] || '#888'}" title="${pn(p)}"></i>`).join('') +
      Array.from({ length: Math.max(0, plan - n) }, () => '<i class="gd empty" title="freier Platz"></i>').join('');
    const names = (g.players || []).map(pn).join(', ');
    // Nicht beitretbar (läuft, beendet, Plätze geschlossen oder voll): ausgegraut, nicht anwählbar
    const off = g.joinable === false, why = g.table ? 'Spieltisch' : g.phase === 'ended' ? 'Beendet' : g.phase !== 'lobby' ? 'Läuft bereits' : g.closed ? 'Plätze besetzt' : 'Voll';
    const run = watchable(g); // laufendes Spiel: anwählbar zum Zuschauen, farblich abgesetzt
    const res = resumeOf(g); // eigene laufende Partie: direkt fortsetzen
    const ttl = res ? 'Deine Partie – Fortsetzen.' : run ? 'Läuft bereits – du kannst zusehen.' : off ? `${why} – Beitritt nicht mehr möglich.` : '';
    // Eigene Partien sind auch dann anwählbar, wenn sie nicht mehr beitretbar sind (z. B. Plätze geschlossen).
    const tag = res ? `<button type="button" class="gcard${run ? ' run' : ''}${L.sel === g.id ? ' on' : ''}" data-g="${C.esc(g.id)}" role="option" aria-selected="${L.sel === g.id}" title="${ttl}">` : run ? `<button type="button" class="gcard run${L.sel === g.id ? ' on' : ''}" data-g="${C.esc(g.id)}" role="option" aria-selected="${L.sel === g.id}" title="${ttl}">` : off ? `<div class="gcard off" role="option" aria-disabled="true" aria-selected="false" title="${ttl}">` : `<button type="button" class="gcard${L.sel === g.id ? ' on' : ''}" data-g="${C.esc(g.id)}" role="option" aria-selected="${L.sel === g.id}"${ttl ? ` title="${ttl}"` : ''}>`;
    return tag +
      `<span class="gtop"><b class="gname">${C.esc(g.name || 'Spiel')}</b><span class="gvar">${C.esc(VNAME[g.variant] || g.variant || '')}</span></span>` +
      `<span class="ghost-line">Spielleiter: <b>${C.esc(g.host)}</b></span>` +
      `<span class="gbot"><span class="gdots">${dots}</span>${res ? '<span class="goff res" title="Du hast hier einen Platz.">Fortsetzen</span>' : run ? '<span class="goff run">Läuft – ansehen</span>' : off ? `<span class="goff">${why}</span>` : `<span class="gcnt">${n}/${plan > n ? plan : max}</span>`}</span>` +
      (names ? `<span class="gnames">${names}</span>` : '') + (off && !run && !res ? '</div>' : '</button>');
  }
  function renderGames() {
    normalizeSel(); pickColor(); renderSwatches(); pickAvatar(); renderAvatars();
    const j = joinable(), rest = L.games.filter((g) => g.joinable === false).sort((a, b) => (watchable(b) ? 1 : 0) - (watchable(a) ? 1 : 0));
    const hasRes = L.games.some((g) => resumeOf(g));
    const html = (j.length || hasRes ? '' : '<p class="gempty">Noch kein offenes Spiel – eröffne das erste!</p>') + j.map(gameCard).join('') + rest.map(gameCard).join('');
    C.setHTML($('gameList'), html);
    $('gameList').closest('.fld').hidden = !L.games.length;
    const jb = $('joinBtn'), ws = watchSel(), rb = resumeSel();
    jb.hidden = !j.length && !ws && !hasRes;
    jb.textContent = rb ? 'Fortsetzen' : ws ? 'Spiel ansehen' : 'Beitreten';
    const needPick = !selGame();
    jb.classList.toggle('dis', needPick); jb.setAttribute('aria-disabled', String(needPick));
    jb.title = needPick ? 'Wähle zuerst ein Spiel aus der Liste.' : rb ? 'Setze deine Partie fort.' : '';
    $('createBtn').classList.toggle('gold', !j.length && !ws); $('createBtn').classList.toggle('ghostb', !!j.length || ws);
    const info = $('loginInfo');
    info.classList.toggle('notice', !!L.notice);
    info.textContent = L.notice || L.err || '';
  }
  // Eigene laufende Partien (Spielerpass) für „Fortsetzen“ auf der Startseite.
  let meineP = null;
  async function ladeMeine() {
    const P = root.Person;
    if (!P || !P.aktiv || !P.aktiv()) { L.mine = new Map(); return; }
    if (meineP) return meineP;
    meineP = (async () => {
      try {
        const list = await P.laufende();
        L.mine = new Map((list || []).filter((p) => p.game).map((p) => [p.game, p]));
      } catch (e) { L.mine = new Map(); }
      meineP = null;
      if (!$('login').hidden) renderGames();
    })();
    return meineP;
  }

  async function pollGames() {
    clearTimeout(L.timer);
    if ($('login').hidden) return;
    try {
      let j;
      if (C.mockLogin) j = await (await fetch('/tests/mock/' + encodeURIComponent(C.mockLogin) + '.json')).json();
      else j = await (await fetch('/api/games')).json();
      L.games = (j && j.games) || []; L.err = '';
    } catch (_) { L.err = 'Server nicht erreichbar …'; }
    renderGames();
    L.timer = setTimeout(pollGames, 2500);
  }
  // Laufendes Spiel ansehen: kein Name nötig, kein Spieler, nur die öffentliche Sicht
  async function doWatch(game) {
    ['joinBtn', 'createBtn'].forEach((i) => $(i).classList.add('dis'));
    const r = await C.post('/api/watch', { game });
    ['joinBtn', 'createBtn'].forEach((i) => $(i).classList.remove('dis'));
    if (r.error) { C.toast(r.error, 'err'); pollGames(); return; }
    L.notice = ''; C.joined(r);
  }
  async function doResume(p) {
    ['joinBtn', 'createBtn'].forEach((i) => $(i).classList.add('dis'));
    const r = await root.Person.fortsetzen(p);
    ['joinBtn', 'createBtn'].forEach((i) => $(i).classList.remove('dis'));
    if (!r || r.error) {
      C.toast((r && r.error) || 'Fortsetzen nicht möglich.', 'err');
      ladeMeine(); pollGames();
      return;
    }
    L.notice = ''; C.joined({ token: r.token, game: r.game });
  }
  async function doJoin(forceCreate) {
    if (!forceCreate) {
      const rb = resumeSel();
      if (rb) { await doResume(rb); return; }
    }
    if (!forceCreate && watchSel()) { if (C.mockLogin) { C.toast('Mock-Modus: watch ' + L.sel, 'info'); return; } return doWatch(L.sel); }
    const name = $('nameIn').value.trim();
    if (!name) { $('loginForm').reportValidity(); return; }
    if (!L.color) { C.toast('Bitte wähle eine Farbe.', 'warn'); return; }
    const j = joinable();
    if (!forceCreate && !selGame() && L.sel !== 'new') { C.toast('Wähle zuerst ein Spiel aus der Liste oder eröffne ein neues.', 'warn'); return; }
    const body = { name, color: L.color, avatar: L.avatar };
    if (forceCreate || !j.length || L.sel === 'new') body.create = true; else body.game = L.sel;
    if (C.mockLogin) { C.toast('Mock-Modus: join ' + JSON.stringify(body), 'info'); return; }
    ['joinBtn', 'createBtn'].forEach((i) => $(i).classList.add('dis'));
    const r = await C.post('/api/join', body);
    ['joinBtn', 'createBtn'].forEach((i) => $(i).classList.remove('dis'));
    if (r.error) {
      C.toast(r.error, 'err');
      if (r.games) { L.games = r.games; L.sel = null; }
      pollGames(); return;
    }
    // Beim ersten Spiel (oder nach dem Löschen des Passes) wird die sichtbare Identität gebunden.
    if (!passAktiv()) {
      localStorage.setItem('handelsinseln.name', name);
      localStorage.setItem('handelsinseln.avatar', L.avatar);
    } else {
      if (!localStorage.getItem('handelsinseln.name')) localStorage.setItem('handelsinseln.name', name);
      if (!localStorage.getItem('handelsinseln.avatar')) localStorage.setItem('handelsinseln.avatar', L.avatar);
    }
    localStorage.setItem('handelsinseln.color', L.color);
    L.notice = ''; C.joined(r);
  }
  function lockIdentity() {
    const name = localStorage.getItem('handelsinseln.name') || '';
    if (name) $('nameIn').value = name;
    const fest = passAktiv() && !!name;
    $('nameIn').readOnly = fest;
    $('nameIn').title = fest ? 'Dein Name ist festgelegt.' : '';
  }
  function initLogin() {
    $('swatches').addEventListener('click', (e) => { const b = e.target.closest('.sw'); if (!b || b.disabled) return; L.color = b.dataset.c; renderSwatches(); });
    $('avatars').addEventListener('click', (e) => {
      const o = e.target.closest('.avo');
      if (o) { if (o.disabled) return; L.avatar = o.dataset.a; L.avOpen = false; renderAvatars(); $('avatars').querySelector('.avsel').focus(); return; }
      if (e.target.closest('.avsel')) { L.avOpen = !L.avOpen; renderAvatars(); const on = $('avatars').querySelector('.avo.on'); if (L.avOpen && on) on.scrollIntoView({ block: 'nearest' }); }
    });
    document.addEventListener('click', (e) => { if (L.avOpen && !e.composedPath().includes($('avatars'))) { L.avOpen = false; renderAvatars(); } });
    $('avatars').addEventListener('keydown', (e) => {
      if (!L.avOpen) return;
      if (e.key === 'Escape') { e.stopPropagation(); L.avOpen = false; renderAvatars(); $('avatars').querySelector('.avsel').focus(); return; }
      const k = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[e.key]; if (!k) return;
      e.preventDefault();
      const all = [...$('avatars').querySelectorAll('.avo:not(:disabled)')], i = all.indexOf(document.activeElement);
      (all[(i + k + all.length) % all.length] || all[0]).focus();
    });
    $('gameList').addEventListener('click', (e) => { const b = e.target.closest('[data-g]'); if (!b) return; L.sel = L.sel === b.dataset.g ? null : b.dataset.g; renderGames(); });
    $('loginForm').addEventListener('submit', (e) => { e.preventDefault(); if ($('joinBtn').getAttribute('aria-disabled') === 'true') { C.toast($('joinBtn').title, 'warn'); return; } doJoin(false); });
    $('createBtn').addEventListener('click', () => doJoin(true));
    $('myGamesBtn').addEventListener('click', () => root.Person.list());
    $('loginIdNav').addEventListener('click', (e) => {
      const b = e.target.closest('[data-p]'); if (!b) return;
      if (b.dataset.p === 'list') root.Person.list(); else root.Person.dialog();
    });
    $('loginId').addEventListener('click', (e) => {
      if (e.target.closest('.lid-pass')) { e.preventDefault(); root.Person.dialog(); }
    });
    L.color = localStorage.getItem('handelsinseln.color') || null;
    L.avatar = localStorage.getItem('handelsinseln.avatar') || null;
    lockIdentity();
  }
  function loginShown() { renderGames(); pollGames(); ladeMeine(); }
  function setNotice(t) { L.notice = t || ''; }
  // Bot in der Spielerliste: Etikett; der Spielleiter stellt die Stärke direkt um
  function botLvlHTML(p, i, host) {
    const cur = p.botLevel || 'stark', base = (AVS.BOTS[p.bot] || {}).name || p.name;
    const tag = `<span class="botTag" title="${C.esc((AVS.BOTS[p.bot] || {}).desc || '')}">Bot</span>`;
    if (!host) return tag;
    return tag + `<span class="lvlseg" role="radiogroup" aria-label="Stärke von ${C.esc(base)}">${AVS.BOT_LEVELS.map(([x, l]) => `<button type="button" role="radio" data-setlvl="${i}" data-val="${x}" class="${x === cur ? 'on' : ''}" aria-checked="${x === cur}" title="Stärke: ${l}">${l}</button>`).join('')}</span>`;
  }

  // ======================================================================================
  // Einstellungs-Schema (Vorgaben + Beschriftungen) – auch fuer die Info-Anzeige im Spiel
  // ======================================================================================
  const DEF = {
    dense: true, dice: 'manuell', robber: 'manuell', winPoints: 14, handLimit: 7, bankRate: 4, playerTrade: true, buildHints: true,
    islandBonus: 2, islandBonusMax: 2, longestMin: 5, armyMin: 3, goldHome: true, goldStart: false, goldRate: 3, leaver: 'uebernahme', vanishRounds: 5, devReturn: false,
    limits: {
      road: 15, ship: 15, settlement: 5, city: 4, dev: Object.fromEntries(window.Rules.DEV.map((k) => [k, window.Rules.DEV_STD[4][k] === 0 ? 0 : 'standard'])),
      bank: Object.fromEntries(RES.map((r) => [r, null])),
      fogTerrain: Object.fromEntries(TER.map((t) => [t, null])),
      fogChips: Object.fromEntries(CHIPS.map((c) => [c, null])),
    },
  };
  const depOk = (o, dep) => { const [k, v] = dep.split('='); return v.split('|').includes(String(getp(o, k))); };
  const getp = (o, path) => path.split('.').reduce((a, k) => (a == null ? undefined : a[k]), o);
  const setp = (o, path, val) => { const ks = path.split('.'); let a = o; ks.slice(0, -1).forEach((k) => { a = a[k] = a[k] || {}; }); a[ks[ks.length - 1]] = val; return o; };

  function schema() {
    const Art = C.Art;
    return [
      { id: 'feld', title: 'Spielfeld', board: true, rows: [
        { path: 'dense', type: 'seg', label: 'Inselabstand', tip: 'Normal: dicht beieinanderliegende Inseln. Weiter: größere Abstände zwischen den Inseln (nur Heimatinsel und Archipel).', dep: 'variant=inseln|archipel', opts: [[true, 'Normal'], [false, 'Weiter']] },
        { path: 'goldHome', type: 'seg', label: 'Goldfluss auf der Startinsel', tip: 'Ob Goldfluss-Felder auch auf der Insel der Anfangssiedlungen liegen dürfen.', opts: [[true, 'Erlaubt'], [false, 'Nein']] },
      ] },
      { id: 'ablauf', title: 'Ablauf', rows: [
        { path: 'dice', type: 'seg', label: 'Auto Ablauf', tip: 'Auto: Der Server würfelt sofort nach Zugende, Hinweise blenden sich selbst aus, Karten fliegen schnell. Manuell: der Spieler klickt „Würfeln“, Hinweise werden weggeklickt, Karten fliegen langsam. Lässt sich im Spiel über das Menü umschalten.', opts: [['manuell', 'Manuell'], ['auto', 'Auto']] },
        { path: 'robber', type: 'seg', label: 'Räuber versetzen', tip: 'Automatisch: Räuber/Pirat und Opfer werden vom Server gewählt.', opts: [['manuell', 'Manuell'], ['auto', 'Automatisch']] },
        { path: 'playerTrade', type: 'seg', label: 'Spielerhandel', tip: 'Aus: nur Handel mit der Bank.', opts: [[true, 'Erlaubt'], [false, 'Nur Bank']] },
      ] },
      { id: 'anzeige', title: 'Anzeige', rows: [
        { path: 'buildHints', type: 'seg', label: 'Bauplatz-Hinweise', tip: 'Bevorzugte Bauplätze sind grün, ungeeignete rot markiert; der Tooltip nennt die Empfehlung und fehlende Rohstoffe. Gilt für alle Spieler.', opts: [[true, 'An'], [false, 'Aus']] },
      ] },
      { id: 'regeln', title: 'Regeln', rows: [
        { path: 'winPoints', type: 'num', label: 'Siegpunkte zum Sieg', min: 3, max: 30 },
        { path: 'handLimit', type: 'num', label: 'Handkarten-Limit', tip: 'Bei einer 7 wirft ab, wer MEHR Karten hat.', min: 1, max: 99, inf: true, infLabel: 'unbegrenzt' },
        { path: 'bankRate', type: 'num', label: 'Bankkurs', tip: 'So viele gleiche Karten für 1 Karte der Bank (ohne Hafen).', min: 2, max: 6, suffix: ' : 1' },
        { path: 'islandBonus', type: 'num', label: 'Inselbonus (Punkte)', tip: 'Sonderpunkte für jede neu besiedelte Insel.', min: 0, max: 9 },
        { path: 'islandBonusMax', type: 'num', label: 'Inselbonus für höchstens … Inseln', min: 0, max: 99 },
        { path: 'longestMin', type: 'num', label: 'Längster Handelsweg ab', min: 2, max: 20 },
        { path: 'armyMin', type: 'num', label: 'Stärkste Schutzmacht ab', min: 1, max: 20 },
      ] },
      { id: 'gold', title: 'Goldfluss', rows: [
        { path: 'goldStart', type: 'seg', label: 'Erstsiedlung am Goldfluss', tip: 'Ob Anfangssiedlungen an ein Goldfluss-Feld grenzen dürfen.', dep: 'goldHome=true', opts: [[true, 'Erlaubt'], [false, 'Nein']] },
        { path: 'goldRate', type: 'num', label: 'Max. Ertragsrate Goldfluss', tip: 'Welche Zahlen ein Goldfluss-Feld tragen darf (samt der schwächeren): 1: 2 oder 12, 2: 3 oder 11, 3: 4 oder 10, 4: 5 oder 9, 5: 6 oder 8.', min: 1, max: 5 },
      ] },
      { id: 'vorraete', title: 'Vorräte & Limits', rows: [
        { path: 'limits.road', type: 'num', label: 'Straßen', min: 1, max: 99, inf: true },
        { path: 'limits.ship', type: 'num', label: 'Schiffe', min: 1, max: 99, inf: true },
        { path: 'limits.settlement', type: 'num', label: 'Siedlungen', min: 1, max: 99, inf: true },
        { path: 'limits.city', type: 'num', label: 'Städte', min: 1, max: 99, inf: true },
      ], subs: [
        { title: 'Bank-Vorrat je Rohstoff', note: '∞ = die Bank geht nie leer.', rows: RES.map((r) => ({ path: 'limits.bank.' + r, type: 'num', label: Art.RES_NAMES[r], icon: Art.res(r, 22), min: 1, max: 99, inf: true, mini: true })) },
        { title: 'Nebel-Felder je Gelände', note: 'Wie viele Felder der Sorte aufgedeckt werden können (∞ = beliebig viele).', rows: TER.map((t) => ({ path: 'limits.fogTerrain.' + t, type: 'num', label: Art.TERRAIN_NAMES[t] || t, min: 1, max: 99, inf: true, mini: true })) },
        { title: 'Nebel-Wertechips je Zahl', note: 'Wie oft jede Zahl beim Aufdecken vergeben wird.', rows: CHIPS.map((c) => ({ path: 'limits.fogChips.' + c, type: 'num', label: String(c), min: 1, max: 99, inf: true, mini: true })) },
      ] },
      { id: 'karten', title: 'Entwicklungskarten', rows: [{ path: 'devReturn', type: 'seg', label: 'Stapel', tip: 'Wird leer: gezogene Karten sind weg (Original). Mit Zurücklegen: der Stapel wird nie leer, die Zahlen je Art bestimmen das Verhältnis beim Ziehen.', opts: [[false, 'Wird leer'], [true, 'Mit Zurücklegen']] }].concat(window.Rules.DEV.map((k) => {
        const a = window.Rules.DEV_STD[4][k], b = window.Rules.DEV_STD[6][k];
        const HAUS = {
          stadtmauer: 'Hausregel (standardmäßig aus): Jede Stadtmauer auf der Hand erlaubt bei einer 7 eine Handkarte mehr. Sie wirkt ab dem Kauf und wird nicht ausgespielt.',
          bergbau: 'Hausregel (standardmäßig aus): Für jedes Gebirgsfeld mit eigener Siedlung oder Stadt gibt es 2 Erz.',
          bewaesserung: 'Hausregel (standardmäßig aus): Für jedes Ackerland mit eigener Siedlung oder Stadt gibt es 2 Getreide.',
          alchemie: 'Hausregel (standardmäßig aus): Vor dem Würfeln bestimmt man das Ergebnis beider Würfel selbst. Im Auto-Ablauf wartet der Wurf, solange der Spieler am Zug eine spielbare Alchemie hat.',
        };
        return HAUS[k]
          ? { path: 'limits.dev.' + k, type: 'num', label: Art.DEV_NAMES[k], icon: Art.dev(k, 22), tip: HAUS[k], min: 0, max: 99 }
          : { path: 'limits.dev.' + k, type: 'num', label: Art.DEV_NAMES[k], icon: Art.dev(k, 22), tip: `Standard: ${a} Karten${a === b ? '' : ` (ab 5 Spielern ${b}, Erweiterung)`}${k === 'ritter' ? ', dazu je Hausregel-Karte im Stapel ein Ritter' : ''}. 0: Art kommt nicht vor.`, min: 0, max: 99, std: true, stdVal: a, stdHint: a === b ? String(a) : `${a}, ab 5 Spielern ${b}` };
      })) },
      { id: 'verlassen', title: 'Verlassen', rows: [
        { path: 'leaver', type: 'seg', label: 'Wenn jemand geht', tip: 'Übernahme: Mitspieler dürfen Teile seiner Infrastruktur übernehmen. Verschwinden: alles wird nach einigen Runden entfernt.', opts: [['uebernahme', 'Übernahme'], ['verschwinden', 'Verschwinden']] },
        { path: 'vanishRounds', type: 'num', label: 'Verschwinden nach … Runden', min: 1, max: 99, dep: 'leaver=verschwinden' },
      ] },
    ];
  }

  function ctlHTML(r) {
    const defv = getp(DEF, r.path);
    if (r.type === 'seg') {
      return `<div class="ctl seg" data-path="${r.path}" data-type="seg" role="radiogroup" aria-label="${C.esc(r.label)}">${r.opts.map(([v, l]) => `<button type="button" role="radio" data-val="${v}" aria-checked="false">${l}</button>`).join('')}</div>`;
    }
    return `<div class="ctl num${r.mini ? ' mini' : ''}" data-path="${r.path}" data-type="num" data-min="${r.min}" data-max="${r.max}" data-def="${defv === null ? 'inf' : defv}"${r.stdVal !== undefined ? ` data-std="${r.stdVal}"` : ''} data-mode="num">` +
      `<button type="button" class="stp" data-s="-1" aria-label="weniger">−</button>` +
      `<input type="number" inputmode="numeric" min="${r.min}" max="${r.max}" step="1" aria-label="${C.esc(r.label)}">` +
      `<button type="button" class="stp" data-s="1" aria-label="mehr">+</button>` +
      (r.suffix ? `<span class="sfx">${r.suffix}</span>` : '') +
      (r.std ? '<button type="button" class="tg" data-tg="std" title="Standardwert verwenden" aria-pressed="false">Std</button>' : '') +
      (r.inf ? `<button type="button" class="tg" data-tg="inf" title="${r.infLabel || 'Unbegrenzt'}" aria-pressed="false">∞</button>` : '') + '</div>';
  }
  function defHint(r) {
    const d = getp(DEF, r.path);
    if (r.type === 'seg') { const o = r.opts.find((x) => String(x[0]) === String(d)); return o ? o[1] : ''; }
    return d === null ? '∞' : d === 'standard' ? (r.stdHint || 'Standard') : String(d) + (r.suffix || '');
  }
  function rowHTML(r) {
    if (r.mini) return `<div class="srow mini" data-row="${r.path}"><span class="sl">${r.icon || ''}${C.esc(r.label)}</span>${ctlHTML(r)}</div>`;
    return `<div class="srow" data-row="${r.path}"${r.dep ? ` data-dep="${r.dep}"` : ''}><span class="sl" ${r.tip ? `title="${C.esc(r.tip)}"` : ''}>${r.icon ? `<span class="sli">${r.icon}${C.esc(r.label)}</span>` : C.esc(r.label)}<small>Standard: ${C.esc(defHint(r))}</small></span>${ctlHTML(r)}</div>`;
  }
  function panelHTML(game) {
    return `<details class="setpanel"><summary><span>Spieleinstellungen</span><small id="setHint"></small></summary><div class="setbody">` +
      schema().filter((g) => !(game && g.board)).map((g) => `<section class="sgroup" data-g="${g.id}"><h4>${g.title}</h4>${g.rows.map(rowHTML).join('')}` +
        (g.subs || []).map((s) => `<details class="subset"><summary>${s.title}</summary><p class="snote">${s.note}</p><div class="sgrid">${s.rows.map(rowHTML).join('')}</div></details>`).join('') + '</section>').join('') +
      (game ? '' : `<div class="setfoot"><button type="button" class="btn small ghostb" id="setReset" title="Alle Regeln und Vorräte auf die Standardwerte zurücksetzen">Standard wiederherstellen</button></div>`) + '</div></details>';
  }

  // ---- Zustand der Einstellungs-Eingaben (Debounce, lokale Vorrang-Werte) -----------------------
  const ovr = new Map();       // path -> {val, until}  (eigene Eingaben, die der Server noch nicht bestaetigt hat)
  let patch = {}, flushT = 0, lastSettings = null;
  let sbox = null; // Feld mit dem Einstellungs-Panel (Lobby oder Dialog „Spiel ändern“)
  const getBox = () => sbox || $('lobbySettings');
  const isHost = () => { const v = C.view(); return !!v && (v.host === v.you || !!(C.tableOn && C.tableOn())); };
  const eff = (path) => { const o = ovr.get(path); if (o && o.until > Date.now()) return o.val; const cur = lastSettings ? getp(lastSettings, path) : undefined; return cur === undefined ? getp(DEF, path) : cur; };

  function queue(path, val) {
    ovr.set(path, { val, until: Infinity });
    setp(patch, path, val);
    clearTimeout(flushT); flushT = setTimeout(flush, 300);
  }
  async function flush() {
    const p = patch, paths = [...ovr.entries()].filter(([, o]) => o.until === Infinity).map(([k]) => k);
    patch = {};
    if (!paths.length) return;
    const j = await C.act('set_settings', { settings: p });
    const now = Date.now();
    for (const k of paths) { const o = ovr.get(k); if (!o || o.until !== Infinity) continue; if (j && j.error) ovr.delete(k); else o.until = now + 1500; }
    if (lastSettings) syncSettings(lastSettings, true);
  }

  function readCtl(ctl) {
    const mode = ctl.dataset.mode, inp = ctl.querySelector('input');
    if (mode === 'inf') return null; if (mode === 'std') return 'standard';
    const n = Math.round(Number(inp.value)); return Number.isFinite(n) ? n : NaN;
  }
  function paintCtl(ctl, val) {
    if (ctl.dataset.type === 'seg') {
      ctl.querySelectorAll('button').forEach((b) => { const on = b.dataset.val === String(val); b.classList.toggle('on', on); b.setAttribute('aria-checked', String(on)); });
      return;
    }
    const inp = ctl.querySelector('input'), def = ctl.dataset.def;
    const mode = val === null ? 'inf' : val === 'standard' ? 'std' : 'num';
    ctl.dataset.mode = mode;
    if (mode === 'num') inp.value = String(val);
    else if (mode === 'std') inp.value = '';
    else if (!inp.value || inp.value === '') inp.value = '';
    inp.placeholder = mode === 'inf' ? '∞' : mode === 'std' ? 'Std' : '';
    ctl.querySelectorAll('.tg').forEach((t) => t.setAttribute('aria-pressed', String((t.dataset.tg === 'inf' && mode === 'inf') || (t.dataset.tg === 'std' && mode === 'std'))));
    void def;
  }
  function syncSettings(s, force) {
    lastSettings = s;
    const host = isHost(), box = getBox(); if (!box.firstChild) return;
    box.querySelectorAll('.ctl').forEach((ctl) => {
      const path = ctl.dataset.path; let val = eff(path); if (val === undefined) return;
      const busy = ctl.contains(document.activeElement) && ctl.dataset.type === 'num' && !force;
      ctl.classList.toggle('ro', !host);
      ctl.querySelectorAll('input,button').forEach((x) => { x.disabled = !host; });
      const row = ctl.closest('.srow');
      const def = getp(DEF, path); row.classList.toggle('chg', JSON.stringify(val) !== JSON.stringify(def));
      if (!busy) paintCtl(ctl, val);
      if (row.dataset.dep) { const [dp] = row.dataset.dep.split('='); row.classList.toggle('inactive', !depOk({ [dp]: eff(dp) }, row.dataset.dep)); }
    });
    const n = box.querySelectorAll('.srow.chg').length;
    box.querySelector('#setHint').textContent = (host ? '' : 'nur der Spielleiter kann ändern · ') + (n ? `${n} geändert` : 'Standard');
    const rs = box.querySelector('#setReset'); if (rs) rs.hidden = !host;
  }
  function onSettingsEvents(box) {
    const cur = (ctl) => { const v = readCtl(ctl); return Number.isFinite(v) ? v : (Number(ctl.dataset.def) || Number(ctl.dataset.min)); };
    const clamp = (ctl, n) => Math.max(Number(ctl.dataset.min), Math.min(Number(ctl.dataset.max), n));
    box.addEventListener('click', (e) => {
      if (!isHost()) return;
      const seg = e.target.closest('.seg button');
      if (seg) { const v = seg.dataset.val; const val = v === 'true' ? true : v === 'false' ? false : v; paintCtl(seg.parentNode, val); queue(seg.parentNode.dataset.path, val); return; }
      const ctl = e.target.closest('.ctl.num'); if (!ctl) return;
      const path = ctl.dataset.path, st = e.target.closest('.stp'), tg = e.target.closest('.tg');
      let val;
      if (st) {
        let base = readCtl(ctl);
        if (base === null || base === 'standard' || Number.isNaN(base)) { const d = ctl.dataset.def; base = d === 'inf' || d === 'standard' ? (ctl.dataset.std ? Number(ctl.dataset.std) : Number(ctl.dataset.min)) : Number(d); if (ctl.dataset.std && ctl.dataset.mode === 'std') base = Number(ctl.dataset.std); }
        val = clamp(ctl, base + Number(st.dataset.s));
      } else if (tg) {
        const k = tg.dataset.tg, mode = ctl.dataset.mode;
        if (mode === k) { const d = ctl.dataset.def; val = d === 'inf' || d === 'standard' ? (ctl.dataset.std ? Number(ctl.dataset.std) : clamp(ctl, 10)) : Number(d); }
        else val = k === 'inf' ? null : 'standard';
      } else return;
      paintCtl(ctl, val); queue(path, val);
      ctl.closest('.srow').classList.toggle('chg', JSON.stringify(val) !== JSON.stringify(getp(DEF, path)));
    });
    box.addEventListener('input', (e) => {
      const ctl = e.target.closest('.ctl.num'); if (!ctl || !isHost()) return;
      const n = Math.round(Number(e.target.value));
      if (e.target.value === '' || !Number.isFinite(n) || n < Number(ctl.dataset.min) || n > Number(ctl.dataset.max)) return; // erst senden, wenn gueltig
      ctl.dataset.mode = 'num'; ctl.querySelectorAll('.tg').forEach((t) => t.setAttribute('aria-pressed', 'false'));
      queue(ctl.dataset.path, n);
    });
    box.addEventListener('change', (e) => {
      const ctl = e.target.closest('.ctl.num'); if (!ctl || !isHost()) return;
      let n = Math.round(Number(e.target.value));
      if (e.target.value === '' && ctl.dataset.mode !== 'num') return;
      if (!Number.isFinite(n)) n = cur(ctl);
      n = clamp(ctl, n); e.target.value = String(n); ctl.dataset.mode = 'num'; queue(ctl.dataset.path, n);
    });
    box.addEventListener('click', (e) => {
      if (!e.target.closest('#setReset') || !isHost()) return;
      const p = JSON.parse(JSON.stringify(DEF)); ovr.clear(); clearTimeout(flushT);
      (function walk(o, pre) { for (const [k, v] of Object.entries(o)) { if (v && typeof v === 'object') walk(v, pre + k + '.'); else ovr.set(pre + k, { val: v, until: Infinity }); } })(p, '');
      patch = p; syncSettings(lastSettings, true); flush();
    });
  }

  // ---- Schreibgeschuetzte Zusammenfassung (Info-Dialog im Spiel) ---------------------------------
  function summaryHTML(s) {
    if (!s) return '<p class="muted">Keine Einstellungen verfügbar.</p>';
    const fmt = (r, v) => {
      if (r.type === 'seg') { const o = r.opts.find((x) => String(x[0]) === String(v)); return o ? o[1] : String(v); }
      if (v === null) return r.infLabel || 'unbegrenzt'; if (v === 'standard') return 'Standard';
      return v + (r.suffix || '');
    };
    const all = (s.variant ? `<div class="sum-row"><span>Variante</span><b>${C.esc(VNAME[s.variant] || s.variant)}</b></div>` : '') +
      (s.plannedPlayers ? `<div class="sum-row"><span>Geplante Spieler</span><b>${s.plannedPlayers}</b></div>` : '');
    return `<div class="sum">${all}` + schema().map((g) => {
      const main = g.rows.filter((r) => !(r.dep && !depOk(s, r.dep)))
        .map((r) => { const v = getp(s, r.path); const ch = JSON.stringify(v) !== JSON.stringify(getp(DEF, r.path)); return `<div class="sum-row${ch ? ' chg' : ''}"><span>${C.esc(r.label)}</span><b>${C.esc(fmt(r, v))}</b></div>`; }).join('');
      const subs = (g.subs || []).map((sb) => {
        const parts = sb.rows.map((r) => ({ r, v: getp(s, r.path) })), lim = parts.filter((x) => x.v !== null && x.v !== undefined);
        const val = lim.length ? lim.map((x) => `${C.esc(x.r.label)}&nbsp;${x.v}`).join(' · ') : 'alle unbegrenzt';
        return `<div class="sum-row${lim.length ? ' chg' : ''}"><span>${sb.title}</span><b class="wrapb">${val}</b></div>`;
      }).join('');
      return `<h4>${g.title}</h4>${main}${subs}`;
    }).join('') + '</div>';
  }

  // ---- Abweichende Regeln (Vergleich mit den Standardwerten) --------------------------------------------
  function deviations(s) {
    const out = [];
    if (!s) return out;
    const fmt = (r, v) => {
      if (r.type === 'seg') { const o = r.opts.find((x) => String(x[0]) === String(v)); return o ? o[1] : String(v); }
      if (v === null) return r.infLabel || '∞'; if (v === 'standard') return 'Standard';
      return v + (r.suffix || '');
    };
    if (s.variant && s.variant !== 'klassisch') out.push({ n: 'Variante', v: VNAME[s.variant] || s.variant, d: VNAME.klassisch });
    for (const g of schema()) {
      const add = (r, label) => {
        if (r.dep && !depOk(s, r.dep)) return;
        const v = getp(s, r.path); if (v === undefined) return;
        const d = getp(DEF, r.path);
        if (JSON.stringify(v) !== JSON.stringify(d)) out.push({ n: label, v: fmt(r, v), d: fmt(r, d) });
      };
      g.rows.forEach((r) => add(r, r.label));
      (g.subs || []).forEach((sb) => sb.rows.forEach((r) => add(r, `${sb.title.replace(/ je .*$/, '')} ${r.label}`)));
    }
    return out;
  }
  function deviationsHTML(s) {
    const d = deviations(s);
    if (!d.length) return '<p class="devnone">✓ Alle Regeln wie im Originalspiel.</p>';
    return `<ul class="devlist">${d.map((x) => `<li><span>${C.esc(x.n)}</span><b>${C.esc(x.v)}</b><small>Standard: ${C.esc(x.d)}</small></li>`).join('')}</ul>`;
  }

  // ======================================================================================
  // Lobby-Bildschirm
  // ======================================================================================
  const HEX = (cx, cy, s) => Array.from({ length: 6 }, (_, i) => { const a = Math.PI / 180 * (60 * i - 30); return `${(cx + s * Math.cos(a)).toFixed(1)},${(cy + s * Math.sin(a)).toFixed(1)}`; }).join(' ');
  function ring(R) { const o = []; for (let q = -R; q <= R; q++) for (let r = -R; r <= R; r++) if (Math.abs(q + r) <= R) o.push([q, r]); return o; }
  function miniMap(id) {
    const cells = new Map(); const put = (q, r, t) => cells.set(q + ',' + r, [q, r, t]);
    if (id === 'klassisch') {
      ring(5).forEach(([q, r]) => put(q, r, 'fog')); ring(4).forEach(([q, r]) => put(q, r, 'sea'));
      ring(2).forEach(([q, r]) => put(q - 1, r, 'land')); [[3, -3], [3, 1], [-4, 1], [2, -4]].forEach(([q, r]) => put(q, r, 'land')); put(3, -2, 'gold');
    } else if (id === 'nebel') {
      ring(3).forEach(([q, r]) => put(q, r, 'fog')); ring(1).forEach(([q, r]) => put(q, r, 'sea')); [[0, 0], [1, 0], [0, 1], [-1, 1]].forEach(([q, r]) => put(q, r, 'land'));
    } else if (id === 'archipel') {
      ring(5).forEach(([q, r]) => put(q, r, 'fog')); ring(4).forEach(([q, r]) => put(q, r, 'sea'));
      [[-3, 0], [-3, 1], [-1, -2], [0, -2], [0, -1], [2, -3], [3, -3], [2, 0], [3, -1], [3, 0], [-1, 2], [0, 2], [-2, 3], [1, 3], [-4, 3], [4, -2]].forEach(([q, r], i) => put(q, r, i % 5 === 3 ? 'gold' : 'land'));
    } else {
      ring(4).forEach(([q, r]) => put(q, r, 'fog')); ring(3).forEach(([q, r]) => put(q, r, 'sea'));
      [[-3, 1], [-2, 1], [-3, 2], [2, -2], [3, -2], [2, -1], [-1, -2], [0, -2], [0, -3], [0, 2], [1, 1], [0, 3]].forEach(([q, r]) => put(q, r, 'land'));
    }
    const s = 9; let x0 = 1e9, x1 = -1e9, y0 = 1e9, y1 = -1e9;
    const pol = [...cells.values()].map(([q, r, t]) => { const cx = s * Math.sqrt(3) * (q + r / 2), cy = s * 1.5 * r; x0 = Math.min(x0, cx - s); x1 = Math.max(x1, cx + s); y0 = Math.min(y0, cy - s); y1 = Math.max(y1, cy + s); return `<polygon class="mh ${t}" points="${HEX(cx, cy, s * .94)}"/>`; }).join('');
    return `<svg viewBox="${x0.toFixed(0)} ${y0.toFixed(0)} ${(x1 - x0).toFixed(0)} ${(y1 - y0).toFixed(0)}" aria-hidden="true">${pol}</svg>`;
  }
  const MINI = Object.fromEntries(VARIANTS.map((x) => [x.id, null]));

  // Hinweis in der Lobby einer Tisch-Partie: die Plätze werden erst beim Spielstart am Tisch abgefragt
  function tableHTML(v) {
    const angebot = !!(v && v.players && v.players.some((p) => p.amTisch === true));
    const text = angebot
      ? 'Der Bildschirm des Spielleiters wird zur Tischplatte. Angenommene Spieler steuern mit ihrem eigenen Gerät (Controller-Ansicht), ablehnende Spieler und Bots bekommen einen freien Platz und werden am Tisch nur öffentlich gezeigt. Die Sitze wurden beim Angebot gewählt; die Reihenfolge ergibt sich im Uhrzeigersinn, gewürfelt wird nur, wer beginnt.'
      : 'Der Spielleiter und die angelegten Tischspieler sitzen am Tisch; Online-Spieler (am eigenen Gerät) und Bots lassen sich dazu mischen. Beim Start wählt jeder Tischspieler – der Spielleiter zuerst, dann in der Reihenfolge des Anlegens – seinen Platz am Tisch, die übrigen bekommen einen freien Platz. Die Reihenfolge ergibt sich aus den Plätzen im Uhrzeigersinn; gewürfelt wird nur, wer beginnt.';
    return `<div class="tblnote"><b>Digitaler Spieltisch</b><small>${text}</small></div>`;
  }

  function renderLobby(v) {
    const me = v.you, host = v.host === me, s = v.settings || {};
    const busy = !!v.tableOffer; // Spieltisch-Angebot läuft: Roster nicht ändern
    lastSettings = v.settings || lastSettings;
    // Seitenverhältnis des Spielleiter-Bildschirms: die Karte wird passend zum Format erzeugt (die Karte ändert sich nur bei deutlicher Abweichung)
    if (host) { const asp = Math.max(0.6, Math.min(2.4, Math.round(innerWidth / innerHeight * 20) / 20)); if (Math.abs((eff('aspect') || 0) - asp) > 0.12) queue('aspect', asp); }
    const nameEl = $('lbGame');
    nameEl.readOnly = !host;
    nameEl.title = host ? 'Spielname – tippen zum Ändern; leer lässt den Standardnamen stehen' : (v.gameName || '');
    if (document.activeElement !== nameEl) nameEl.value = v.gameName || '';
    $('lbCount').textContent = `${v.players.length}/${v.maxPlayers || 6}`;

    // Spielerliste
    const act = document.activeElement;
    if (!(act && act.matches && act.matches('#lobbyList input[type=range]'))) {
      C.setHTML($('lobbyList'), v.players.map((p, i) => {
        const off = !p.connected && !p.gone;
        return `<li class="${i === me ? 'me' : ''}${off ? ' off' : ''}" data-pid="${i}" style="--pc:${C.colorOf(i)}">${C.avatar(i, 42)}<span class="nm">${C.esc(p.name)}</span>${p.bot ? botLvlHTML(p, i, host) : ''}` +
          `${i === v.host ? '<span class="crown" title="Spielleiter">♛ Spielleiter</span>' : ''}${i === me ? '<span class="you">du</span>' : ''}` +
          `${off ? '<span class="away" title="Die Verbindung ist unterbrochen.">getrennt</span>' : ''}${p.auto ? '<span class="away auto" title="Der Auto-Modus spielt für diesen Spieler.">Auto</span>' : ''}` +
          `${p.tableGuest ? '<span class="botTag" title="Sitzt am digitalen Spieltisch">Tisch</span>' : ''}${root.Voice && !p.bot && !p.tableGuest ? root.Voice.badge(i) + (i !== me && root.Voice.inVoice(i) ? root.Voice.rowCtl(i) : '') : ''}` +
          `<span class="grow"></span>${host && i !== me ? `<button type="button" class="btn small red" data-kick="${i}" ${busy ? 'disabled' : ''} title="${busy ? 'Warte auf die Antworten zum Spieltisch' : C.esc(p.name) + ' aus der Lobby entfernen'}">Entfernen</button>` : ''}</li>`;
      }).join('') || '<li class="muted">Noch niemand hier.</li>');
      if (root.Voice) root.Voice.paintSpeaking();
    }
    C.setHTML($('lobbyVoice'), root.Voice ? root.Voice.panel() : '');
    // Bots hinzufügen (nur Spielleiter): bereits dabeigesetzte verschwinden aus der Liste, sind alle dabei, entfällt sie ganz
    const full = v.players.length >= (v.maxPlayers || 6), here = new Set(v.players.map((p) => p.bot).filter(Boolean));
    const avail = Object.entries(AVS.BOTS).filter(([k]) => !here.has(k));
    const tbl = !!s.table;
    const tblBtn = host ? `<button type="button" class="btn small gold" data-addtable="1" ${full || v.closed || busy ? 'disabled' : ''} title="${full ? 'Das Spiel ist voll' : busy ? 'Warte auf die Antworten zum Spieltisch' : 'Einen Spieler am digitalen Spieltisch anlegen'}">Tischspieler anlegen …</button>` : '';
    C.setHTML($('lbTbl'), tblBtn); // „Tischspieler anlegen“ sitzt rechts neben „Spieler 1/6“
    C.setHTML($('lobbyBots'), (tbl ? tableHTML(v) : '') + (host && avail.length ? `<details class="botdrop"${L.botsOpen ? ' open' : ''}><summary><span>Bots hinzufügen</span><small>${avail.length} verfügbar</small></summary><div class="botcards">` + avail.map(([k, b]) => {
      const dis = full || !!v.closed || busy;
      const lv = L.addLvl[k] || 'stark';
      return `<div class="botcard" title="${C.esc(b.desc)}"><img src="img/av/${b.avatar}.webp" alt="" draggable="false"><div class="bi"><b>${C.esc(b.name)}</b>` +
        `<span class="lvlseg" role="radiogroup" aria-label="Stärke von ${C.esc(b.name)}">${AVS.BOT_LEVELS.map(([x, l]) => `<button type="button" role="radio" data-addlvl="${k}" data-val="${x}" class="${x === lv ? 'on' : ''}" aria-checked="${x === lv}">${l}</button>`).join('')}</span></div>` +
        `<button type="button" class="btn small gold" data-addbot="${k}" ${dis ? 'disabled' : ''} title="${full ? 'Das Spiel ist voll' : v.closed ? 'Die Plätze sind als besetzt erklärt' : 'Als Mitspieler hinzufügen'}">Hinzufügen</button></div>`;
    }).join('') + '</div></details>' : ''));

    // Variante, Spielerzahl, Plaetze
    const cur = eff('variant') || 'klassisch';
    C.setHTML($('lobbyVariants'), VARIANTS.map((x) =>
      `<button type="button" class="vcard${cur === x.id ? ' on' : ''}" data-var="${x.id}" role="radio" aria-checked="${cur === x.id}" ${host ? '' : 'disabled'} title="${host ? 'Variante wählen' : 'Nur der Spielleiter kann die Variante ändern.'}">` +
      `<span class="vmini-map">${MINI[x.id] || (MINI[x.id] = miniMap(x.id))}</span><b>${x.name}</b><span class="vdesc">${x.desc}</span><i class="vtick" aria-hidden="true">✓</i></button>`).join(''));
    const planned = eff('plannedPlayers') || v.players.length || 2, closed = !!v.closed;
    C.setHTML($('lobbySeats'),
      `<div class="seatrow"><span class="sl">Geplante Spielerzahl<small>Das Spielfeld wird dafür erzeugt.</small></span><div class="ctl num stepper"><button type="button" class="stp" data-plan="-1" ${host && planned > Math.max(2, v.players.length) ? '' : 'disabled'} aria-label="weniger">−</button><b class="pv">${planned}</b><button type="button" class="stp" data-plan="1" ${host && planned < (v.maxPlayers || 6) ? '' : 'disabled'} aria-label="mehr">+</button></div></div>` +
      `<div class="seatrow"><span class="sl">Plätze fertig besetzt<small>${closed ? 'Niemand kann mehr beitreten.' : 'Weitere Spieler können noch beitreten.'}</small></span>` +
      `<button type="button" class="switch${closed ? ' on' : ''}" data-closeseats="${closed ? 0 : 1}" role="switch" aria-checked="${closed}" ${host ? '' : 'disabled'} title="${host ? 'Schließt die Lobby für neue Spieler' : 'Nur der Spielleiter kann das ändern.'}"><i></i></button></div>`);

    // Abweichende Regeln (immer sichtbar)
    const dv = deviations(v.settings); C.setHTML($('lobbyDev'), deviationsHTML(v.settings)); $('devCount').textContent = dv.length ? String(dv.length) : '';

    // Einstellungen
    const box = $('lobbySettings'); if (!box.firstChild) box.innerHTML = panelHTML();
    syncSettings(s);

    // Brett neu wuerfeln
    C.setHTML($('lbRegen'), host ? `<button type="button" class="btn small gold" data-regen="1" title="Spielfeld neu würfeln (gleiche Einstellungen)"><svg viewBox="0 0 24 24" width="16" height="16" aria-hidden="true"><rect x="3" y="3" width="18" height="18" rx="4" fill="none" stroke="currentColor" stroke-width="2.2"/><circle cx="8.5" cy="8.5" r="1.6" fill="currentColor"/><circle cx="15.5" cy="15.5" r="1.6" fill="currentColor"/><circle cx="12" cy="12" r="1.6" fill="currentColor"/></svg> neu</button>` : '');

    // Chat
    const chatEl = $('lobbyChat'), stick = chatEl.scrollHeight - chatEl.scrollTop - chatEl.clientHeight < 40;
    if (C.setHTML(chatEl, (v.chat || []).map((c) => `<div class="ce"><b class="pn" style="color:${C.colorOf(c.p)}">${C.esc(v.players[c.p] ? v.players[c.p].name : '?')}</b> ${C.esc(c.text)}</div>`).join('') || '<div class="muted small">Noch keine Nachrichten.</div>') && stick) chatEl.scrollTop = chatEl.scrollHeight;

    // Start
    const enough = v.players.length >= (v.minPlayers || 2), can = enough && !busy;
    const why = busy ? 'Das Spieltisch-Angebot läuft noch.' : can ? 'Das Spiel beginnt für alle.' : 'Mindestens ' + (v.minPlayers || 2) + ' Spieler nötig';
    C.setHTML($('lobbyAct'), host
      ? `<button class="btn gold big${can ? '' : ' dis'}" id="startBtn" ${can ? '' : 'aria-disabled="true"'} title="${why}">Spiel starten</button>` +
        (enough ? (busy ? `<p class="hint">Das Spieltisch-Angebot läuft noch – bitte warten oder im Menü abbrechen.</p>` : '') : `<p class="hint">Mindestens ${v.minPlayers || 2} Spieler nötig (${v.players.length}/${v.maxPlayers || 6}).</p>`)
      : `<p class="waiting"><span class="spin"></span>Warte auf den Spielleiter…</p>`);
  }

  // Lobby-Menü: Kopplung, Spielerpass und die Anzeige-Einstellungen, die auch im Spiel im Menü stehen
  let lbPop = null;
  function closeLobbyMenu() {
    if (lbPop) { lbPop.remove(); lbPop = null; }
    const b = $('lbMenuBtn'); if (b) b.setAttribute('aria-expanded', 'false');
    document.removeEventListener('click', outsideLobbyMenu);
  }
  function outsideLobbyMenu(e) {
    if (!e.target.closest('.lb-pop') && !e.target.closest('#lbMenuBtn')) closeLobbyMenu();
  }
  function openLobbyMenu() {
    if (lbPop) { closeLobbyMenu(); return; }
    const v = C.view();
    const offer = v && v.tableOffer;
    const canOffer = !!(v && root.Menu.kannTischAnbieten(v));
    const I = root.Menu.icons;
    const item = (id, ic, label) => `<button type="button" role="menuitem" class="mi" data-mi="${id}"><span class="mic">${ic}</span>${label}</button>`;
    lbPop = document.createElement('div');
    lbPop.className = 'menu-pop glass lb-pop';
    lbPop.setAttribute('role', 'menu');
    // Aufbau wie im Spielmenü: Ansicht mit Brett-Zeile, dann Hilfe und Pass, zuletzt die Partie
    lbPop.innerHTML =
      item('sound', I.sound, 'Töne ' + (root.Sound.enabled() ? 'ausschalten' : 'einschalten')) +
      item('bg', I.bg, 'Hintergrund …') +
      `<div class="mirow">${item('rotL', I.rotL, 'Karte links drehen')}${item('fit', I.fit, 'Brett zentrieren')}${item('rotR', I.rotR, 'Karte rechts drehen')}</div>` + '<hr>' +
      item('help', I.help, 'Hilfe &amp; Spielregeln') + item('pass', I.key, root.Person.label()) + item('pair', I.ctl, 'Handy koppeln') +
      (offer && offer.canCancel ? '<hr>' + item('cancelTableOffer', I.stop, 'Spieltisch-Angebot abbrechen') : canOffer ? '<hr>' + item('offerTable', I.tbl, 'Spieltisch anbieten') : '');
    document.body.appendChild(lbPop);
    const r = $('lbMenuBtn').getBoundingClientRect();
    lbPop.style.top = (r.bottom + 6) + 'px';
    lbPop.style.left = Math.max(8, Math.min(innerWidth - lbPop.offsetWidth - 8, r.right - lbPop.offsetWidth)) + 'px';
    $('lbMenuBtn').setAttribute('aria-expanded', 'true');
    const f = lbPop.querySelector('button'); if (f) f.focus();
    lbPop.addEventListener('click', (e) => {
      const b = e.target.closest('[data-mi]'); if (!b) return;
      const id = b.dataset.mi;
      if (id === 'rotL' || id === 'rotR') { C.rotate(id === 'rotL' ? -60 : 60); return; }
      closeLobbyMenu();
      if (id === 'offerTable') C.act('offer_table');
      else if (id === 'cancelTableOffer') C.act('table_offer_cancel', { id: v && v.tableOffer && v.tableOffer.id });
      else if (id === 'pair') root.Pair.open({});
      else if (id === 'pass') root.Person.list();
      else if (id === 'bg') { if (root.Bg) root.Bg.choose(); }
      else if (id === 'fit') C.fit();
      else if (id === 'sound') root.Sound.toggle();
      else if (id === 'help') C.help();
    });
    setTimeout(() => document.addEventListener('click', outsideLobbyMenu), 0);
  }

  function initLobby() {
    onSettingsEvents($('lobbySettings'));
    // Spielname im Lobby-Kopf: nur der Spielleiter tippt; Enter/blur übernimmt, Escape verwirft
    const nameEl = $('lbGame');
    let nameBefore = '';
    const saveName = async () => {
      const v = C.view();
      if (!v || v.host !== v.you) return;
      const name = nameEl.value.trim();
      if (name === (v.gameName || '')) return;
      await C.act('rename', { name });
    };
    nameEl.addEventListener('focus', () => { nameBefore = nameEl.value; });
    nameEl.addEventListener('blur', saveName);
    nameEl.addEventListener('keydown', (e) => {
      if (e.key === 'Enter') { e.preventDefault(); nameEl.blur(); }
      else if (e.key === 'Escape') { nameEl.value = nameBefore; nameEl.blur(); }
    });
    if (/iP(hone|ad|od)/.test(navigator.userAgent) || (navigator.platform === 'MacIntel' && navigator.maxTouchPoints > 1)) document.documentElement.classList.add('ios'); // iOS: Scroll-Container braucht pointer-events:auto (siehe lobby.css)
    $('lobby').addEventListener('click', async (e) => {
      const v = C.view(); if (!v) return;
      if (e.target.closest('#lbMenuBtn')) { openLobbyMenu(); return; }
      const start = e.target.closest('#startBtn');
      if (start) { if (start.getAttribute('aria-disabled') === 'true') { C.toast(start.title || 'Zu wenige Spieler.', 'warn'); return; } await C.act('start'); return; }
      const vc = e.target.closest('[data-var]'); if (vc && !vc.disabled && isHost()) { ovr.set('variant', { val: vc.dataset.var, until: Infinity }); queue('variant', vc.dataset.var); renderLobby(v); return; }
      const pl = e.target.closest('[data-plan]'); if (pl && !pl.disabled && isHost()) { const n = Math.max(2, Math.min(v.maxPlayers || 6, (eff('plannedPlayers') || 2) + Number(pl.dataset.plan))); queue('plannedPlayers', n); renderLobby(v); return; }
      const at = e.target.closest('[data-addtable]'); if (at && !at.disabled && isHost()) { Menu.showTablePlayer(); return; }
      const ab = e.target.closest('[data-addbot]'); if (ab && !ab.disabled && isHost()) { ab.disabled = true; await C.act('add_bot', { kind: ab.dataset.addbot, level: L.addLvl[ab.dataset.addbot] || 'stark' }); return; }
      const al = e.target.closest('[data-addlvl]'); if (al && isHost()) { L.addLvl[al.dataset.addlvl] = al.dataset.val; renderLobby(v); return; }
      const sl = e.target.closest('[data-setlvl]'); if (sl && !sl.disabled && isHost()) { await C.act('bot_level', { pid: Number(sl.dataset.setlvl), level: sl.dataset.val }); return; }
      const cs = e.target.closest('[data-closeseats]'); if (cs && !cs.disabled) { await C.act('close_seats', { closed: cs.dataset.closeseats === '1' }); return; }
      const rg = e.target.closest('[data-regen]'); if (rg && !rg.disabled) { rg.disabled = true; await C.act('regen_board'); setTimeout(() => { rg.disabled = false; }, 500); return; }
      const k = e.target.closest('[data-kick]');
      if (k && !k.disabled) { const pid = Number(k.dataset.kick), name = v.players[pid] ? v.players[pid].name : ''; if (await Menu.confirm('Spieler entfernen?', `${name} wird aus der Lobby entfernt.`, 'Entfernen', true)) await C.act('kick', { pid }); }
    });
    let rt = 0; addEventListener('resize', () => { clearTimeout(rt); rt = setTimeout(() => { const v = C.view(); if (v && v.phase === 'lobby' && isHost()) renderLobby(v); }, 900); }); // Fenstergröße geändert → Kartenformat anpassen
    $('lobbyChatForm').addEventListener('submit', async (e) => { e.preventDefault(); const t = $('lobbyChatIn').value.trim(); if (!t) return; $('lobbyChatIn').value = ''; await C.act('chat', { text: t }); });
    $('lobbyBots').addEventListener('toggle', (e) => { if (e.target.classList.contains('botdrop')) L.botsOpen = e.target.open; }, true); // Auf-/Zuklappen merken, auch wenn die Liste neu gezeichnet wird
    $('leaveBtn').addEventListener('click', () => C.leave());
    // Handy: Griff oben an der Spalte zieht die Lobby nach unten (grösseres Spielfeld) oder nach oben
    const grab = $('lbGrab'); let gd = null, raf = 0;
    grab.addEventListener('pointerdown', (e) => { gd = { y: e.clientY, h: $('lobbyPreview').getBoundingClientRect().height }; grab.setPointerCapture(e.pointerId); e.preventDefault(); });
    grab.addEventListener('pointermove', (e) => {
      if (!gd) return;
      const h = Math.max(120, Math.min(innerHeight - 96, gd.h + e.clientY - gd.y));
      $('lobby').style.setProperty('--pv', Math.round(h) + 'px');
      if (!raf) raf = requestAnimationFrame(() => { raf = 0; dispatchEvent(new Event('resize')); });
    });
    const gend = () => { gd = null; };
    grab.addEventListener('pointerup', gend); grab.addEventListener('pointercancel', gend);
  }
  // Dasselbe Panel im Dialog „Spiel ändern“ (ohne Spielfeld-Einstellungen)
  function mountPanel(box) {
    ovr.clear(); patch = {}; clearTimeout(flushT);
    sbox = box; box.innerHTML = panelHTML(true); onSettingsEvents(box);
    const v = C.view(); if (v) syncSettings(v.settings, true);
  }
  function unmountPanel() { sbox = null; ovr.clear(); lastSettings = null; }
  const syncPanel = (s) => { if (sbox && sbox.isConnected) syncSettings(s); };
  const resetLocal = () => { ovr.clear(); patch = {}; clearTimeout(flushT); lastSettings = null; $('lobbySettings').replaceChildren(); };

  root.Lobby = {
    init(ctx) { C = ctx; initLogin(); initLobby(); },
    mountPanel, unmountPanel, syncPanel, loginShown, setNotice, renderLobby, summaryHTML, deviations, deviationsHTML, resetLocal, VNAME,
  };
})(typeof self !== 'undefined' ? self : this);
