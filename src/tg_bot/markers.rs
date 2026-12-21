//! Optional emoji rendering of the bot's plain-text status markers.
//!
//! Message builders keep emitting ASCII markers (`[OK]`, `[!]`, `[ON]`, ...).
//! When `telegram.marker_style = "emoji"`, the transport layer swaps them for
//! emoji right before a request leaves, so one switch covers menus,
//! notifications, diagnostics and the outbox alike. The default (`text`)
//! leaves every message byte-for-byte unchanged.

use std::borrow::Cow;
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::Value;

static EMOJI_MARKERS: AtomicBool = AtomicBool::new(false);

/// Marker -> emoji. Longer markers first is not required (no marker is a
/// substring of another), but keep the list explicit and small.
const MARKERS: [(&str, &str); 11] = [
    ("[ONLINE]", "🟢"),
    ("[OFFLINE]", "🔴"),
    ("[DISABLED]", "⚪"),
    ("[AUTH ERR]", "🔑"),
    ("[ON]", "🟢"),
    ("[OFF]", "🔴"),
    ("[OK]", "✅"),
    ("[ERR]", "❌"),
    ("[WARN]", "⚠️"),
    ("[!]", "⚠️"),
    ("[*]", "👉"),
];

fn leading_router_header_end(text: &str) -> usize {
    if let Some(rest) = text.strip_prefix("<b>[")
        && let Some(rel_end) = rest.find("]</b>")
    {
        let end = "<b>[".len() + rel_end + "]</b>".len();
        if end == text.len() || text[end..].starts_with('\n') {
            return end;
        }
    }
    0
}

pub(crate) fn is_emoji_style(raw: &str) -> bool {
    raw.trim().eq_ignore_ascii_case("emoji")
}

/// Remember the configured style for outgoing messages. Called by the bot
/// loop on every config refresh, so a change applies without a restart.
pub(crate) fn set_marker_style(raw: &str) {
    EMOJI_MARKERS.store(is_emoji_style(raw), Ordering::Relaxed);
}

pub(crate) fn render_markers(text: &str, emoji: bool) -> Cow<'_, str> {
    if !emoji || !text.contains('[') {
        return Cow::Borrowed(text);
    }
    let skip = leading_router_header_end(text);
    let (head, tail) = text.split_at(skip);
    if !tail.contains('[') {
        return Cow::Borrowed(text);
    }
    let mut out: Option<String> = None;
    for (from, to) in MARKERS {
        let cur = out.as_deref().unwrap_or(tail);
        if cur.contains(from) {
            let next = cur.replace(from, to);
            out = Some(next);
        }
    }
    out.map_or(Cow::Borrowed(text), |replaced| {
        if head.is_empty() {
            Cow::Owned(replaced)
        } else {
            Cow::Owned(format!("{head}{replaced}"))
        }
    })
}

/// Apply the configured style to a message text or caption.
pub(crate) fn apply(text: &str) -> Cow<'_, str> {
    render_markers(text, EMOJI_MARKERS.load(Ordering::Relaxed))
}

/// Rewrites every `text` value in place and reports whether anything changed.
///
/// The bot only builds inline keyboards, where `text` is a button label.
/// Any `text` key at any depth is rewritten, so a future `copy_text` button
/// or a reply keyboard would have its payload rewritten too.
fn render_keyboard_value(v: &mut Value, emoji: bool) -> bool {
    let mut changed = false;
    match v {
        Value::Object(map) => {
            for (k, child) in map.iter_mut() {
                if k == "text" {
                    if let Value::String(s) = child
                        && let Cow::Owned(new_s) = render_markers(s, emoji)
                    {
                        *s = new_s;
                        changed = true;
                    }
                } else if k != "callback_data" {
                    changed |= render_keyboard_value(child, emoji);
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                changed |= render_keyboard_value(item, emoji);
            }
        }
        _ => {}
    }
    changed
}

pub(crate) fn render_keyboard(kb: &Value, emoji: bool) -> Cow<'_, Value> {
    if !emoji {
        return Cow::Borrowed(kb);
    }
    let mut owned = kb.clone();
    if render_keyboard_value(&mut owned, emoji) {
        Cow::Owned(owned)
    } else {
        Cow::Borrowed(kb)
    }
}

/// Apply the configured style to button labels of a `reply_markup` value.
/// `callback_data` is never touched.
pub(crate) fn apply_keyboard(kb: &Value) -> Cow<'_, Value> {
    render_keyboard(kb, EMOJI_MARKERS.load(Ordering::Relaxed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn text_style_keeps_message_unchanged() {
        let msg = "[OK] done\n[!] warn\n[ERR] fail";
        assert!(matches!(render_markers(msg, false), Cow::Borrowed(_)));
        assert_eq!(render_markers(msg, false), msg);
    }

    #[test]
    fn emoji_style_replaces_all_markers() {
        let msg = "<pre>core : [ON] PID 1\ndns  : [OFF] PID 0</pre>\n\
                   [OK] 1. Core\n[!] Node failures\n[WARN] slow\n[ERR] broken\n[*] current";
        let out = render_markers(msg, true);
        assert_eq!(
            out,
            "<pre>core : 🟢 PID 1\ndns  : 🔴 PID 0</pre>\n\
             ✅ 1. Core\n⚠️ Node failures\n⚠️ slow\n❌ broken\n👉 current"
        );
    }

    #[test]
    fn emoji_style_without_markers_borrows() {
        assert!(matches!(
            render_markers("CPU: 1% | [x] none", true),
            Cow::Borrowed(_)
        ));
    }

    #[test]
    fn emoji_style_is_idempotent() {
        let once = render_markers("[OK] a [!] b", true).into_owned();
        assert_eq!(render_markers(&once, true), once);
    }

    #[test]
    fn style_parsing() {
        assert!(is_emoji_style("emoji"));
        assert!(is_emoji_style(" Emoji "));
        assert!(!is_emoji_style(""));
        assert!(!is_emoji_style("text"));
    }

    #[test]
    fn keyboard_labels_change_but_callback_data_does_not() {
        let kb = json!({
            "inline_keyboard": [[
                {"text": "[ON] Eco", "callback_data": "/toggle [ON]"},
                {"text": "Back", "callback_data": "/menu"}
            ]]
        });
        let out = render_keyboard(&kb, true);
        assert_eq!(out["inline_keyboard"][0][0]["text"], "🟢 Eco");
        assert_eq!(
            out["inline_keyboard"][0][0]["callback_data"],
            "/toggle [ON]"
        );
        assert_eq!(out["inline_keyboard"][0][1]["text"], "Back");
        assert!(matches!(render_keyboard(&kb, false), Cow::Borrowed(_)));
    }

    #[test]
    fn keyboard_without_markers_borrows() {
        let kb = json!({
            "inline_keyboard": [[{"text": "Back", "callback_data": "/menu [ON]"}]]
        });
        assert!(matches!(render_keyboard(&kb, true), Cow::Borrowed(_)));
    }

    #[test]
    fn configured_style_drives_apply() {
        // The only test that touches the process-wide style; it restores the default.
        let kb = json!({
            "inline_keyboard": [[{"text": "[ON] Eco", "callback_data": "/eco"}]]
        });

        set_marker_style("emoji");
        assert_eq!(apply("[OK] done"), "✅ done");
        assert_eq!(
            apply_keyboard(&kb)["inline_keyboard"][0][0]["text"],
            "🟢 Eco"
        );

        set_marker_style("text");
        assert_eq!(apply("[OK] done"), "[OK] done");

        set_marker_style("");
        assert!(matches!(apply("[OK] done"), Cow::Borrowed(_)));
        assert!(matches!(apply_keyboard(&kb), Cow::Borrowed(_)));
    }

    #[test]
    fn fleet_badges_and_header_preservation() {
        let msg = "<b>[OK]</b>\n[ONLINE] R1\n[OFFLINE] R2\n[DISABLED] R3\n[AUTH ERR] R4";
        let rendered = render_markers(msg, true);
        assert_eq!(rendered, "<b>[OK]</b>\n🟢 R1\n🔴 R2\n⚪ R3\n🔑 R4");
        let inline = "R1: [OK] | R2: [ERR]";
        assert_eq!(render_markers(inline, true), "R1: ✅ | R2: ❌");
    }
}
