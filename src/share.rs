//! Partage d'un article : mise en forme du texte et adresses de publication de chaque réseau.

use std::sync::OnceLock;

use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use regex::Regex;

use crate::api::Item;

pub struct Network {
    pub name: &'static str,
    pub max: usize,
    /// X et Mastodon comptent chaque lien pour 23 caractères ; Bluesky et Threads comptent tout.
    pub url_len: usize,
}

pub const NETS: [Network; 4] = [
    Network { name: "X", max: 280, url_len: 23 },
    Network { name: "Mastodon", max: 500, url_len: 23 },
    Network { name: "Threads", max: 500, url_len: 0 },
    Network { name: "Bluesky", max: 300, url_len: 0 },
];

/// Comme `urllib.parse.quote` (les « / » restent tels quels).
const QUOTE: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'_').remove(b'.').remove(b'~').remove(b'/');

fn url_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"https?://\S+").unwrap())
}

impl Network {
    pub fn length(&self, text: &str) -> usize {
        if self.url_len > 0 {
            url_re().replace_all(text, "x".repeat(self.url_len)).chars().count()
        } else {
            text.chars().count()
        }
    }

    /// Adresse qui ouvre la fenêtre de publication ; vide si l'instance Mastodon manque.
    pub fn href(&self, text: &str, instance: &str) -> String {
        let t = utf8_percent_encode(text, QUOTE);
        match self.name {
            "X" => format!("https://x.com/intent/tweet?text={t}"),
            "Mastodon" if !instance.is_empty() => format!("https://{instance}/share?text={t}"),
            "Threads" => format!("https://www.threads.com/intent/post?text={t}"),
            "Bluesky" => format!("https://bsky.app/intent/compose?text={t}"),
            _ => String::new(),
        }
    }
}

pub fn apply(tpl: &str, it: &Item) -> String {
    let tpl = if tpl.is_empty() { "{titre} - {lien}" } else { tpl };
    let t = tpl.replace("\\n", "\n").replace("{titre}", &it.title).replace("{lien}", &it.link).replace("{source}", &it.source);
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"[ \t]+\n").unwrap()).replace_all(&t, "\n").trim().to_string()
}

pub fn clean_instance(v: &str) -> String {
    static S: OnceLock<Regex> = OnceLock::new();
    let v = S.get_or_init(|| Regex::new(r"(?i)^https?://").unwrap()).replace(v.trim(), "");
    v.split('/').next().unwrap_or("").to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats() {
        let it = Item { title: "Titre".into(), link: "https://a.b/c".into(), source: "Src".into(), ..Default::default() };
        assert_eq!(apply("{titre}  \\n{lien} via {source}", &it), "Titre\nhttps://a.b/c via Src");
        assert_eq!(apply("", &it), "Titre - https://a.b/c");
        assert_eq!(NETS[0].length("Salut https://example.org/un/très/long/chemin"), 6 + 23);
        assert_eq!(NETS[3].length("é https://a.b"), 13);
        assert_eq!(clean_instance(" HTTPS://Mastodon.Social/@moi "), "mastodon.social");
        assert_eq!(NETS[0].href("a b&c/é", ""), "https://x.com/intent/tweet?text=a%20b%26c/%C3%A9");
        assert_eq!(NETS[1].href("x", ""), "");
    }
}
