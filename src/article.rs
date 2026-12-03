//! Mise en page d'un article pour la vue de lecture (WebKit, JavaScript désactivé).
//!
//! Le HTML des flux est nettoyé (ammonia) : seules des balises de mise en forme sont
//! gardées, sans scripts, formulaires ni attributs d'événement ; les liens et images
//! deviennent absolus.

use std::borrow::Cow;
use std::collections::HashSet;
use std::sync::OnceLock;

use chrono::{DateTime, Datelike, Local, TimeZone, Timelike};
use html_escape::encode_safe as esc;
use regex::Regex;

use crate::api::{truncate_chars, Item};

macro_rules! re {
    ($s:expr) => {{
        static R: OnceLock<Regex> = OnceLock::new();
        R.get_or_init(|| Regex::new($s).unwrap())
    }};
}

const KEEP: &[&str] = &[
    "p", "br", "hr", "h1", "h2", "h3", "h4", "h5", "h6", "strong", "b", "em", "i", "u", "s", "sub", "sup", "small", "mark", "a", "img",
    "figure", "figcaption", "picture", "source", "ul", "ol", "li", "dl", "dt", "dd", "blockquote", "q", "cite", "pre", "code", "kbd",
    "samp", "table", "thead", "tbody", "tfoot", "tr", "th", "td", "caption", "div", "span", "section", "article", "header", "footer",
    "aside", "details", "summary", "abbr", "time", "video", "audio", "del", "ins",
];
const DROP_WITH_CONTENT: &[&str] = &[
    "script", "style", "noscript", "iframe", "object", "embed", "form", "button", "select", "textarea", "svg", "math", "template", "head",
    "title",
];
const ATTRS: &[&str] = &[
    "href", "src", "srcset", "alt", "title", "colspan", "rowspan", "width", "height", "datetime", "controls", "poster", "lang", "dir",
];

fn image_data(v: &str) -> bool {
    re!(r"(?i)^data:image/(png|jpe?g|gif|webp);").is_match(v)
}

fn resolve(base: Option<&url::Url>, v: &str, img: bool) -> Option<String> {
    let v = v.trim();
    if v.is_empty() {
        return None;
    }
    if re!(r"(?i)^(javascript|vbscript|data):").is_match(v) {
        return (img && image_data(v)).then(|| v.to_string());
    }
    match base {
        Some(b) => b.join(v).ok().map(|u| u.to_string()),
        None => url::Url::parse(v).ok().map(|u| u.to_string()),
    }
}

pub fn sanitize(content: &str, base: &str) -> String {
    let base = url::Url::parse(base).ok();
    let mut b = ammonia::Builder::empty();
    b.tags(KEEP.iter().copied().collect::<HashSet<_>>())
        .clean_content_tags(DROP_WITH_CONTENT.iter().copied().collect::<HashSet<_>>())
        .generic_attributes(ATTRS.iter().copied().collect::<HashSet<_>>())
        .url_schemes(["http", "https", "mailto", "data"].into_iter().collect())
        .url_relative(ammonia::UrlRelative::PassThrough)
        .link_rel(Some("noopener noreferrer"))
        .set_tag_attribute_value("img", "loading", "lazy")
        .strip_comments(true);
    let bb = base.clone();
    b.attribute_filter(move |tag, attr, value| {
        let img = tag == "img" || tag == "source";
        match attr {
            "href" | "src" | "poster" => resolve(bb.as_ref(), value, img).map(Cow::Owned),
            "srcset" => {
                let parts: Vec<String> = value
                    .split(',')
                    .filter_map(|p| {
                        let mut bits = p.split_whitespace();
                        let u = resolve(bb.as_ref(), bits.next()?, true)?;
                        Some(std::iter::once(u).chain(bits.map(String::from)).collect::<Vec<_>>().join(" "))
                    })
                    .collect();
                (!parts.is_empty()).then(|| Cow::Owned(parts.join(", ")))
            }
            _ => Some(Cow::Borrowed(value)),
        }
    });
    b.clean(content).to_string()
}

/// Texte brut d'un article : pour l'extrait de la liste et la recherche.
pub fn text_excerpt(content: &str, title: &str, n: usize) -> String {
    let t = re!(r"(?is)<script\b.*?</script\s*>|<style\b.*?</style\s*>").replace_all(content, " ");
    let t = re!(r"<[^>]+>").replace_all(&t, " ");
    let t = html_escape::decode_html_entities(&t);
    let t = re!(r"\s+").replace_all(&t, " ");
    let mut t: &str = t.trim();
    let title = title.trim();
    if !title.is_empty() {
        let tl = title.chars().count();
        let head: String = t.chars().take(tl).collect();
        if head.to_lowercase() == title.to_lowercase() {
            t = t[head.len()..].trim_start_matches(|c: char| " .:;,—–-".contains(c));
        }
    }
    truncate_chars(t, n).to_string()
}

const CSS: &str = r#"
:root { color-scheme: @scheme; }
html { font-size: @scale%; }
body { margin: 0; background: @bg; color: @fg; font: 17px/1.7 "Cantarell", "Inter", system-ui, sans-serif; -webkit-font-smoothing: antialiased; }
main { max-width: 740px; margin: 0 auto; padding: 34px 36px 60px; }
.src { display: flex; align-items: center; gap: 8px; color: @accent; font-size: 14px; font-weight: 600; }
.src img { width: 18px; height: 18px; border-radius: 4px; }
h1.t { font-size: 30px; line-height: 1.22; margin: 10px 0 8px; letter-spacing: -.01em; }
.meta { color: @muted; font-size: 14px; }
.hero { display: block; width: 100%; max-height: 360px; object-fit: cover; border-radius: 12px; margin: 22px 0 6px; }
.body { margin-top: 18px; overflow-wrap: anywhere; }
.body img, .body video { max-width: 100%; height: auto; border-radius: 8px; }
.body a { color: @accent; }
.body h1, .body h2, .body h3 { line-height: 1.3; margin: 1.4em 0 .5em; }
.body blockquote { margin: 1em 0; padding: .3em 1.1em; border-left: 4px solid @accent; background: @soft; border-radius: 0 8px 8px 0; color: @fg2; }
.body pre { background: @code; padding: 14px 16px; border-radius: 10px; overflow-x: auto; font-size: 14px; line-height: 1.5; }
.body code { font-family: "Source Code Pro", "DejaVu Sans Mono", monospace; font-size: .9em; }
.body :not(pre) > code { background: @code; padding: .1em .35em; border-radius: 5px; }
.body table { display: block; overflow-x: auto; border-collapse: collapse; }
.body th, .body td { border: 1px solid @line; padding: 6px 10px; }
.body figure { margin: 1.2em 0; }
.body figcaption { color: @muted; font-size: 14px; text-align: center; }
.foot { margin-top: 38px; padding-top: 18px; border-top: 1px solid @line; }
.foot a { display: inline-block; padding: 9px 16px; border-radius: 9px; background: @soft; color: @accent; text-decoration: none; font-weight: 600; }
.empty { display: flex; flex-direction: column; align-items: center; justify-content: center; height: 90vh; color: @muted; text-align: center; gap: 6px; font-size: 15px; }
.empty .e { font-size: 54px; margin-bottom: 8px; opacity: .8; }
kbd { font: 12px monospace; border: 1px solid @line; border-bottom-width: 2px; border-radius: 5px; padding: 1px 6px; color: @fg; }
"#;

const DARK: &[(&str, &str)] = &[
    ("scheme", "dark"), ("bg", "#1e1e1e"), ("fg2", "#d0d0d0"), ("fg", "#ececec"), ("muted", "#9a9a9a"), ("accent", "#78aeed"),
    ("soft", "rgba(120,174,237,.13)"), ("code", "#2b2b2b"), ("line", "#3a3a3a"),
];
const LIGHT: &[(&str, &str)] = &[
    ("scheme", "light"), ("bg", "#ffffff"), ("fg2", "#333"), ("fg", "#1f1f1f"), ("muted", "#6b6b6b"), ("accent", "#1c71d8"),
    ("soft", "rgba(28,113,216,.09)"), ("code", "#f3f3f3"), ("line", "#e2e2e2"),
];

pub fn page(body: &str, dark: bool, scale: i64) -> String {
    // « fg2 » avant « fg » : sinon @fg2 serait remplacé par la couleur de @fg suivie de « 2 »
    let mut css = CSS.replace("@scale", &scale.clamp(50, 300).to_string());
    for (k, v) in if dark { DARK } else { LIGHT } {
        css = css.replace(&format!("@{k}"), v);
    }
    format!(r#"<!doctype html><html lang="fr"><head><meta charset="utf-8"><style>{css}</style></head><body>{body}</body></html>"#)
}

const JOURS: [&str; 7] = ["lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche"];
const MOIS: [&str; 12] = ["janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre"];
const MOIS_COURTS: [&str; 12] = ["janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.", "déc."];

fn local(ts: i64) -> Option<DateTime<Local>> {
    Local.timestamp_opt(ts, 0).single()
}

pub fn long_date(ts: i64) -> String {
    let Some(d) = local(ts) else { return String::new() };
    format!(
        "{} {} {} {} à {:02}:{:02}",
        JOURS[d.weekday().num_days_from_monday() as usize],
        d.day(),
        MOIS[d.month0() as usize],
        d.year(),
        d.hour(),
        d.minute()
    )
}

/// Heure aujourd'hui, « hier », sinon jour et mois (comme FreshRSS).
pub fn short_date(ts: i64) -> String {
    short_date_at(ts, Local::now())
}

pub fn short_date_at(ts: i64, now: DateTime<Local>) -> String {
    let Some(d) = local(ts) else { return String::new() };
    let delta = (now.date_naive() - d.date_naive()).num_days();
    if delta == 0 {
        return format!("{:02}:{:02}", d.hour(), d.minute());
    }
    if delta == 1 {
        return "hier".into();
    }
    let s = format!("{} {}", d.day(), MOIS_COURTS[d.month0() as usize]);
    if d.year() == now.year() {
        s
    } else {
        format!("{s} {:02}", d.year() % 100)
    }
}

pub fn article_html(it: &Item, dark: bool, scale: i64, favicon_uri: Option<&str>) -> String {
    let date = if it.published != 0 { long_date(it.published) } else { String::new() };
    let meta = [it.author.as_str(), date.as_str()].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" · ");
    let body = if it.content.is_empty() {
        r#"<p style="opacity:.7">Pas de contenu dans le flux pour cet article.</p>"#.to_string()
    } else {
        sanitize(&it.content, &it.link)
    };
    let hero = match &it.image {
        Some(img) if !re!(r"(?i)<img\s").is_match(&it.content) => format!(r#"<img class="hero" src="{}" alt="">"#, esc(img)),
        _ => String::new(),
    };
    let icon = favicon_uri.filter(|u| !u.is_empty()).map(|u| format!(r#"<img src="{}" alt="">"#, esc(u))).unwrap_or_default();
    let foot = if it.link.is_empty() {
        String::new()
    } else {
        let src = if it.source.is_empty() { "le site" } else { &it.source };
        format!(r#"<div class="foot"><a href="{}">Lire l'article sur {} ↗</a></div>"#, esc(&it.link), esc(src))
    };
    page(
        &format!(
            r#"<main><div class="src">{icon}{}</div><h1 class="t">{}</h1><div class="meta">{}</div>{hero}<div class="body">{body}</div>{foot}</main>"#,
            esc(&it.source),
            esc(&it.title),
            esc(&meta)
        ),
        dark,
        scale,
    )
}

pub fn empty_html(dark: bool, connected: bool) -> String {
    let msg = if connected {
        concat!(
            r#"<div class="e">📖</div><div>Choisis un article dans la liste</div>"#,
            r#"<div style="margin-top:14px;line-height:2.2"><kbd>j</kbd> <kbd>k</kbd> suivant / précédent · <kbd>s</kbd> favori · "#,
            r#"<kbd>m</kbd> lu / non lu<br><kbd>o</kbd> ouvrir l'original · <kbd>l</kbd> lire plus tard · <kbd>r</kbd> actualiser</div>"#
        )
    } else {
        r#"<div class="e">🔌</div><div>Connecte ton serveur FreshRSS dans les préférences</div>"#
    };
    page(&format!(r#"<div class="empty">{msg}</div>"#), dark, 100)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes() {
        let h = sanitize(
            r#"<p onclick="x()">Salut <a href="/page" onmouseover="y">lien</a><script>alert(1)</script><a href="javascript:alert(2)">js</a>
               <img src="img.png" srcset="a.png 1x, javascript:x 2x"><iframe src="https://e"></iframe><img src="data:image/png;base64,AAA"><a href="data:text/html,x">d</a>
               <style>p{}</style><form><input name=x>texte de formulaire</form><unknown>gardé</unknown></p>"#,
            "https://site.org/blog/article",
        );
        assert!(!h.contains("onclick") && !h.contains("onmouseover"));
        assert!(!h.contains("alert") && !h.contains("javascript"));
        assert!(h.contains(r#"href="https://site.org/page""#), "{h}");
        assert!(h.contains(r#"src="https://site.org/blog/img.png""#), "{h}");
        assert!(h.contains(r#"srcset="https://site.org/blog/a.png 1x""#), "{h}");
        assert!(h.contains(r#"loading="lazy""#));
        assert!(h.contains("data:image/png;base64,AAA"));
        assert!(!h.contains("data:text"));
        assert!(!h.contains("iframe") && !h.contains("texte de formulaire") && !h.contains("p{}"));
        assert!(h.contains("gardé"));
    }

    #[test]
    fn excerpt() {
        assert_eq!(text_excerpt("<h1>Mon titre</h1><p>Le &amp; texte<script>x</script>  suit</p>", "mon titre", 220), "Le & texte suit");
        assert_eq!(text_excerpt("<p>ééééé</p>", "", 3), "ééé");
        assert_eq!(text_excerpt("<p>Évidemment oui</p>", "évidemment", 50), "oui");
    }

    #[test]
    fn dates() {
        let now = Local.with_ymd_and_hms(2026, 12, 3, 15, 0, 0).unwrap();
        let ts = |y, m, d, h, mi| Local.with_ymd_and_hms(y, m, d, h, mi, 0).unwrap().timestamp();
        assert_eq!(short_date_at(ts(2026, 12, 3, 9, 5), now), "09:05");
        assert_eq!(short_date_at(ts(2026, 12, 2, 23, 0), now), "hier");
        assert_eq!(short_date_at(ts(2026, 2, 7, 1, 0), now), "7 févr.");
        assert_eq!(short_date_at(ts(2025, 8, 1, 1, 0), now), "1 août 25");
        assert_eq!(long_date(ts(2026, 12, 3, 8, 4)), "jeudi 3 décembre 2026 à 08:04");
    }

    #[test]
    fn page_colours() {
        let p = page("", true, 120);
        assert!(p.contains("color: #d0d0d0") && p.contains("font-size: 120%") && !p.contains('@'));
    }
}
