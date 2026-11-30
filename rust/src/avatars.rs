// Avatare und Bot-Spieler – Werte wie shared/avatars.js.
pub const HUMAN_IDS: [&str; 28] = [
    "kapitaen", "piratin", "matrose", "forscherin", "haendler", "navigatorin", "fischer", "junge",
    "schiffsarzt", "zimmermann", "kartograf", "poet", "oma", "maedchen", "ingenieurin", "bademeister",
    "funkerin", "wahrsagerin", "steward", "matrosin",
    "fuchs", "eule", "otter", "pinguin", "krake", "robbe", "moewe", "krabbe",
];

pub struct BotDef {
    pub key: &'static str,
    pub avatar: &'static str,
    pub name: &'static str,
}

pub const BOTS: [BotDef; 3] = [
    BotDef { key: "baumeister", avatar: "biber", name: "Bruno Biber" },
    BotDef { key: "haendler", avatar: "papagei", name: "Polly Profit" },
    BotDef { key: "ritter", avatar: "ente", name: "Sir Quakalot" },
];

pub fn bot(key: &str) -> Option<&'static BotDef> {
    BOTS.iter().find(|b| b.key == key)
}
