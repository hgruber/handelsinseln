#!/usr/bin/env python3
"""Verwaltungsseite im echten Browser:
ohne Pass und ohne Freischaltung freundlicher Hinweis; nach `admin hinzu` Partien, Abschlussberichte und
Spielerpässe; Löschen nur nach Bestätigung (Abbrechen lässt alles stehen); eigener Pass ohne Löschknopf;
Zusammenlegen eines alten Passes mit einem neuen (gleicher Name ist vorausgewählt);
im Spielerpass-Fenster erscheint der Eintrag „Verwaltung“ nur für freigeschaltete Pässe.
Aufruf: python3 tests/browser_verwaltung.py"""
import hashlib, hmac, json, os, subprocess, tempfile, time
from playwright.sync_api import sync_playwright
from lib import ROOT, check, finish, get_json, poster, problems, shots, start_server, wait_until

SHOTS = shots('verwaltung')
DATA = tempfile.mkdtemp(prefix='handelsinseln-verwaltung-')
ADMIN = os.path.join(ROOT, 'rust', 'target', 'release', 'admin')
PASS = 'anker boje kompass segel'
FREMD = 'nebel insel hafen welle'
NEU = 'kompass karte riff bucht'
server, BASE = start_server(GRACE_MS=120000, TICK_MS=300, DATA_DIR=DATA)  # Lobby ohne Verbindung bleibt stehen
post = poster(BASE)
try:
    sid = get_json(BASE, '/api/config')['serverId']
    pid = lambda p: hmac.new(p.encode(), sid.encode(), hashlib.sha256).hexdigest()

    # --- Daten: eine Lobby, eine laufende Partie mit Bot, ein Abschlussbericht mit fremdem Pass
    lob = post('/api/join', {'create': True, 'name': 'Lotte', 'color': 'blau', 'avatar': None})
    run = post('/api/join', {'create': True, 'name': 'Rudi', 'color': 'rot'})
    check(post('/api/act', {'token': run['token'], 'type': 'add_bot', 'kind': 'baumeister'}).get('ok'), 'Bot hinzugefügt')
    check(post('/api/act', {'token': run['token'], 'type': 'start'}).get('ok'), 'Partie gestartet')
    check(post('/api/person/link', {'token': run['token'], 'personId': pid(FREMD)}).get('ok'), 'fremder Pass verknüpft')
    lob2 = post('/api/join', {'create': True, 'name': 'Ada', 'color': 'gruen'})
    check(post('/api/person/link', {'token': lob2['token'], 'personId': pid(PASS)}).get('ok'), 'eigener Pass verknüpft')
    ended = time.strftime('%Y-%m-%dT%H:%M:%SZ', time.gmtime())
    rec = {'room': 'archiv-1', 'version': '1.0.0', 'startedAt': ended, 'endedAt': ended, 'minutes': 42, 'rounds': 6,
           'result': 'sieg', 'reason': None, 'winner': 'Hanna', 'settings': {'variant': 'klassisch'},
           'players': [{'name': 'Hanna', 'color': 'rot', 'kind': 'mensch', 'vp': 10, 'personId': pid(FREMD)},
                       {'name': 'Bert', 'color': 'blau', 'kind': 'bot', 'vp': 7}]}
    with open(os.path.join(DATA, 'partien.jsonl'), 'a', encoding='utf-8') as f:
        f.write(json.dumps(rec) + '\n')

    with sync_playwright() as p:
        b = p.chromium.launch()

        def newpage(pass_=None, width=1280, height=860):
            ctx = b.new_context(viewport={'width': width, 'height': height})
            if pass_:
                ctx.add_init_script(f"localStorage.setItem('handelsinseln.pass', {json.dumps(pass_)})")
            pg = ctx.new_page()
            pg.on('pageerror', lambda e: problems.append(f'pageerror: {e}'))
            pg.on('console', lambda m: m.type == 'error' and 'Failed to load resource' not in m.text and problems.append(f'console: {m.text}'))
            pg.on('response', lambda r: r.status >= 400 and r.status not in (400, 401, 403) and '/img/' not in r.url and problems.append(f'HTTP {r.status} {r.url}'))
            return pg

        # --- Ohne Pass
        pg = newpage()
        pg.goto(BASE + '/verwaltung.html')
        pg.wait_for_selector('#vwState:not([hidden])', timeout=4000)
        check('kein Spielerpass' in pg.locator('#vwStateText').inner_text(), 'ohne Pass: Hinweis')
        check(pg.evaluate("localStorage.getItem('handelsinseln.pass')") is None, 'die Seite legt keinen Pass an')
        check(pg.locator('#vwState a[href="/"]').count() == 1, 'Link zurück zum Spiel')

        # --- Pass ohne Freischaltung
        pg = newpage(PASS)
        pg.goto(BASE + '/verwaltung.html')
        pg.wait_for_selector('#vwState:not([hidden])', timeout=4000)
        check('nicht freigeschaltet' in pg.locator('#vwStateText').inner_text(), 'ohne Freischaltung: Zugang verweigert')
        check(pg.locator('#vwApp').is_hidden(), 'keine Listen ohne Freischaltung')
        pg.wait_for_timeout(700)  # Karte ist eingeblendet
        pg.screenshot(path=f'{SHOTS}/00-verweigert.png')
        pg.goto(BASE + '/')
        pg.wait_for_function('!!window.Person')
        pg.evaluate("localStorage.setItem('handelsinseln.passAktiv', '1'); Person.dialog()")
        pg.wait_for_selector('.passbox .passwords', timeout=4000)
        time.sleep(0.6)
        check(pg.locator('.passbox .padmin').is_hidden(), 'Spielerpass-Fenster: kein Eintrag „Verwaltung“ ohne Freischaltung')

        # --- Freischalten (Hilfsprogramm) und neu laden
        out = subprocess.run([ADMIN, 'hinzu', PASS, 'Test'], env=dict(os.environ, DATA_DIR=DATA), capture_output=True, text=True)
        check(out.returncode == 0 and 'Freigeschaltet' in out.stdout, 'admin hinzu schaltet frei')
        pg.evaluate("Person.close()")
        pg.reload()
        pg.wait_for_function('!!window.Person')
        pg.evaluate("Person.dialog()")
        ok = wait_until(lambda: pg.locator('.passbox .padmin').is_visible(), timeout=4000)
        check(ok, 'Spielerpass-Fenster zeigt „Verwaltung“')
        check(pg.locator('.passbox .padmin a').get_attribute('href') == '/verwaltung.html', '„Verwaltung“ verweist auf die Seite')
        pg.locator('.passbox .padmin a').click()
        pg.wait_for_selector('#vwApp:not([hidden])', timeout=6000)
        check(True, 'Verwaltung aus dem Spielerpass geöffnet')

        # --- Partien
        check(pg.locator('#cntPartien').inner_text() == '3', 'Zähler Partien')
        check(pg.locator('#cntBerichte').inner_text() == '1', 'Zähler Abschlussberichte')
        check(pg.locator('.vw-row').count() == 3, 'drei Partien gelistet')
        check(pg.locator('.vw-tag.laufend').count() == 1 and pg.locator('.vw-tag.lobby').count() == 2, 'Lobby und laufende Partie erkennbar')
        check('Bot' in pg.locator('.vw-row').first.inner_text(), 'Bot in der laufenden Partie markiert')
        pg.screenshot(path=f'{SHOTS}/01-partien.png', full_page=True)

        pg.click('.vw-chip[data-f=lobby]')
        check(pg.locator('.vw-row').count() == 2, 'Filter Lobby')
        pg.click('.vw-chip[data-f=alle]')
        pg.fill('#vwQ', 'rudi')
        check(pg.locator('.vw-row').count() == 1 and 'Rudi' in pg.locator('.vw-row').inner_text(), 'Suche nach Spielername')
        pg.fill('#vwQ', 'gibtsnicht')
        check(pg.locator('.vw-empty').count() == 1, 'leere Trefferliste mit Hinweis')
        pg.fill('#vwQ', '')

        # --- Löschen: erst Abbrechen, dann bestätigen
        row = pg.locator('.vw-row', has_text='Lotte')
        row.locator('.vw-del').click()
        pg.wait_for_selector('.vw-confirm', timeout=3000)
        check(pg.evaluate("document.activeElement.dataset.d") == 'no', 'Fokus liegt auf Abbrechen')
        pg.wait_for_timeout(450)  # Dialog ist eingeblendet
        pg.screenshot(path=f'{SHOTS}/02-bestaetigen.png')
        pg.keyboard.press('Escape')
        check(pg.locator('.vw-confirm').count() == 0 and pg.locator('.vw-row').count() == 3, 'Escape bricht ab, nichts gelöscht')
        row.locator('.vw-del').click()
        pg.click('.vw-confirm [data-d=yes]')
        ok = wait_until(lambda: pg.locator('.vw-row').count() == 2, timeout=4000)
        check(ok, 'Lobby nach Bestätigung gelöscht')
        check(pg.locator('.toast.ok').count() == 1, 'Rückmeldung als Toast')
        check(post('/api/act', {'token': lob['token'], 'type': 'chat', 'text': 'hallo'}).get('_status') == 401, 'gelöschte Partie ist weg')

        # --- Abschlussberichte
        pg.click('.vw-tabs [data-tab=berichte]')
        check(pg.locator('.vw-row').count() == 1 and 'Sieg: Hanna' in pg.locator('.vw-row').inner_text(), 'Abschlussbericht mit Sieger')
        pg.screenshot(path=f'{SHOTS}/03-berichte.png', full_page=True)

        # --- Spielerpässe: eigener ohne Löschknopf, fremder löschbar; ein neuer Pass von „Hanna“ kommt hinzu
        neu = post('/api/join', {'create': True, 'name': 'Hanna', 'color': 'orange'})
        check(post('/api/person/link', {'token': neu['token'], 'personId': pid(NEU)}).get('ok'), 'neuer Pass verknüpft')
        pg.click('#vwReload')
        wait_until(lambda: pg.locator('#cntPasse').inner_text() == '3', timeout=4000)
        pg.click('.vw-tabs [data-tab=passe]')
        mine = pg.locator('.vw-row', has=pg.locator('.vw-tag.du'))
        check(mine.count() == 1 and mine.locator('.vw-del').count() == 0 and mine.locator('.vw-tag.admin').count() == 1, 'eigener Pass ohne Löschknopf, als Verwaltung markiert')
        other = pg.locator('.vw-row', has_text=pid(FREMD)[:12])
        check(other.count() == 1 and 'Hanna' in other.inner_text(), 'fremder Pass mit Namen')
        pg.screenshot(path=f'{SHOTS}/04-passe.png', full_page=True)
        check(mine.locator('.vw-merge').count() == 0, 'eigener Pass lässt sich nicht als alter Pass zusammenlegen')

        # --- Zusammenlegen: alter Pass (Hanna, Rudi) → neuer Pass (Hanna)
        other.locator('.vw-merge').click()
        pg.wait_for_selector('.vw-confirm .vw-ziele', timeout=3000)
        check(pg.locator('.vw-ziel').count() == 2, 'alle anderen Pässe als Ziel wählbar')
        check(pg.locator('.vw-ziel').first.locator('.vw-tag.gleich').count() == 1, 'Pass mit gleichem Namen steht oben')
        check(pg.locator('.vw-ziel input:checked').get_attribute('value') == pid(NEU)[:12], 'gleicher Name ist vorausgewählt')
        pg.wait_for_timeout(450)
        pg.screenshot(path=f'{SHOTS}/04b-zusammenlegen.png')
        pg.keyboard.press('Escape')
        check(pg.locator('.vw-confirm').count() == 0 and pg.locator('.vw-row', has_text=pid(FREMD)[:12]).count() == 1, 'Escape bricht ab, nichts zusammengelegt')
        other.locator('.vw-merge').click()
        pg.click('.vw-confirm [data-d=yes]')
        ok = wait_until(lambda: pg.locator('.vw-row', has_text=pid(FREMD)[:12]).count() == 0, timeout=4000)
        check(ok, 'alter Pass nach dem Zusammenlegen verschwunden')
        check(pg.locator('.toast.ok', has_text='Zusammengelegt').count() == 1, 'Rückmeldung zum Zusammenlegen')
        neurow = pg.locator('.vw-row', has_text=pid(NEU)[:12])
        check('2 laufend' in neurow.inner_text() and '1 beendet' in neurow.inner_text(), 'neuer Pass hat alle Partien')
        check(len(post('/api/person', {'personId': pid(FREMD)}).get('partien', [])) == 0, 'alter Pass findet keine Partien mehr')

        neurow.locator('.vw-del').click()
        pg.click('.vw-confirm [data-d=yes]')
        ok = wait_until(lambda: pg.locator('.vw-row', has_text=pid(NEU)[:12]).count() == 0, timeout=4000)
        check(ok, 'Pass gelöscht')

        # --- Handybreite
        m = newpage(PASS, 390, 844)
        m.goto(BASE + '/verwaltung.html#berichte')
        m.wait_for_selector('#vwApp:not([hidden])', timeout=6000)
        check(m.locator('.vw-tabs .ptab.on').get_attribute('data-tab') == 'berichte', 'Reiter aus der Adresse')
        check(m.evaluate('document.documentElement.scrollWidth <= innerWidth'), 'Handy: kein waagrechtes Scrollen')
        m.screenshot(path=f'{SHOTS}/05-handy.png', full_page=True)
finally:
    server.terminate()

finish(SHOTS, 'Verwaltungsseite bestanden')
