// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! Mehrsprachigkeit (docs/I18N.md).
//!
//! Zwei getrennte Kataloge, beide eingebettet:
//! - `i18n/messages/<sprache>.json`: Texte für Benutzer (API-Fehler, Oberflächen), alle Sprachen
//!   aus `i18n/languages.json`; Auswahl je Anfrage über `Accept-Language`.
//! - `i18n/ops/{de,en}.json`: Texte für den Betrieb (Konsole, Konfigurationsfehler, Protokoll);
//!   eine Sprache je Prozess.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Display;
use std::sync::{LazyLock, OnceLock};

use serde::Deserialize;
use serde_json::{Value, json};

type Catalog = BTreeMap<String, String>;

const REGISTRY_JSON: &str = include_str!("../../../i18n/languages.json");

macro_rules! catalogs {
    ($dir:literal: $($code:literal),+ $(,)?) => {
        &[$(($code, include_str!(concat!("../../../i18n/", $dir, "/", $code, ".json")))),+]
    };
}

const MESSAGES_JSON: &[(&str, &str)] = catalogs!("messages":
    "de", "en", "ca", "cs", "da", "es", "et", "fi", "fr", "gl", "hr", "hu", "it", "lt", "lv", "nl", "pl", "pt", "ro",
    "sk", "sl", "sv");
const OPS_JSON: &[(&str, &str)] = catalogs!("ops": "de", "en");

/// Sprachen, in denen Konsole und Protokoll verfügbar sind.
pub const OPS_LANGUAGES: [&str; 2] = ["de", "en"];

/// Übersetzungsstand einer Sprache.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    /// Vollständig und freigegeben.
    Complete,
    /// Entwurf, noch nicht von Muttersprachlern geprüft.
    Draft,
}

impl Status {
    fn as_str(self) -> &'static str {
        match self {
            Self::Complete => "complete",
            Self::Draft => "draft",
        }
    }
}

#[derive(Debug, Deserialize)]
struct Language {
    code: String,
    name: String,
    english_name: String,
    status: Status,
}

#[derive(Debug, Default, Deserialize)]
struct Registry {
    default: String,
    fallback: String,
    languages: Vec<Language>,
}

// Die Dateien sind eingebettet und werden in den Tests vollständig geprüft; ein Parse-Fehler
// kann daher im ausgelieferten Programm nicht auftreten.
static REGISTRY: LazyLock<Registry> = LazyLock::new(|| serde_json::from_str(REGISTRY_JSON).unwrap_or_default());
static MESSAGES: LazyLock<HashMap<&str, Catalog>> = LazyLock::new(|| parse_all(MESSAGES_JSON));
static OPS: LazyLock<HashMap<&str, Catalog>> = LazyLock::new(|| parse_all(OPS_JSON));
static OPS_LANGUAGE: OnceLock<&'static str> = OnceLock::new();

fn parse_all(src: &'static [(&'static str, &'static str)]) -> HashMap<&'static str, Catalog> {
    src.iter().map(|(code, text)| (*code, serde_json::from_str(text).unwrap_or_default())).collect()
}

/// Ersetzt `{name}` in einem Durchgang; eingesetzte Werte werden nicht erneut ausgewertet.
fn fill<V: Display>(template: &str, args: &[(&str, V)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let tail = &rest[start..];
        let hit = tail.find('}').and_then(|end| {
            args.iter().find(|(name, _)| *name == &tail[1..end]).map(|(_, value)| (value.to_string(), end + 1))
        });
        if let Some((value, len)) = hit {
            out.push_str(&value);
            rest = &tail[len..];
        } else {
            out.push('{');
            rest = &tail[1..];
        }
    }
    out.push_str(rest);
    out
}

/// Eine unterstützte Benutzersprache.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lang(&'static str);

impl Lang {
    #[must_use]
    pub fn code(self) -> &'static str {
        self.0
    }

    fn from_static(code: &str) -> Option<Self> {
        MESSAGES_JSON.iter().find(|(c, _)| c.eq_ignore_ascii_case(code)).map(|(c, _)| Self(c))
    }

    /// Sprache ohne Angabe des Clients.
    #[must_use]
    pub fn default_language() -> Self {
        Self::from_static(&REGISTRY.default).unwrap_or(Self("de"))
    }

    /// Sprache, wenn der Client nur nicht unterstützte Sprachen nennt, und Ersatz für fehlende Texte.
    #[must_use]
    pub fn fallback() -> Self {
        Self::from_static(&REGISTRY.fallback).unwrap_or(Self("en"))
    }

    /// Löst ein Sprachkennzeichen wie `de-AT` oder `sl` auf (Region wird ignoriert).
    #[must_use]
    pub fn from_tag(tag: &str) -> Option<Self> {
        Self::from_static(tag.trim().split('-').next().unwrap_or_default())
    }

    /// Wählt die Sprache nach `Accept-Language` (RFC 9110, Abschnitt 12.5.4).
    #[must_use]
    pub fn negotiate(accept_language: Option<&str>) -> Self {
        let Some(header) = accept_language.filter(|h| !h.trim().is_empty()) else {
            return Self::default_language();
        };
        let mut best: Option<(f32, Self)> = None;
        for item in header.split(',').take(32) {
            let mut parts = item.split(';');
            let tag = parts.next().unwrap_or_default().trim();
            let q = parts
                .find_map(|p| p.trim().strip_prefix("q="))
                .map_or(1.0, |v| v.trim().parse::<f32>().ok().filter(|q| (0.0..=1.0).contains(q)).unwrap_or(0.0));
            let lang = if tag == "*" { Some(Self::default_language()) } else { Self::from_tag(tag) };
            // Bei gleichem Gewicht gewinnt die zuerst genannte Sprache.
            if let Some(l) = lang
                && q > best.map_or(0.0, |(b, _)| b)
            {
                best = Some((q, l));
            }
        }
        best.map_or_else(Self::fallback, |(_, l)| l)
    }
}

/// Text aus dem Benutzerkatalog; fehlt er, dann in der Ersatzsprache, sonst der Schlüssel.
#[must_use]
pub fn message<V: Display>(lang: Lang, key: &str, args: &[(&str, V)]) -> String {
    let find = |l: Lang| MESSAGES.get(l.code()).and_then(|c| c.get(key));
    find(lang).or_else(|| find(Lang::fallback())).map_or_else(|| key.to_owned(), |t| fill(t, args))
}

/// Prüft ein gespeichertes Sprachkennzeichen: `sprache` oder `sprache-REGION`, Sprache unterstützt.
#[must_use]
pub fn valid_locale(locale: &str) -> bool {
    let (lang, region) = locale.split_once('-').map_or((locale, None), |(l, r)| (l, Some(r)));
    MESSAGES_JSON.iter().any(|(c, _)| *c == lang)
        && region.is_none_or(|r| r.len() == 2 && r.bytes().all(|b| b.is_ascii_uppercase()))
}

/// Antwort für `GET /api/v1/languages`.
#[must_use]
pub fn languages_json() -> Value {
    let list: Vec<Value> = REGISTRY
        .languages
        .iter()
        .map(|l| {
            json!({
                "code": l.code,
                "name": l.name,
                "english_name": l.english_name,
                "status": l.status.as_str(),
                "catalog": format!("/api/v1/i18n/{}", l.code),
            })
        })
        .collect();
    json!({ "default": REGISTRY.default, "fallback": REGISTRY.fallback, "languages": list })
}

/// Antwort für `GET /api/v1/i18n/{code}`.
#[must_use]
pub fn catalog_json(code: &str) -> Option<Value> {
    MESSAGES.get(code).map(|c| json!({ "language": code, "messages": c }))
}

// ---------------------------------------------------------------- Betriebstexte

/// Legt die Sprache für Konsole und Protokoll fest (einmal beim Programmstart).
pub fn set_ops_language(code: &'static str) {
    let _ = OPS_LANGUAGE.set(code);
}

/// Aktive Sprache für Konsole und Protokoll.
#[must_use]
pub fn ops_language() -> &'static str {
    OPS_LANGUAGE.get().copied().unwrap_or(OPS_LANGUAGES[0])
}

/// Bestimmt die Betriebssprache: `--lang`, dann die genannten Umgebungsvariablen, sonst Deutsch.
/// Wird vor dem eigentlichen Einlesen der Argumente gebraucht, damit auch `--help` übersetzt ist.
pub fn detect_ops_language(args: impl Iterator<Item = String>, env: &[&str]) -> &'static str {
    let pick = |v: &str| {
        let code = v.split(['_', '-', '.', '@']).next().unwrap_or_default();
        OPS_LANGUAGES.into_iter().find(|l| l.eq_ignore_ascii_case(code))
    };
    let mut args = args;
    while let Some(a) = args.next() {
        let value = if a == "--lang" { args.next() } else { a.strip_prefix("--lang=").map(str::to_owned) };
        if let Some(l) = value.as_deref().and_then(pick) {
            return l;
        }
    }
    env.iter().filter_map(|k| std::env::var(k).ok()).find_map(|v| pick(&v)).unwrap_or(OPS_LANGUAGES[0])
}

/// Betriebstext in der aktiven Sprache.
#[must_use]
pub fn op(key: &str, args: &[(&str, &dyn Display)]) -> String {
    op_opt(ops_language(), key).map_or_else(|| key.to_owned(), |t| fill(t, args))
}

/// Betriebstext ohne Platzhalter, `None` wenn der Schlüssel fehlt (Hilfetexte).
#[must_use]
pub fn op_opt(lang: &str, key: &str) -> Option<&'static str> {
    OPS.get(lang).and_then(|c| c.get(key)).map(String::as_str)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placeholders(s: &str) -> Vec<&str> {
        let mut v: Vec<&str> = s.split('{').skip(1).filter_map(|p| p.split_once('}').map(|(n, _)| n)).collect();
        v.sort_unstable();
        v
    }

    /// Mehrzahl-Schlüssel unterscheiden sich je Sprache (`….count.one`, `….few`, …).
    fn is_plural(key: &str) -> bool {
        key.contains(".count.")
    }

    #[test]
    fn registry_matches_embedded_catalogs() {
        let reg: Registry = serde_json::from_str(REGISTRY_JSON).unwrap();
        let mut a: Vec<&str> = reg.languages.iter().map(|l| l.code.as_str()).collect();
        let mut b: Vec<&str> = MESSAGES_JSON.iter().map(|(c, _)| *c).collect();
        a.sort_unstable();
        b.sort_unstable();
        assert_eq!(a, b);
        assert_eq!((Lang::default_language().code(), Lang::fallback().code()), ("de", "en"));
        for l in reg.languages.iter().filter(|l| l.code == "de" || l.code == "en") {
            assert_eq!(l.status, Status::Complete);
        }
    }

    #[test]
    fn message_catalogs_are_complete() {
        let de: Catalog = serde_json::from_str(MESSAGES_JSON[0].1).unwrap();
        for (code, text) in MESSAGES_JSON {
            let cat: Catalog = serde_json::from_str(text).unwrap();
            let keys = |c: &Catalog| c.keys().filter(|k| !is_plural(k)).cloned().collect::<Vec<_>>();
            assert_eq!(keys(&cat), keys(&de), "{code}");
            assert!(cat.contains_key("ui.entries.count.other"), "{code}");
            for (k, v) in &cat {
                assert!(!v.trim().is_empty(), "{code} {k}");
                let want = if is_plural(k) { vec!["count"] } else { placeholders(&de[k]) };
                assert_eq!(placeholders(v), want, "{code} {k}");
            }
        }
    }

    #[test]
    fn ops_catalogs_are_complete() {
        let de: Catalog = serde_json::from_str(OPS_JSON[0].1).unwrap();
        let en: Catalog = serde_json::from_str(OPS_JSON[1].1).unwrap();
        // Deutsche Hilfetexte stehen als Doku-Kommentare im Quelltext der Programme.
        let keys = |c: &Catalog| c.keys().filter(|k| !k.starts_with("help.")).cloned().collect::<Vec<_>>();
        assert_eq!(keys(&de), keys(&en));
        for (k, v) in &de {
            assert_eq!(placeholders(v), placeholders(&en[k]), "{k}");
        }
    }

    /// Jeder im Quelltext verwendete Schlüssel existiert.
    #[test]
    fn keys_used_in_source_exist() {
        let de: Catalog = serde_json::from_str(MESSAGES_JSON[0].1).unwrap();
        let ops: Catalog = serde_json::from_str(OPS_JSON[0].1).unwrap();
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/..");
        let mut seen = 0;
        for krate in ["server", "stechuhrd", "stechuhr-ctl"] {
            let mut paths = vec![std::path::PathBuf::from(format!("{root}/{krate}/src"))];
            while let Some(path) = paths.pop() {
                if path.is_dir() {
                    paths.extend(std::fs::read_dir(&path).unwrap().map(|f| f.unwrap().path()));
                    continue;
                }
                if path.ends_with("i18n.rs") {
                    continue;
                }
                let text = std::fs::read_to_string(&path).unwrap();
                for lit in text.split('"') {
                    let is_key = |p: &str| {
                        lit.starts_with(p)
                            && lit.bytes().all(|b| b.is_ascii_lowercase() || b"._0123456789".contains(&b))
                    };
                    if is_key("error.") {
                        assert!(de.contains_key(lit), "{lit} in {}", path.display());
                        seen += 1;
                    } else if ["log.", "cfg.", "cli.", "err."].into_iter().any(is_key) {
                        assert!(ops.contains_key(lit), "{lit} in {}", path.display());
                        seen += 1;
                    }
                }
            }
        }
        assert!(seen > 80, "{seen}");
    }

    #[test]
    fn negotiation() {
        let n = |h: &str| Lang::negotiate(Some(h)).code();
        assert_eq!(Lang::negotiate(None).code(), "de");
        assert_eq!(n(""), "de");
        assert_eq!(n("*"), "de");
        assert_eq!(n("en-GB,en;q=0.9"), "en");
        assert_eq!(n("el, fr;q=0.8, de;q=0.5"), "fr");
        assert_eq!(n("de;q=0.4, SL-si;q=0.9"), "sl");
        assert_eq!(n("fr;q=0, it;q=0.1"), "it");
        assert_eq!(n("el"), "en", "nicht unterstützt: Ersatzsprache");
        assert_eq!(n("pl;q=abc"), "en");
        assert_eq!(n("\u{e4},;;q=,-"), "en");
    }

    #[test]
    fn placeholders_are_filled_once() {
        let l = Lang::from_tag("en").unwrap();
        let s = message(l, "error.password_too_short", &[("min", 12)]);
        assert_eq!(s, "Password must have at least 12 characters");
        assert_eq!(fill("{a} {b} {c", &[("a", "{b}"), ("b", "x")]), "{b} x {c");
        assert_eq!(message::<u8>(l, "error.gibt_es_nicht", &[]), "error.gibt_es_nicht");
    }

    #[test]
    fn locales() {
        for ok in ["de-AT", "de", "en-IE", "gl"] {
            assert!(valid_locale(ok), "{ok}");
        }
        for bad in ["", "el", "bg", "de_AT", "de-at", "DE", "de-AT-x", "de-", "xx"] {
            assert!(!valid_locale(bad), "{bad}");
        }
    }

    #[test]
    fn ops_language_from_arguments() {
        let d = |a: &[&str]| detect_ops_language(a.iter().map(|s| (*s).to_owned()), &[]);
        assert_eq!(d(&["x"]), "de");
        assert_eq!(d(&["x", "--lang", "en"]), "en");
        assert_eq!(d(&["x", "--lang=en_GB.UTF-8"]), "en");
        assert_eq!(d(&["x", "--lang", "fr"]), "de");
        assert_eq!(d(&["x", "--lang"]), "de");
    }
}
