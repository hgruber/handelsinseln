// Avatare (Bilder in public/img/av/<id>.webp, per Forge/Flux gemalt) und die drei Bot-Spieler. Server + Client.
(function (root) {
  // Frei wählbare Avatare der Menschen
  const HUMAN = [
    { id: 'kapitaen', name: 'Alter Kapitän', g: 'Menschen' }, { id: 'piratin', name: 'Piratin mit Augenklappe', g: 'Menschen' }, { id: 'matrose', name: 'Matrose', g: 'Menschen' },
    { id: 'forscherin', name: 'Forscherin mit Fernrohr', g: 'Menschen' }, { id: 'haendler', name: 'Pfeffersack-Händler', g: 'Menschen' }, { id: 'navigatorin', name: 'Navigatorin mit Kompass', g: 'Menschen' },
    { id: 'fischer', name: 'Fischer mit Pfeife', g: 'Menschen' }, { id: 'junge', name: 'Schiffsjunge', g: 'Menschen' },
    { id: 'schiffsarzt', name: 'Schiffsarzt mit Stethoskop', g: 'Menschen' }, { id: 'zimmermann', name: 'Zimmermann mit Säge', g: 'Menschen' },
    { id: 'kartograf', name: 'Kartograf mit Lupe', g: 'Menschen' }, { id: 'poet', name: 'Poet mit Federkiel', g: 'Menschen' },
    { id: 'oma', name: 'Strickende Oma', g: 'Menschen' }, { id: 'maedchen', name: 'Mädchen mit Papierboot', g: 'Menschen' },
    { id: 'ingenieurin', name: 'Ingenieurin mit Schraubenschlüssel', g: 'Menschen' }, { id: 'bademeister', name: 'Bademeister mit Rettungsring', g: 'Menschen' },
    { id: 'funkerin', name: 'Funkerin mit Kopfhörer', g: 'Menschen' }, { id: 'wahrsagerin', name: 'Wahrsagerin mit Kristallkugel', g: 'Menschen' },
    { id: 'steward', name: 'Steward mit Tablett', g: 'Menschen' }, { id: 'matrosin', name: 'Matrosin mit Tau', g: 'Menschen' },
    { id: 'fuchs', name: 'Kapitän Fuchs', g: 'Tiere' }, { id: 'eule', name: 'Eule mit Fernrohr', g: 'Tiere' }, { id: 'otter', name: 'Matrosen-Otter', g: 'Tiere' },
    { id: 'pinguin', name: 'Rettungsring-Pinguin', g: 'Tiere' }, { id: 'krake', name: 'Kraken-Käpt\'n', g: 'Tiere' }, { id: 'robbe', name: 'Mützen-Robbe', g: 'Tiere' },
    { id: 'moewe', name: 'Brötchen-Möwe', g: 'Tiere' }, { id: 'krabbe', name: 'Krabbe Klaus', g: 'Tiere' },
  ];
  // Bots: feste Avatare, Namen und Spielstil; Menschen können sie nicht wählen
  const BOTS = {
    baumeister: { avatar: 'biber', name: 'Bruno Biber', desc: 'Richtet seine Strategie nach der Lage aus – je nach Erträgen, Häfen und freien Bauplätzen mal Ausbau, mal Handel, mal Städte und Entwicklungskarten.' },
    haendler: { avatar: 'papagei', name: 'Polly Profit', desc: 'Richtet seine Strategie nach der Lage aus – je nach Erträgen, Häfen und freien Bauplätzen mal Ausbau, mal Handel, mal Städte und Entwicklungskarten.' },
    ritter: { avatar: 'ente', name: 'Sir Quakalot', desc: 'Richtet seine Strategie nach der Lage aus – je nach Erträgen, Häfen und freien Bauplätzen mal Ausbau, mal Handel, mal Städte und Entwicklungskarten.' },
  };
  // Spielstärken der Bots (wie BOT_LEVELS in rust/src/game_lobby.rs)
  const BOT_LEVELS = [['leicht', 'Leicht'], ['mittel', 'Mittel'], ['stark', 'Stark']];
  // Anzeigename eines Bots: Stärke in Klammern (nur Darstellung; `name` auf dem Server bleibt unverändert)
  const botLevelLabel = (x) => (BOT_LEVELS.find(([k]) => k === x) || BOT_LEVELS[2])[1];
  const botDisplayName = (p) => (p && p.bot ? (p.name || '') + ' (' + botLevelLabel(p.botLevel || 'stark') + ')' : (p ? p.name : ''));
  const BOT_AVATARS = Object.values(BOTS).map((b) => b.avatar);
  const api = { HUMAN, BOTS, BOT_LEVELS, BOT_AVATARS, botLevelLabel, botDisplayName, HUMAN_IDS: HUMAN.map((a) => a.id), ALL_IDS: [...HUMAN.map((a) => a.id), ...BOT_AVATARS] };
  if (typeof module !== 'undefined' && module.exports) module.exports = api; else root.Avatars = api;
})(typeof self !== 'undefined' ? self : this);
