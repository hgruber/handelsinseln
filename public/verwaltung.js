// verwaltung.js – Verwaltungsseite: Partien, Abschlussberichte und Spielerpässe ansehen und löschen,
// Spielerpässe zusammenlegen.
// Zugang nur mit einem freigeschalteten Spielerpass (Hilfsprogramm `admin hinzu`). Der Pass bleibt im Browser;
// an den Server geht nur die Personen-ID (person.js). Hier wird nie ein neuer Pass angelegt.
(function (root) {
  'use strict';
  const $ = (id) => document.getElementById(id);
  const esc = (s) => String(s == null ? '' : s).replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
  const COL = (root.Art && root.Art.COLORS) || {};
  const VNAME = { klassisch: 'Klassisch', nebel: 'Nebelinseln', inseln: 'Vier Heimatinseln', archipel: 'Archipel' };
  const TABS = ['partien', 'berichte', 'passe'];

  const st = {
    id: null, data: null, skew: 0, busy: false,
    tab: TABS.includes(location.hash.slice(1)) ? location.hash.slice(1) : 'partien',
    q: '', filter: { partien: 'alle', berichte: 'alle', passe: 'alle' },
  };

  // ---------------------------------------------------------------- Hilfen
  function toast(msg, kind) {
    const t = document.createElement('div');
    t.className = 'toast ' + (kind || 'err'); t.textContent = msg;
    const box = $('toasts'); box.appendChild(t);
    while (box.children.length > 3) box.firstChild.remove();
    setTimeout(() => { t.classList.add('out'); setTimeout(() => t.remove(), 400); }, 4200);
  }
  async function post(url, body) {
    try {
      const r = await fetch(url, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) });
      let j = {}; try { j = await r.json(); } catch (_) { /* leer */ }
      if (!r.ok && !j.error) j.error = 'Fehler (HTTP ' + r.status + ')';
      j.status = r.status;
      return j;
    } catch (e) { return { error: 'Keine Verbindung zum Server.', status: 0 }; }
  }
  const now = () => Date.now() + st.skew; // Serverzeit, damit „vor 5 Min.“ auch bei falsch gehender Geräteuhr stimmt
  const ms = (t) => (t == null ? null : typeof t === 'number' ? t : Date.parse(t) || null);
  const rtf = new Intl.RelativeTimeFormat('de', { numeric: 'auto' });
  // Relativ für die letzten/nächsten zwei Wochen, sonst als Datum.
  function rel(t) {
    t = ms(t); if (t == null) return '–';
    const d = t - now(), a = Math.abs(d), M = 60e3, H = 60 * M, D = 24 * H;
    if (a < M) return d < 0 ? 'gerade eben' : 'gleich';
    if (a < H) return rtf.format(Math.round(d / M), 'minute');
    if (a < D) return rtf.format(Math.round(d / H), 'hour');
    if (a < 14 * D) return rtf.format(Math.round(d / D), 'day');
    return 'am ' + datum(t);
  }
  const datum = (t) => new Date(ms(t)).toLocaleDateString('de-DE', { day: '2-digit', month: '2-digit', year: 'numeric' });
  const voll = (t) => (ms(t) == null ? '' : new Date(ms(t)).toLocaleString('de-DE', { dateStyle: 'medium', timeStyle: 'short' }));
  const zeit = (t) => '<time datetime="' + esc(new Date(ms(t)).toISOString()) + '" title="' + esc(voll(t)) + '">' + esc(rel(t)) + '</time>';
  const plural = (n, eins, mehr) => n + ' ' + (n === 1 ? eins : mehr);

  // ---------------------------------------------------------------- Zustände ohne Liste
  function zustand(text, retry) {
    $('vwApp').hidden = true;
    $('vwState').hidden = false;
    $('vwStateText').innerHTML = text;
    $('vwRetry').hidden = !retry;
  }

  async function start() {
    const pass = root.Person && root.Person.getPass();
    if (!pass) {
      zustand('Auf diesem Gerät ist kein Spielerpass hinterlegt. Gib im Spiel unter <b>„Ich habe einen Spielerpass“</b> deinen freigeschalteten Pass ein und öffne die Verwaltung danach erneut.');
      return;
    }
    if (!root.isSecureContext || !root.crypto || !root.crypto.subtle) {
      zustand('Die Verwaltung braucht eine sichere Verbindung (HTTPS oder localhost), damit der Browser die Personen-ID aus deinem Spielerpass berechnen kann.');
      return;
    }
    st.id = await root.Person.personId(pass);
    if (!st.id) { zustand('Der Server ist gerade nicht erreichbar.', true); return; }
    await load();
  }

  async function load() {
    if (st.busy) return;
    st.busy = true; $('vwReload').classList.add('dis'); $('vwReload').setAttribute('aria-busy', 'true');
    const r = await post('/api/admin', { personId: st.id });
    st.busy = false; $('vwReload').classList.remove('dis'); $('vwReload').removeAttribute('aria-busy');
    if (r.status === 403) {
      zustand('Dein Spielerpass ist für die Verwaltung nicht freigeschaltet. Freischalten lässt er sich nur auf dem Server mit dem Hilfsprogramm <code>admin hinzu</code>.');
      return;
    }
    if (r.error) {
      if (st.data) { toast(r.error, 'err'); return; } // Liste bleibt stehen
      zustand(esc(r.error), true); return;
    }
    st.data = r;
    st.skew = r.jetzt ? r.jetzt - Date.now() : 0;
    $('vwState').hidden = true;
    $('vwApp').hidden = false;
    $('vwStand').textContent = 'Stand ' + new Date(now()).toLocaleTimeString('de-DE', { hour: '2-digit', minute: '2-digit', second: '2-digit' });
    render();
  }

  // ---------------------------------------------------------------- Partien
  function partieArt(p) {
    if (p.phase === 'ended') return 'beendet';
    if (p.paused) return 'pausiert';
    if (p.phase === 'lobby') return 'lobby';
    return 'laufend';
  }
  const ART_TXT = { laufend: 'Läuft', lobby: 'Lobby', pausiert: 'Pausiert', beendet: 'Beendet' };
  const ART_ORDER = { laufend: 0, lobby: 1, pausiert: 2, beendet: 3 };

  function spieler(q, extra) {
    const hex = COL[q.color] || '#8a93a6';
    const cls = ['vw-pl', q.bot ? 'bot' : '', q.left ? 'left' : '', q.connected === false && !q.bot && !q.left ? 'off' : ''].filter(Boolean).join(' ');
    const tip = [q.bot ? 'Bot' : '', q.left ? 'hat verlassen' : '', q.connected === false && !q.bot && !q.left ? 'nicht verbunden' : '', q.pass ? 'mit Spielerpass' : ''].filter(Boolean).join(', ');
    const av = q.avatar ? '<img src="/img/av/' + encodeURIComponent(q.avatar) + '.webp" alt="" loading="lazy" draggable="false">' : '<i></i>';
    return '<span class="' + cls + '" style="--pc:' + hex + '"' + (tip ? ' title="' + esc(tip) + '"' : '') + '>' + av +
      '<span>' + esc(q.name) + '</span>' + (q.bot ? '<em>Bot</em>' : '') + (extra || '') + '</span>';
  }

  function partieZeile(p) {
    const art = partieArt(p);
    const fakten = [
      VNAME[p.variant] || p.variant || '',
      p.host ? 'Spielleiter ' + esc(p.host) : '',
      p.rounds != null && art !== 'lobby' ? plural(p.rounds, 'Runde', 'Runden') : '',
      p.table ? 'Spieltisch' : '',
      p.watchers ? plural(p.watchers, 'Zuschauer', 'Zuschauer') : '',
      p.closed && art === 'lobby' ? 'geschlossen' : '',
    ].filter(Boolean).join(' · ');
    const wann = art === 'pausiert' && p.pausedAt ? 'pausiert ' + zeit(p.pausedAt)
      : p.startedAt ? 'gestartet ' + zeit(p.startedAt) : 'eröffnet ' + zeit(p.createdAt);
    const leer = !(p.players || []).length;
    return '<article class="vw-row" data-art="' + art + '">' +
      '<div class="vw-main">' +
      '<div class="vw-title"><span class="vw-tag ' + art + '">' + ART_TXT[art] + '</span><b title="Partie ' + esc(p.id) + '">' + esc(p.name || p.id) + '</b></div>' +
      '<div class="vw-meta">' + fakten + (fakten ? ' · ' : '') + wann + '</div>' +
      '<div class="vw-pls">' + (leer ? '<span class="vw-none">Keine Spieler</span>' : p.players.map((q) => spieler(q)).join('')) + '</div>' +
      '</div>' +
      delKnopf('partie', p.id, p.name || p.id) +
      '</article>';
  }

  // ---------------------------------------------------------------- Abschlussberichte
  const ERG_TXT = { sieg: 'Sieg', beendet: 'Beendet', abgebrochen: 'Abgebrochen' };
  function berichtZeile(b) {
    const P = (b.players || []).slice().sort((x, y) => (y.vp || 0) - (x.vp || 0));
    const erg = b.result === 'sieg' ? 'sieg' : b.result === 'abgebrochen' ? 'abgebrochen' : 'beendet';
    const titel = erg === 'sieg' && b.winner ? 'Sieg: ' + b.winner : ERG_TXT[erg] + (b.reason ? ' – ' + b.reason : '');
    const fakten = [
      VNAME[b.variant] || b.variant || '',
      b.rounds != null ? plural(b.rounds, 'Runde', 'Runden') : '',
      b.minutes != null ? b.minutes + ' Min.' : '',
      b.startedAt ? 'gestartet ' + esc(voll(b.startedAt)) : '',
    ].filter(Boolean).join(' · ');
    return '<article class="vw-row" data-art="' + erg + '">' +
      '<div class="vw-main">' +
      '<div class="vw-title"><span class="vw-tag ' + erg + '">' + ERG_TXT[erg] + '</span><b>' + esc(titel) + '</b>' +
      '<span class="vw-when">' + (b.endedAt ? zeit(b.endedAt) : '') + '</span></div>' +
      '<div class="vw-meta">' + fakten + (b.game ? ' · <span class="vw-mono" title="Raum">' + esc(b.game) + '</span>' : '') + '</div>' +
      '<div class="vw-pls">' + P.map((q) => spieler({ name: q.name, color: q.color, bot: q.kind === 'bot', pass: q.pass },
        '<b class="vw-vp">' + (q.vp || 0) + '</b>')).join('') + '</div>' +
      '</div>' +
      delKnopf('bericht', b.key, titel) +
      '</article>';
  }

  // ---------------------------------------------------------------- Spielerpässe
  const BALD = 7 * 24 * 3600e3;
  function passZeile(p) {
    const zahlen = [
      p.laufend ? '<span class="vw-num run">' + p.laufend + ' laufend</span>' : '',
      p.pausiert ? '<span class="vw-num pause">' + p.pausiert + ' pausiert</span>' : '',
      p.beendet ? '<span class="vw-num">' + p.beendet + ' beendet</span>' : '',
    ].filter(Boolean).join('') || '<span class="vw-none">Keine Partien</span>';
    const bald = p.bis != null && p.bis - now() < BALD;
    const fakten = [
      p.erst != null ? 'angelegt ' + zeit(p.erst) : '',
      p.zuletzt != null ? 'zuletzt ' + zeit(p.zuletzt) : 'nicht im Register',
      p.bis != null ? '<span class="' + (bald ? 'vw-warn' : '') + '" title="Ohne Nutzung wird der Pass dann samt seinen Partien gelöscht.">verfällt ' + zeit(p.bis) + '</span>' : '',
    ].filter(Boolean).join(' · ');
    const marken = (p.du ? '<span class="vw-tag du">Du</span>' : '') + (p.admin ? '<span class="vw-tag admin">Verwaltung</span>' : '');
    const geschuetzt = p.admin || p.du;
    return '<article class="vw-row vw-pass" data-art="pass">' + passAv(p) +
      '<div class="vw-main">' +
      '<div class="vw-title">' + passName(p) + marken + '</div>' +
      '<div class="vw-meta"><span class="vw-pid"><span class="vw-key" aria-hidden="true">' + KEY + '</span><span class="vw-mono" title="Gekürzte Personen-ID">' + esc(p.id) + '</span></span>' +
      ((p.namen || []).length ? ' · als ' + p.namen.map(esc).join(', ') : '') + '</div>' +
      '<div class="vw-meta">' + fakten + '</div>' +
      '<div class="vw-nums">' + zahlen + '</div>' +
      '</div>' +
      (geschuetzt ? '<span class="vw-lock" title="Pässe der Verwaltung lassen sich nur mit dem Hilfsprogramm entfernen.">nur Hilfsprogramm</span>'
        : '<div class="vw-acts"><button type="button" class="vw-merge" data-merge="' + esc(p.id) + '" title="Partien dieses Passes einem anderen Pass zuordnen" aria-label="Pass ' + esc(p.id) + ' mit einem anderen zusammenlegen">' + MERGE + '<span>Zusammenlegen</span></button>' +
          delKnopf('pass', p.id, 'Pass ' + p.id) + '</div>') +
      '</article>';
  }

  // Avatar mit Farbring (wie .vw-pl, nur groß); ohne Bild die Initiale, ohne Namen das Schlüssel-Symbol.
  function passAv(p, klein) {
    const inhalt = p.avatar ? '<img src="/img/av/' + encodeURIComponent(p.avatar) + '.webp" alt="" loading="lazy" draggable="false">'
      : p.name ? esc([...p.name.trim()][0] || '').toUpperCase() : KEY;
    return '<span class="vw-av' + (klein ? ' klein' : '') + '" style="--pc:' + (COL[p.color] || '#8a93a6') + '" aria-hidden="true">' + inhalt + '</span>';
  }
  const passName = (p) => (p.name ? '<b class="vw-pname">' + esc(p.name) + '</b>' : '<b class="vw-pname unb" title="Personen-ID ' + esc(p.id) + '">Unbekannt</b>');
  const KEY = '<svg viewBox="0 0 24 24" width="16" height="16"><circle cx="8" cy="12" r="4" fill="none" stroke="currentColor" stroke-width="2.2"/><path d="M12,12 H21 M18,12 V15 M15,12 V14" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round"/></svg>';
  const MERGE = '<svg viewBox="0 0 24 24" width="15" height="15" aria-hidden="true"><path d="M5,5 C5,12 12,12 12,16 V20 M19,5 C19,12 12,12 12,16 M9,17 L12,20 L15,17" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/></svg>';
  const BIN = '<svg viewBox="0 0 24 24" width="15" height="15" aria-hidden="true"><path d="M4,7 H20 M9,7 V4.5 H15 V7 M6.5,7 L7.5,20 H16.5 L17.5,7 M10,11 V16 M14,11 V16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/></svg>';
  function delKnopf(art, ziel, name) {
    return '<button type="button" class="vw-del" data-del="' + art + '" data-ziel="' + esc(ziel) + '" data-name="' + esc(name) + '" aria-label="' + esc(name) + ' löschen">' + BIN + '<span>Löschen</span></button>';
  }

  // ---------------------------------------------------------------- Filter, Suche, Darstellung
  const FILTER = {
    partien: [['alle', 'Alle', () => true], ['laufend', 'Laufend', (p) => partieArt(p) === 'laufend'], ['lobby', 'Lobby', (p) => partieArt(p) === 'lobby'],
      ['pausiert', 'Pausiert', (p) => partieArt(p) === 'pausiert'], ['beendet', 'Beendet', (p) => partieArt(p) === 'beendet']],
    berichte: [['alle', 'Alle', () => true], ['sieg', 'Mit Sieger', (b) => b.result === 'sieg'], ['beendet', 'Beendet', (b) => b.result !== 'sieg' && b.result !== 'abgebrochen'],
      ['abgebrochen', 'Abgebrochen', (b) => b.result === 'abgebrochen']],
    passe: [['alle', 'Alle', () => true], ['aktiv', 'Mit offener Partie', (p) => p.laufend + p.pausiert > 0], ['bald', 'Bald gelöscht', (p) => p.bis != null && p.bis - now() < BALD],
      ['verwaltung', 'Verwaltung', (p) => p.admin]],
  };
  const SUCHTEXT = {
    partien: (p) => [p.name, p.id, p.host, VNAME[p.variant], ART_TXT[partieArt(p)], ...(p.players || []).map((q) => q.name)],
    berichte: (b) => [b.game, b.winner, b.reason, ERG_TXT[b.result], VNAME[b.variant], b.endedAt && datum(b.endedAt), ...(b.players || []).map((q) => q.name)],
    passe: (p) => [p.id, p.name, ...(p.namen || [])],
  };
  function liste(tab) {
    const d = st.data || {};
    if (tab === 'partien') return (d.partien || []).slice().sort((a, b) => ART_ORDER[partieArt(a)] - ART_ORDER[partieArt(b)] || (b.createdAt || 0) - (a.createdAt || 0));
    if (tab === 'berichte') return d.berichte || [];
    return (d.passe || []).slice().sort((a, b) => (b.du - a.du) || (b.zuletzt || 0) - (a.zuletzt || 0));
  }

  function render() {
    const tab = st.tab;
    $('cntPartien').textContent = (st.data.partien || []).length;
    $('cntBerichte').textContent = (st.data.berichte || []).length;
    $('cntPasse').textContent = (st.data.passe || []).length;
    document.querySelectorAll('.vw-tabs [data-tab]').forEach((b) => {
      const on = b.dataset.tab === tab;
      b.classList.toggle('on', on); b.setAttribute('aria-selected', String(on)); b.tabIndex = on ? 0 : -1;
    });
    const alle = liste(tab);
    const f = FILTER[tab];
    if (!f.some((x) => x[0] === st.filter[tab])) st.filter[tab] = 'alle';
    // Filter ohne Treffer bleiben verborgen (außer dem gewählten), damit die Leiste kurz bleibt.
    $('vwChips').innerHTML = f.map(([id, txt, ok]) => {
      const n = alle.filter(ok).length, on = st.filter[tab] === id;
      if (!n && !on && id !== 'alle') return '';
      return '<button type="button" class="vw-chip' + (on ? ' on' : '') + '" data-f="' + id + '" aria-pressed="' + on + '">' + txt + ' <span>' + n + '</span></button>';
    }).join('');
    const ok = f.find((x) => x[0] === st.filter[tab])[2];
    const q = st.q.trim().toLowerCase();
    const rows = alle.filter(ok).filter((x) => !q || SUCHTEXT[tab](x).filter(Boolean).join(' ').toLowerCase().includes(q));
    const zeile = tab === 'partien' ? partieZeile : tab === 'berichte' ? berichtZeile : passZeile;
    let html = rows.map(zeile).join('');
    if (!html) {
      html = '<p class="vw-empty">' + (alle.length
        ? 'Keine Treffer für diese Auswahl.'
        : { partien: 'Gerade gibt es keine Partien auf dem Server.', berichte: 'Noch keine Abschlussberichte.', passe: 'Der Server kennt noch keine Spielerpässe.' }[tab]) + '</p>';
    }
    $('vwList').innerHTML = html;
  }

  // ---------------------------------------------------------------- Löschen mit Bestätigung
  const FOLGEN = {
    partie: (n) => ['Partie löschen?', '„' + n + '“ wird sofort beendet und entfernt – ohne Abschlussbericht. Alle Geräte in dieser Partie verlieren die Verbindung.'],
    bericht: (n) => ['Abschlussbericht löschen?', 'Der Bericht „' + n + '“ verschwindet aus der Übersicht und aus „Meine Partien“ aller Beteiligten.'],
    pass: (n) => ['Spielerpass löschen?', n + ' wird vom Server entfernt. Seine pausierten Partien werden gelöscht; aus laufenden Partien und Abschlussberichten wird er gelöst.'],
  };
  let dlg = null;
  // Rückfrage: `inhalt` ist das HTML im Fenster, `wert` liefert beim Bestätigen das Ergebnis (sonst false).
  function dialog(inhalt, wert) {
    return new Promise((resolve) => {
      const back = document.activeElement;
      $('vwDlg').innerHTML = '<div class="mback" data-d="back"><div class="modal glass vw-confirm" role="alertdialog" aria-modal="true" aria-labelledby="vwDlgT" aria-describedby="vwDlgX">' + inhalt + '</div></div>';
      const fertig = (ja) => {
        if (!dlg) return;
        const val = ja ? wert() : false;
        dlg = null; $('vwDlg').replaceChildren();
        if (back && back.isConnected) back.focus();
        resolve(val);
      };
      dlg = { fertig };
      $('vwDlg').querySelector('[data-d=no]').focus(); // gefahrloser Knopf hat den Fokus
    });
  }
  function bestaetigen(art, name) {
    const [titel, text] = FOLGEN[art](name);
    return dialog('<h2 id="vwDlgT">' + esc(titel) + '</h2><p class="lead" id="vwDlgX">' + esc(text) + '</p>' +
      '<p class="vw-irrev">Das lässt sich nicht rückgängig machen.</p>' +
      '<div class="mact"><button type="button" class="btn ghostb" data-d="no">Abbrechen</button><button type="button" class="btn red" data-d="yes">Endgültig löschen</button></div>', () => true);
  }
  $('vwDlg').addEventListener('click', (e) => {
    if (!dlg) return;
    if (e.target.dataset.d === 'back') { dlg.fertig(false); return; }
    const b = e.target.closest('[data-d]'); if (b && !b.disabled) dlg.fertig(b.dataset.d === 'yes');
  });
  $('vwDlg').addEventListener('change', () => { // erst mit gewähltem Ziel lässt sich zusammenlegen
    const ok = $('vwDlg').querySelector('[data-d=yes]');
    if (ok) ok.disabled = !$('vwDlg').querySelector('input:checked');
  });
  document.addEventListener('keydown', (e) => {
    if (!dlg) return;
    if (e.key === 'Escape') { e.preventDefault(); dlg.fertig(false); return; }
    if (e.key === 'Tab') {
      // Fokus bleibt im Fenster; von einer Radiogruppe nur das gewählte (oder erste) Feld.
      const r = $('vwDlg').querySelector('input:checked') || $('vwDlg').querySelector('input');
      const bs = [...$('vwDlg').querySelectorAll('button:not(:disabled), input')].filter((x) => x.tagName !== 'INPUT' || x === r);
      const i = bs.indexOf(document.activeElement);
      e.preventDefault(); bs[(i + (e.shiftKey ? bs.length - 1 : 1)) % bs.length].focus();
    }
  });

  async function loeschen(btn) {
    const { del: art, ziel, name } = btn.dataset;
    if (!(await bestaetigen(art, name))) return;
    btn.classList.add('dis');
    const r = await post('/api/admin/loeschen', { personId: st.id, art, ziel });
    if (r.status === 403) { await load(); return; }
    if (r.error) { btn.classList.remove('dis'); toast(r.error, 'err'); return; }
    const extra = art === 'pass' && r.partien ? ' (' + plural(r.partien, 'Partie', 'Partien') + ' entfernt)' : '';
    toast({ partie: 'Partie gelöscht.', bericht: 'Abschlussbericht gelöscht.', pass: 'Spielerpass gelöscht' + extra + '.' }[art], 'ok');
    await load();
  }

  // ---------------------------------------------------------------- Pässe zusammenlegen
  // Hat jemand früher mit einem anderen Pass gespielt, gehen dessen Partien auf den gewählten Pass über.
  // Vorschläge: Pässe mit einem gemeinsamen Namen zuerst; nur dann ist einer vorausgewählt.
  function zielWaehlen(alt) {
    const namen = new Set((alt.namen || []).map((n) => n.toLowerCase()));
    const gleich = (p) => (p.namen || []).some((n) => namen.has(n.toLowerCase()));
    const kand = (st.data.passe || []).filter((p) => p.id !== alt.id)
      .sort((a, b) => (gleich(b) - gleich(a)) || (b.du - a.du) || (b.zuletzt || 0) - (a.zuletzt || 0));
    const vor = kand.length && gleich(kand[0]) ? kand[0].id : null;
    const offen = alt.laufend + alt.pausiert, als = (alt.namen || []).length ? ' (als ' + alt.namen.join(', ') + ')' : '';
    const zeile = (p) => {
      const n = [p.laufend + p.pausiert ? plural(p.laufend + p.pausiert, 'offene', 'offene') : '', p.beendet ? p.beendet + ' beendet' : ''].filter(Boolean).join(', ');
      return '<label class="vw-ziel"><input type="radio" name="vwZiel" value="' + esc(p.id) + '"' + (p.id === vor ? ' checked' : '') + '>' + passAv(p, true) +
        '<span>' + passName(p) + '<b class="vw-mono">' + esc(p.id) + '</b>' + (p.du ? '<span class="vw-tag du">Du</span>' : '') + (p.admin ? '<span class="vw-tag admin">Verwaltung</span>' : '') +
        (gleich(p) ? '<span class="vw-tag gleich">gleicher Name</span>' : '') +
        '<small>' + esc([(p.namen || []).length ? 'als ' + p.namen.join(', ') : '', n || 'keine Partien', p.zuletzt != null ? 'zuletzt ' + rel(p.zuletzt) : ''].filter(Boolean).join(' · ')) + '</small></span></label>';
    };
    const text = 'Die ' + plural(offen + alt.beendet, 'Partie', 'Partien') + ' von Pass ' + alt.id + als +
      ' gehen auf den gewählten Pass über. Pass ' + alt.id + ' wird danach vom Server entfernt.';
    return dialog('<h2 id="vwDlgT">Spielerpass zusammenlegen</h2><p class="lead" id="vwDlgX">' + esc(text) + '</p>' +
      (kand.length ? '<div class="vw-ziele" role="radiogroup" aria-label="Neuer Spielerpass">' + kand.map(zeile).join('') + '</div>'
        : '<p class="vw-none">Es gibt keinen anderen Spielerpass.</p>') +
      '<p class="vw-irrev">Das lässt sich nicht rückgängig machen.</p>' +
      '<div class="mact"><button type="button" class="btn ghostb" data-d="no">Abbrechen</button><button type="button" class="btn gold" data-d="yes"' + (vor ? '' : ' disabled') + '>Zusammenlegen</button></div>',
    () => { const r = $('vwDlg').querySelector('input:checked'); return r ? r.value : false; });
  }

  async function zusammenlegen(btn) {
    const alt = (st.data.passe || []).find((p) => p.id === btn.dataset.merge); if (!alt) return;
    const nach = await zielWaehlen(alt); if (!nach) return;
    btn.classList.add('dis');
    const r = await post('/api/admin/zusammenlegen', { personId: st.id, von: alt.id, nach });
    if (r.status === 403) { await load(); return; }
    if (r.error) { btn.classList.remove('dis'); toast(r.error, 'err'); return; }
    const n = (r.plaetze || 0) + (r.berichte || 0);
    toast('Zusammengelegt: ' + (n ? plural(n, 'Partie', 'Partien') + ' gehören jetzt Pass ' + nach : 'Pass ' + alt.id + ' entfernt') + '.', 'ok');
    await load();
  }

  // ---------------------------------------------------------------- Ereignisse
  $('vwReload').addEventListener('click', () => load());
  $('vwRetry').addEventListener('click', () => start());
  const tabs = document.querySelector('.vw-tabs');
  tabs.addEventListener('click', (e) => {
    const b = e.target.closest('[data-tab]'); if (!b || !st.data) return;
    st.tab = b.dataset.tab; history.replaceState(null, '', '#' + st.tab); render();
  });
  tabs.addEventListener('keydown', (e) => { // Pfeiltasten wechseln die Reiter
    if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight') return;
    const i = TABS.indexOf(st.tab), n = TABS[(i + (e.key === 'ArrowRight' ? 1 : TABS.length - 1)) % TABS.length];
    st.tab = n; history.replaceState(null, '', '#' + n); render();
    tabs.querySelector('[data-tab=' + n + ']').focus();
  });
  $('vwChips').addEventListener('click', (e) => {
    const b = e.target.closest('[data-f]'); if (!b) return;
    st.filter[st.tab] = b.dataset.f; render();
  });
  $('vwQ').addEventListener('input', () => { st.q = $('vwQ').value; if (st.data) render(); });
  $('vwList').addEventListener('click', (e) => {
    const b = e.target.closest('[data-del]');
    if (b && !b.classList.contains('dis')) loeschen(b);
    const m = e.target.closest('[data-merge]');
    if (m && !m.classList.contains('dis')) zusammenlegen(m);
  });

  start();
})(window);
