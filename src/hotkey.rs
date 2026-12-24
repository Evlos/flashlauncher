//! Global hotkey parsing and candidate fallback list.
//!
//! Accepted syntax: modifiers `Alt` / `Ctrl`(`Control`) / `Shift` / `Win`(`Windows`)
//! joined by `+`, followed by one key: `Space`, `Enter`/`Return`, `Esc`/`Escape`,
//! a single ASCII letter/digit, or `F1`..`F24`. At least one modifier is required
//! because a bare key cannot be registered as a system-wide hotkey reliably.

pub mod modifiers {
    pub const ALT: u32 = 0x0001;
    pub const CONTROL: u32 = 0x0002;
    pub const SHIFT: u32 = 0x0004;
    pub const WIN: u32 = 0x0008;
    /// Do not produce repeated WM_HOTKEY messages while the key is held.
    pub const NOREPEAT: u32 = 0x4000;
}

pub const VK_SPACE: u32 = 0x20;
pub const VK_RETURN: u32 = 0x0D;
pub const VK_ESCAPE: u32 = 0x1B;
pub const VK_F1: u32 = 0x70;

pub const FALLBACK_HOTKEYS: [&str; 5] = [
    "Ctrl+Alt+Space",
    "Ctrl+Space",
    "Alt+Shift+Space",
    "Ctrl+Shift+Space",
    "Ctrl+Alt+K",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Hotkey {
    /// Combination of [`modifiers`] flags (without `NOREPEAT`).
    pub modifiers: u32,
    pub vk: u32,
}

impl Hotkey {
    /// Modifiers as passed to `RegisterHotKey`, always including `MOD_NOREPEAT`.
    pub fn register_modifiers(&self) -> u32 {
        self.modifiers | modifiers::NOREPEAT
    }

    /// Canonical display form (modifiers sorted Ctrl, Alt, Shift, Win; uppercase key).
    pub fn canonical(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        if self.modifiers & modifiers::CONTROL != 0 {
            parts.push("Ctrl".into());
        }
        if self.modifiers & modifiers::ALT != 0 {
            parts.push("Alt".into());
        }
        if self.modifiers & modifiers::SHIFT != 0 {
            parts.push("Shift".into());
        }
        if self.modifiers & modifiers::WIN != 0 {
            parts.push("Win".into());
        }
        parts.push(key_name(self.vk));
        parts.join("+")
    }
}

fn key_name(vk: u32) -> String {
    match vk {
        VK_SPACE => "Space".to_string(),
        VK_RETURN => "Enter".to_string(),
        VK_ESCAPE => "Esc".to_string(),
        vk @ 0x41..=0x5A => char::from_u32(vk).unwrap().to_string(),
        vk @ 0x30..=0x39 => char::from_u32(vk).unwrap().to_string(),
        vk @ 0x70..=0x87 => format!("F{}", vk - VK_F1 + 1),
        other => format!("VK{other:02X}"),
    }
}

/// Parse a hotkey spec. Returns `None` when the spec is malformed or lacks a
/// modifier or a key.
pub fn parse_hotkey(spec: &str) -> Option<Hotkey> {
    let lower = spec.trim().to_lowercase();
    if lower.is_empty() {
        return None;
    }

    let mut mods = 0u32;
    let mut have_modifier = false;
    let mut vk = 0u32;

    for raw in lower.split('+') {
        let p = raw.trim();
        if p.is_empty() {
            continue;
        }
        match p {
            "alt" => {
                mods |= modifiers::ALT;
                have_modifier = true;
            }
            "ctrl" | "control" => {
                mods |= modifiers::CONTROL;
                have_modifier = true;
            }
            "shift" => {
                mods |= modifiers::SHIFT;
                have_modifier = true;
            }
            "win" | "windows" => {
                mods |= modifiers::WIN;
                have_modifier = true;
            }
            "space" => vk = VK_SPACE,
            "enter" | "return" => vk = VK_RETURN,
            "esc" | "escape" => vk = VK_ESCAPE,
            _ => {
                let mut chars = p.chars();
                let first = chars.next();
                let rest = chars.next();
                if rest.is_none() {
                    let ch = first?;
                    if ch.is_ascii_alphabetic() {
                        vk = ch.to_ascii_uppercase() as u32;
                        continue;
                    }
                    if ch.is_ascii_digit() {
                        vk = ch as u32;
                        continue;
                    }
                    return None;
                }
                if let Some(num) = p.strip_prefix('f') {
                    let n: u32 = num.parse().ok()?;
                    if (1..=24).contains(&n) {
                        vk = VK_F1 + (n - 1);
                        continue;
                    }
                }
                return None;
            }
        }
    }

    if vk == 0 || !have_modifier {
        return None;
    }
    Some(Hotkey {
        modifiers: mods,
        vk,
    })
}

/// Configured hotkey followed by the fallback chain, deduplicated
/// case-insensitively while preserving order.
pub fn fallback_candidates(configured: &str) -> Vec<String> {
    let mut out = Vec::with_capacity(FALLBACK_HOTKEYS.len() + 1);
    let configured = configured.trim();
    if !configured.is_empty() {
        out.push(configured.to_string());
    }
    for candidate in FALLBACK_HOTKEYS {
        if !out
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(candidate))
        {
            out.push(candidate.to_string());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_documented_forms() {
        assert_eq!(
            parse_hotkey("Alt+Space"),
            Some(Hotkey {
                modifiers: modifiers::ALT,
                vk: VK_SPACE
            })
        );
        assert_eq!(
            parse_hotkey("ctrl+alt+k"),
            Some(Hotkey {
                modifiers: modifiers::CONTROL | modifiers::ALT,
                vk: b'K' as u32
            })
        );
        assert_eq!(
            parse_hotkey(" Ctrl + Shift + F2 "),
            Some(Hotkey {
                modifiers: modifiers::CONTROL | modifiers::SHIFT,
                vk: VK_F1 + 1
            })
        );
        assert_eq!(
            parse_hotkey("Windows+9"),
            Some(Hotkey {
                modifiers: modifiers::WIN,
                vk: b'9' as u32
            })
        );
        assert_eq!(
            parse_hotkey("alt+enter"),
            Some(Hotkey {
                modifiers: modifiers::ALT,
                vk: VK_RETURN
            })
        );
        assert_eq!(
            parse_hotkey("alt+escape"),
            Some(Hotkey {
                modifiers: modifiers::ALT,
                vk: VK_ESCAPE
            })
        );
        assert_eq!(
            parse_hotkey("Control+WIN+space"),
            Some(Hotkey {
                modifiers: modifiers::CONTROL | modifiers::WIN,
                vk: VK_SPACE
            })
        );
        // A single letter (including F) is the letter key, not an F-key prefix.
        assert_eq!(
            parse_hotkey("Alt+F"),
            Some(Hotkey {
                modifiers: modifiers::ALT,
                vk: b'F' as u32
            })
        );
    }

    #[test]
    fn rejects_invalid_or_unmodified_specs() {
        for bad in [
            "",
            "K",
            "Space",
            "F1",
            "Alt",
            "Alt+",
            "Alt+Space+K?",
            "Alt+F0",
            "Alt+F25",
            "Meta+Space",
            "Alt+中",
            "Alt+Ctrl",
            "Alt+Control+Shift+Win",
            "Alt+Foo",
        ] {
            assert_eq!(parse_hotkey(bad), None, "spec = {bad:?}");
        }
    }

    #[test]
    fn register_modifiers_include_norepeat() {
        let hk = parse_hotkey("Alt+Space").unwrap();
        assert_eq!(
            hk.register_modifiers(),
            modifiers::ALT | modifiers::NOREPEAT
        );
    }

    #[test]
    fn canonical_form_is_stable() {
        let hk = parse_hotkey("shift+win+alt+ctrl+k").unwrap();
        assert_eq!(hk.canonical(), "Ctrl+Alt+Shift+Win+K");
        assert_eq!(parse_hotkey("alt+space").unwrap().canonical(), "Alt+Space");
    }

    #[test]
    fn fallback_chain_order_and_deduplication() {
        assert_eq!(
            fallback_candidates("Alt+Space"),
            vec![
                "Alt+Space",
                "Ctrl+Alt+Space",
                "Ctrl+Space",
                "Alt+Shift+Space",
                "Ctrl+Shift+Space",
                "Ctrl+Alt+K",
            ]
        );
        assert_eq!(
            fallback_candidates("ctrl+alt+space"),
            vec![
                "ctrl+alt+space",
                "Ctrl+Space",
                "Alt+Shift+Space",
                "Ctrl+Shift+Space",
                "Ctrl+Alt+K",
            ]
        );
        assert_eq!(
            fallback_candidates("  "),
            FALLBACK_HOTKEYS
                .iter()
                .map(|s| s.to_string())
                .collect::<Vec<_>>()
        );
    }
}
