//! The Stream Deck switch (2026-12-14, user request: people do not always
//! want Imperatorium to drive their deck). `streamdeck.enabled` in
//! config.json, on unless set off, is changed through /api/settings like any
//! setting (the window's button and Settings both send it) and applies at
//! once. The surface (`imperatorium streamdeck`) asks for it on every poll
//! with `GET /api/streamdeck?beat=1`, which is also how the window knows a
//! surface runs and whether it holds a deck. While it is off the surface
//! lets the deck go (Elgato's own software can have it), and the dispatcher
//! refuses presses that name the deck, in case a surface still sends one.

use super::*;

/// A surface that has not asked for this long is not running.
pub(super) const SEEN_S: f64 = 30.0;

/// What the surface last said: when, and about its deck.
#[derive(Clone, Debug, Default)]
pub(super) struct DeckBeat {
    pub at: f64,
    /// It holds a deck now.
    pub connected: bool,
    /// The deck's kind, as the surface names it ("Original", "Mk2", ...).
    pub device: String,
    pub keys: u64,
}

/// Pure: is the deck switched on in `config`? On unless it says false.
pub(super) fn enabled(config: &Value) -> bool {
    crate::settings::value(config, "streamdeck.enabled").as_bool().unwrap_or(true)
}

/// Pure: the answer to GET /api/streamdeck, given the switch, the last
/// beat (if any) and the time now.
pub(super) fn status(on: bool, beat: Option<&DeckBeat>, now: f64) -> Value {
    let running = beat.is_some_and(|b| now - b.at <= SEEN_S);
    let b = beat.filter(|_| running);
    json!({
        "ok": true,
        "enabled": on,
        // A surface asked within SEEN_S: the part runs.
        "running": running,
        "connected": b.is_some_and(|b| b.connected),
        "device": b.map(|b| b.device.clone()).filter(|d| !d.is_empty()),
        "keys": b.map(|b| b.keys).filter(|k| *k > 0),
        "seen": beat.map(|b| b.at),
    })
}

/// Pure: a press the deck sends that must be refused while it is off: an
/// answer to a permission request or a focus, from a caller that is not the
/// window and names the deck.
pub(super) fn refused(path: &str, p: &Map<String, Value>, from_window: bool, on: bool) -> bool {
    !on && !from_window
        && matches!(path, "/api/decide" | "/api/focus")
        && matches!(p.get("who").and_then(Value::as_str), Some("streamdeck" | "deck"))
}

impl Shared {
    pub(super) fn deck_enabled(&self) -> bool {
        enabled(&self.config())
    }

    /// GET /api/streamdeck: the switch, and whether a surface runs and holds
    /// a deck. `beat=1` is the surface's own poll: it is recorded.
    pub(super) fn api_streamdeck(&self, q: &HashMap<String, String>) -> Value {
        let now = crate::timing::now();
        let mut held = self.deck_beat.lk();
        if q.get("beat").is_some_and(|v| v == "1") {
            *held = Some(DeckBeat {
                at: now,
                connected: q.get("connected").is_some_and(|v| v == "1"),
                device: crate::pyish::take(q.get("device").map(String::as_str).unwrap_or(""), 40),
                keys: q.get("keys").and_then(|k| k.parse().ok()).unwrap_or(0),
            });
        }
        status(self.deck_enabled(), held.as_ref(), now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn obj(v: Value) -> Map<String, Value> {
        v.as_object().cloned().unwrap()
    }

    #[test]
    fn on_unless_set_off() {
        assert!(enabled(&json!({})));
        assert!(enabled(&json!({"streamdeck": {"keys": ["a"]}})));
        assert!(enabled(&json!({"streamdeck": {"enabled": true}})));
        assert!(!enabled(&json!({"streamdeck": {"enabled": false}})));
    }

    #[test]
    fn a_surface_counts_as_running_only_while_it_asks() {
        let beat = DeckBeat { at: 100.0, connected: true, device: "Mk2".into(), keys: 15 };
        let now = status(true, Some(&beat), 110.0);
        assert_eq!(now["running"], json!(true));
        assert_eq!(now["connected"], json!(true));
        assert_eq!(now["device"], json!("Mk2"));
        assert_eq!(now["keys"], json!(15));
        let later = status(false, Some(&beat), 100.0 + SEEN_S + 1.0);
        assert_eq!(later["enabled"], json!(false));
        assert_eq!(later["running"], json!(false));
        assert_eq!(later["connected"], json!(false));
        assert_eq!(later["device"], Value::Null);
        assert_eq!(later["seen"], json!(100.0));
        let never = status(true, None, 5.0);
        assert_eq!(never["running"], json!(false));
        assert_eq!(never["seen"], Value::Null);
    }

    #[test]
    fn only_the_decks_own_presses_are_refused_and_only_while_off() {
        let deck = obj(json!({"who": "streamdeck", "id": "p1", "verdict": "allow"}));
        let cli = obj(json!({"who": "cli", "id": "p1", "verdict": "allow"}));
        assert!(refused("/api/decide", &deck, false, false));
        assert!(refused("/api/focus", &obj(json!({"who": "streamdeck", "project": "x"})), false, false));
        assert!(!refused("/api/decide", &deck, false, true), "on: the deck answers");
        assert!(!refused("/api/decide", &cli, false, false), "the terminal is not the deck");
        assert!(!refused("/api/focus", &obj(json!({"project": "x"})), false, false));
        assert!(!refused("/api/decide", &deck, true, false), "the window answers for itself");
        assert!(!refused("/api/dispatch", &deck, false, false));
    }
}
