//! Clients réseau : FreshRSS (API Google Reader) et Karakeep (« lire plus tard »).
//!
//! Toutes les fonctions sont bloquantes : l'interface les appelle depuis un fil
//! d'exécution séparé (voir `ui::run`).

use std::fmt;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use regex::Regex;
use serde_json::{json, Value};

pub const UA: &str = concat!("FeedRSS/", env!("CARGO_PKG_VERSION"), " (+FreshRSS GReader)");
pub const READ: &str = "user/-/state/com.google/read";
pub const STAR: &str = "user/-/state/com.google/starred";
pub const ALL: &str = "user/-/state/com.google/reading-list";

/// Taille maximale d'une réponse JSON (100 articles avec leur contenu complet).
const MAX_BODY: u64 = 64 * 1024 * 1024;

/// Erreur lisible, affichée telle quelle à l'utilisateur.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiError(pub String);

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ApiError {}

pub type Result<T> = std::result::Result<T, ApiError>;

fn err<T>(msg: impl Into<String>) -> Result<T> {
    Err(ApiError(msg.into()))
}

// la regex est compilée une seule fois (OnceLock) : faux positif de clippy
#[allow(clippy::regex_creation_in_loops)]
macro_rules! re {
    ($s:expr) => {{
        static R: OnceLock<Regex> = OnceLock::new();
        R.get_or_init(|| Regex::new($s).unwrap())
    }};
}

// ---------------------------------------------------------------------------- HTTP

fn agent(insecure: bool, short: bool) -> &'static ureq::Agent {
    static AGENTS: [OnceLock<ureq::Agent>; 4] = [OnceLock::new(), OnceLock::new(), OnceLock::new(), OnceLock::new()];
    let i = (insecure as usize) * 2 + short as usize;
    AGENTS[i].get_or_init(|| {
        let tls = ureq::tls::TlsConfig::builder()
            .root_certs(ureq::tls::RootCerts::PlatformVerifier)
            .disable_verification(insecure)
            .build();
        ureq::Agent::config_builder()
            .tls_config(tls)
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(if short { 12 } else { 25 })))
            .user_agent(UA)
            .build()
            .into()
    })
}

enum Body<'a> {
    None,
    Form(String),
    Json(&'a Value),
}

fn request(method: &str, url: &str, body: Body, headers: &[(&str, &str)], insecure: bool, short: bool) -> Result<(u16, Vec<u8>)> {
    let a = agent(insecure, short);
    macro_rules! hdr {
        ($rb:expr) => {{
            let mut rb = $rb;
            for (k, v) in headers {
                rb = rb.header(*k, *v);
            }
            rb
        }};
    }
    let res = match (method, body) {
        ("GET", _) => hdr!(a.get(url)).call(),
        (m, Body::None) => match m {
            "PUT" => hdr!(a.put(url)).send_empty(),
            "DELETE" => hdr!(a.delete(url)).call(),
            _ => hdr!(a.post(url)).send_empty(),
        },
        (m, Body::Form(s)) => {
            let rb = if m == "PUT" { a.put(url) } else { a.post(url) };
            hdr!(rb).header("Content-Type", "application/x-www-form-urlencoded").send(s.as_bytes())
        }
        (m, Body::Json(v)) => {
            let rb = if m == "PUT" { a.put(url) } else { a.post(url) };
            hdr!(rb).header("Content-Type", "application/json").send(serde_json::to_vec(v).unwrap_or_default().as_slice())
        }
    };
    match res {
        Ok(mut r) => {
            let st = r.status().as_u16();
            let data = r
                .body_mut()
                .with_config()
                .limit(MAX_BODY)
                .read_to_vec()
                .map_err(|e| ApiError(format!("Erreur réseau : {e}")))?;
            Ok((st, data))
        }
        Err(e) => Err(net_error(e)),
    }
}

fn net_error(e: ureq::Error) -> ApiError {
    let s = e.to_string();
    let low = s.to_lowercase();
    if matches!(e, ureq::Error::Timeout(_)) {
        return ApiError("Le serveur ne répond pas (délai dépassé)".into());
    }
    if low.contains("certificate") || low.contains("unknownissuer") || low.contains("invalidcertificate") {
        return ApiError("Certificat HTTPS refusé (auto-signé ?). Coche « Accepter un certificat auto-signé » dans les préférences.".into());
    }
    match e {
        ureq::Error::HostNotFound => ApiError("Serveur injoignable : adresse introuvable".into()),
        ureq::Error::Io(_) | ureq::Error::ConnectionFailed => ApiError(format!("Serveur injoignable : {s}")),
        ureq::Error::BadUri(_) => ApiError("Adresse invalide".into()),
        _ => ApiError(format!("Erreur réseau : {s}")),
    }
}

fn now_usec() -> String {
    let d = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    format!("{}", d.as_micros())
}

fn form(pairs: &[(String, String)]) -> String {
    let mut s = url::form_urlencoded::Serializer::new(String::new());
    for (k, v) in pairs {
        s.append_pair(k, v);
    }
    s.finish()
}

fn has_scheme(u: &str) -> bool {
    re!(r"(?i)^https?://").is_match(u)
}

/// Comme `str[:n]` en Python : coupe sur une frontière de caractère.
pub fn truncate_chars(s: &str, n: usize) -> &str {
    match s.char_indices().nth(n) {
        Some((i, _)) => &s[..i],
        None => s,
    }
}

// ---------------------------------------------------------------------------- flux

/// Flux autorisés : tout, favoris, un abonnement (feed/12) ou une catégorie (user/-/label/Nom).
pub fn clean_stream(s: &str) -> Result<String> {
    let s = if s.is_empty() { "all" } else { s };
    match s {
        "all" => Ok(ALL.into()),
        "starred" => Ok(STAR.into()),
        _ if re!(r"^feed/\d{1,10}$").is_match(s) || re!(r"^user/-/label/[^\n]{1,200}$").is_match(s) => Ok(s.into()),
        _ => err("Flux inconnu"),
    }
}

/// Encodage d'un morceau de chemin, comme `urllib.parse.quote(p, safe='')`.
const SEGMENT: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'_').remove(b'.').remove(b'~');

/// Les « / » de l'identifiant restent tels quels : FreshRSS découpe le chemin dessus.
pub fn stream_path(stream: &str) -> String {
    stream.split('/').map(|p| utf8_percent_encode(p, SEGMENT).to_string()).collect::<Vec<_>>().join("/")
}

fn first_img(html: &str) -> Option<String> {
    let c = re!(r#"(?i)<img[^>]+src=["']([^"']+)["']"#).captures(html)?;
    let u = c.get(1)?.as_str();
    has_scheme(u).then(|| u.to_string())
}

// ---------------------------------------------------------------------------- modèles

#[derive(Debug, Clone, PartialEq)]
pub struct Feed {
    pub id: String,
    pub name: String,
    pub site: String,
    pub icon: String,
    pub unread: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Category {
    pub id: String,
    pub name: String,
    pub unread: i64,
    pub feeds: Vec<Feed>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tree {
    pub categories: Vec<Category>,
    pub unread: i64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Item {
    pub id: String,
    pub title: String,
    pub link: String,
    pub feed_id: String,
    pub source: String,
    pub author: String,
    pub published: i64,
    pub read: bool,
    pub starred: bool,
    pub image: Option<String>,
    pub content: String,
    /// Lien Karakeep une fois l'article enregistré.
    pub saved: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Page {
    pub items: Vec<Item>,
    pub continuation: Option<String>,
    pub loaded_at: String,
}

fn s(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

fn int(v: &Value) -> i64 {
    match v {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)).unwrap_or(0),
        Value::String(s) => s.trim().parse().unwrap_or(0),
        _ => 0,
    }
}

/// Clé de tri : minuscules sans accents (« Économie » se range avec les « e »).
pub fn sort_key(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.to_lowercase().chars() {
        match c {
            'à' | 'â' | 'ä' | 'á' | 'ã' | 'å' => out.push('a'),
            'é' | 'è' | 'ê' | 'ë' => out.push('e'),
            'î' | 'ï' | 'í' | 'ì' => out.push('i'),
            'ô' | 'ö' | 'ó' | 'ò' | 'õ' => out.push('o'),
            'ù' | 'û' | 'ü' | 'ú' => out.push('u'),
            'ç' => out.push('c'),
            'ÿ' => out.push('y'),
            'ñ' => out.push('n'),
            'œ' => out.push_str("oe"),
            'æ' => out.push_str("ae"),
            _ => out.push(c),
        }
    }
    out
}

fn first(v: &Value) -> Option<&Value> {
    v.as_array().and_then(|a| a.first())
}

// ---------------------------------------------------------------------------- FreshRSS

#[derive(Clone)]
pub struct FreshRss {
    pub base: String,
    user: String,
    password: String,
    pub insecure: bool,
    auth: Arc<Mutex<Option<String>>>,
}

/// Accepte l'adresse de FreshRSS ou celle de son API.
pub fn normalize_freshrss_url(url: &str) -> String {
    let mut u = url.trim().trim_end_matches('/').to_string();
    if !u.is_empty() && !has_scheme(&u) {
        u = format!("https://{u}");
    }
    let u = re!(r"(?i)/api/greader\.php.*$").replace(&u, "").into_owned();
    re!(r"/(i|p)/?$").replace(&u, "").into_owned()
}

impl FreshRss {
    pub fn new(url: &str, user: &str, api_password: &str, insecure: bool) -> Self {
        FreshRss {
            base: normalize_freshrss_url(url),
            user: user.to_string(),
            password: api_password.to_string(),
            insecure,
            auth: Arc::new(Mutex::new(None)),
        }
    }

    fn api(&self) -> String {
        format!("{}/api/greader.php", self.base)
    }

    fn token(&self) -> Option<String> {
        self.auth.lock().ok()?.clone()
    }

    fn set_token(&self, t: Option<String>) {
        if let Ok(mut a) = self.auth.lock() {
            *a = t;
        }
    }

    pub fn login(&self) -> Result<String> {
        if self.base.is_empty() || self.user.is_empty() || self.password.is_empty() {
            return err("Adresse, utilisateur ou mot de passe d'API manquant");
        }
        let body = form(&[("Email".into(), self.user.clone()), ("Passwd".into(), self.password.clone())]);
        let (st, data) = request("POST", &format!("{}/accounts/ClientLogin", self.api()), Body::Form(body), &[], self.insecure, false)?;
        match st {
            401 | 403 => {
                return err("Identifiants refusés : utilise le « mot de passe d'API » défini dans FreshRSS (Profil → Gestion de l'API), pas ton mot de passe habituel")
            }
            404 => return err("API introuvable : vérifie l'adresse et que l'accès par API est activé dans FreshRSS (Administration → Authentification)"),
            s if s >= 400 => return err(format!("FreshRSS a répondu {s}")),
            _ => {}
        }
        let text = String::from_utf8_lossy(&data);
        let Some(c) = re!(r"Auth=(\S+)").captures(&text) else {
            return err("Réponse de connexion inattendue : est-ce bien FreshRSS ?");
        };
        let t = c[1].to_string();
        self.set_token(Some(t.clone()));
        Ok(t)
    }

    fn auth_header(&self) -> Result<String> {
        let t = match self.token() {
            Some(t) => t,
            None => self.login()?,
        };
        Ok(format!("GoogleLogin auth={t}"))
    }

    fn get(&self, path: &str) -> Result<Value> {
        self.get_inner(path, true)
    }

    fn get_inner(&self, path: &str, retry: bool) -> Result<Value> {
        let auth = self.auth_header()?;
        let (st, data) = request("GET", &format!("{}/reader/api/0{path}", self.api()), Body::None, &[("Authorization", &auth)], self.insecure, false)?;
        if st == 401 && retry {
            self.set_token(None);
            return self.get_inner(path, false);
        }
        if st >= 400 {
            return err(format!("FreshRSS a répondu {st} sur {}", path.split('?').next().unwrap_or(path)));
        }
        if data.is_empty() {
            return Ok(json!({}));
        }
        serde_json::from_slice(&data).map_err(|_| ApiError("Réponse illisible de FreshRSS".into()))
    }

    fn post(&self, path: &str, fields: &[(String, String)]) -> Result<Vec<u8>> {
        self.post_inner(path, fields, true)
    }

    fn post_inner(&self, path: &str, fields: &[(String, String)], retry: bool) -> Result<Vec<u8>> {
        let auth = self.auth_header()?;
        let (st, tok) = request("GET", &format!("{}/reader/api/0/token", self.api()), Body::None, &[("Authorization", &auth)], self.insecure, false)?;
        if st == 401 && retry {
            self.set_token(None);
            return self.post_inner(path, fields, false);
        }
        let mut pairs = fields.to_vec();
        pairs.push(("T".into(), String::from_utf8_lossy(&tok).trim().to_string()));
        let (st, data) = request("POST", &format!("{}/reader/api/0{path}", self.api()), Body::Form(form(&pairs)), &[("Authorization", &auth)], self.insecure, false)?;
        if st >= 400 {
            return err(format!("FreshRSS a refusé l'action (HTTP {st})"));
        }
        Ok(data)
    }

    pub fn test(&self) -> Result<String> {
        self.login()?;
        let t = self.tree()?;
        let n: usize = t.categories.iter().map(|c| c.feeds.len()).sum();
        Ok(format!(
            "Connecté · {n} abonnement{} · {} non lu{}",
            if n > 1 { "s" } else { "" },
            t.unread,
            if t.unread > 1 { "s" } else { "" }
        ))
    }

    /// Catégories > abonnements avec le nombre de non lus.
    pub fn tree(&self) -> Result<Tree> {
        let subs = self.get("/subscription/list?output=json")?;
        let counts = self.get("/unread-count?output=json")?;
        let mut n = std::collections::HashMap::new();
        for u in counts["unreadcounts"].as_array().into_iter().flatten() {
            n.insert(s(&u["id"]), int(&u["count"]));
        }
        let mut cats: Vec<Category> = Vec::new();
        for sub in subs["subscriptions"].as_array().into_iter().flatten() {
            let id = s(&sub["id"]);
            if id.is_empty() {
                continue;
            }
            let cat = first(&sub["categories"]).cloned().unwrap_or(Value::Null);
            let mut cid = s(&cat["id"]);
            if cid.is_empty() {
                cid = "user/-/label/Sans catégorie".into();
            }
            let pos = match cats.iter().position(|c| c.id == cid) {
                Some(p) => p,
                None => {
                    let label = s(&cat["label"]);
                    let name = if label.is_empty() { cid.rsplit('/').next().unwrap_or(&cid).to_string() } else { label };
                    cats.push(Category { id: cid.clone(), name, unread: *n.get(&cid).unwrap_or(&0), feeds: vec![] });
                    cats.len() - 1
                }
            };
            let mut icon = s(&sub["iconUrl"]);
            if !icon.is_empty() && !re!(r"(?i)^https?:").is_match(&icon) {
                icon = url::Url::parse(&format!("{}/", self.base)).and_then(|b| b.join(&icon)).map(|u| u.to_string()).unwrap_or_default();
            }
            let title = s(&sub["title"]);
            cats[pos].feeds.push(Feed {
                name: if title.is_empty() { id.clone() } else { title },
                site: s(&sub["htmlUrl"]),
                icon,
                unread: *n.get(&id).unwrap_or(&0),
                id,
            });
        }
        cats.sort_by_key(|c| sort_key(&c.name));
        for c in &mut cats {
            c.feeds.sort_by_key(|f| sort_key(&f.name));
            if c.unread == 0 {
                c.unread = c.feeds.iter().map(|f| f.unread).sum();
            }
        }
        let unread = n.get(ALL).copied().unwrap_or_else(|| cats.iter().map(|c| c.unread).sum());
        Ok(Tree { categories: cats, unread })
    }

    pub fn stream(&self, stream: &str, unread_only: bool, count: i64, oldest_first: bool, cont: Option<&str>) -> Result<Page> {
        let st = clean_stream(stream)?;
        let mut q = vec![("n".to_string(), count.clamp(10, 100).to_string()), ("output".into(), "json".into())];
        if unread_only {
            q.push(("xt".into(), READ.into()));
        }
        if oldest_first {
            q.push(("r".into(), "o".into()));
        }
        if let Some(c) = cont.filter(|c| !c.is_empty()) {
            q.push(("c".into(), c.into()));
        }
        let r = self.get(&format!("/stream/contents/{}?{}", stream_path(&st), form(&q)))?;
        let mut items = Vec::new();
        for i in r["items"].as_array().into_iter().flatten() {
            let id = s(&i["id"]);
            if id.is_empty() {
                continue;
            }
            let mut content = s(&i["content"]["content"]);
            if content.is_empty() {
                content = s(&i["summary"]["content"]);
            }
            let content = truncate_chars(&content, 300_000).to_string();
            let cats: Vec<String> = i["categories"].as_array().into_iter().flatten().map(s).collect();
            let enc = i["enclosure"].as_array().into_iter().flatten().find(|e| {
                s(&e["type"]).starts_with("image/") && re!(r"(?i)^https?:").is_match(&s(&e["href"]))
            });
            let alt = first(&i["alternate"]).or_else(|| first(&i["canonical"]));
            let title = s(&i["title"]);
            items.push(Item {
                title: if title.is_empty() { "(sans titre)".into() } else { title },
                link: alt.map(|a| s(&a["href"])).unwrap_or_default(),
                feed_id: s(&i["origin"]["streamId"]),
                source: s(&i["origin"]["title"]),
                author: s(&i["author"]),
                published: int(&i["published"]),
                read: cats.iter().any(|c| c.ends_with("state/com.google/read")),
                starred: cats.iter().any(|c| c.ends_with("state/com.google/starred")),
                image: enc.map(|e| s(&e["href"])).or_else(|| first_img(&content)),
                content,
                saved: None,
                id,
            });
        }
        let cont = s(&r["continuation"]);
        Ok(Page { items, continuation: (!cont.is_empty()).then_some(cont), loaded_at: now_usec() })
    }

    pub fn mark(&self, ids: &[String], read: Option<bool>, starred: Option<bool>) -> Result<()> {
        let ids: Vec<&String> = ids.iter().take(200).collect();
        if ids.is_empty() {
            return Ok(());
        }
        for (flag, tag) in [(read, READ), (starred, STAR)] {
            if let Some(on) = flag {
                let mut f: Vec<(String, String)> = ids.iter().map(|i| ("i".to_string(), (*i).clone())).collect();
                f.push((if on { "a" } else { "r" }.into(), tag.into()));
                self.post("/edit-tag", &f)?;
            }
        }
        Ok(())
    }

    pub fn mark_all_read(&self, stream: &str, older_than_usec: Option<&str>) -> Result<()> {
        let ts = older_than_usec.filter(|t| !t.is_empty()).map(String::from).unwrap_or_else(now_usec);
        self.post("/mark-all-as-read", &[("s".into(), clean_stream(stream)?), ("ts".into(), ts)])?;
        Ok(())
    }
}

/// Télécharge une petite image (favicon, vignette) ; None en cas d'échec.
pub fn fetch_bytes(url: &str, insecure: bool, limit: usize) -> Option<Vec<u8>> {
    if !has_scheme(url) {
        return None;
    }
    let (st, data) = request("GET", url, Body::None, &[], insecure, true).ok()?;
    (st < 400 && data.len() <= limit && !data.is_empty()).then_some(data)
}

// ---------------------------------------------------------------------------- Karakeep

#[derive(Clone)]
pub struct Karakeep {
    pub base: String,
    key: String,
    list_name: String,
    tags: Vec<String>,
    insecure: bool,
    list_id: Arc<Mutex<Option<String>>>,
}

impl Karakeep {
    pub fn new(url: &str, api_key: &str, list_name: &str, tags: &str, insecure: bool) -> Self {
        let mut u = url.trim().trim_end_matches('/').to_string();
        if !u.is_empty() && !has_scheme(&u) {
            u = format!("https://{u}");
        }
        Karakeep {
            base: re!(r"(?i)/api/v1$").replace(&u, "").into_owned(),
            key: api_key.to_string(),
            list_name: list_name.trim().to_string(),
            tags: tags
                .split(',')
                .map(|t| t.trim().trim_start_matches('#').to_string())
                .filter(|t| !t.is_empty())
                .take(20)
                .collect(),
            insecure,
            list_id: Arc::new(Mutex::new(None)),
        }
    }

    pub fn configured(&self) -> bool {
        !self.base.is_empty() && !self.key.is_empty()
    }

    fn call(&self, method: &str, path: &str, body: Option<Value>) -> Result<(u16, Value)> {
        let auth = format!("Bearer {}", self.key);
        let b = match &body {
            Some(v) => Body::Json(v),
            None => Body::None,
        };
        let (st, out) = request(
            method,
            &format!("{}/api/v1{path}", self.base),
            b,
            &[("Authorization", &auth), ("Accept", "application/json")],
            self.insecure,
            false,
        )?;
        if st == 401 || st == 403 {
            return err("Clé d'API Karakeep refusée");
        }
        if st >= 400 {
            let msg = match serde_json::from_slice::<Value>(&out) {
                Ok(v) => s(&v["message"]),
                Err(_) => truncate_chars(&String::from_utf8_lossy(&out), 120).to_string(),
            };
            return err(format!("Karakeep a répondu {st}{}", if msg.is_empty() { String::new() } else { format!(" : {msg}") }));
        }
        let v = if out.is_empty() {
            json!({})
        } else {
            serde_json::from_slice(&out).map_err(|_| ApiError("Réponse illisible de Karakeep".into()))?
        };
        Ok((st, v))
    }

    pub fn test(&self) -> Result<String> {
        let (_, r) = self.call("GET", "/lists", None)?;
        let n = r["lists"].as_array().map(|a| a.len()).unwrap_or(0);
        Ok(format!("Connecté · {n} liste{}", if n > 1 { "s" } else { "" }))
    }

    fn list(&self) -> Result<Option<String>> {
        if self.list_name.is_empty() {
            return Ok(None);
        }
        if let Some(id) = self.list_id.lock().ok().and_then(|l| l.clone()) {
            return Ok(Some(id));
        }
        let (_, r) = self.call("GET", "/lists", None)?;
        let want = self.list_name.to_lowercase();
        let found = r["lists"].as_array().into_iter().flatten().find(|l| s(&l["name"]).to_lowercase() == want).cloned();
        let found = match found {
            Some(l) if s(&l["type"]) == "smart" => return err(format!("« {} » est une liste intelligente", self.list_name)),
            Some(l) => l,
            None => self.call("POST", "/lists", Some(json!({"name": self.list_name, "icon": "📚", "type": "manual"})))?.1,
        };
        let id = s(&found["id"]);
        if id.is_empty() {
            return err("Liste Karakeep sans identifiant");
        }
        if let Ok(mut l) = self.list_id.lock() {
            *l = Some(id.clone());
        }
        Ok(Some(id))
    }

    /// Enregistre l'article. Renvoie (existait_déjà, lien_karakeep, avertissement).
    pub fn save(&self, url: &str, title: &str) -> Result<(bool, String, String)> {
        let mut body = json!({"type": "link", "url": url, "source": "api"});
        if !title.is_empty() {
            body["title"] = Value::String(truncate_chars(title, 500).to_string());
        }
        let (st, b) = self.call("POST", "/bookmarks", Some(body))?;
        let id = s(&b["id"]);
        if id.is_empty() {
            return err("Karakeep n'a pas renvoyé d'identifiant");
        }
        let mut warn = Vec::new();
        if !self.tags.is_empty() {
            let tags: Vec<Value> = self.tags.iter().map(|t| json!({"tagName": t})).collect();
            if let Err(e) = self.call("POST", &format!("/bookmarks/{id}/tags"), Some(json!({"tags": tags}))) {
                warn.push(format!("tags non ajoutés ({e})"));
            }
        }
        match self.list() {
            Ok(Some(lid)) => {
                if let Err(e) = self.call("PUT", &format!("/lists/{lid}/bookmarks/{id}"), None) {
                    warn.push(format!("liste non mise à jour ({e})"));
                }
            }
            Ok(None) => {}
            Err(e) => warn.push(format!("liste non mise à jour ({e})")),
        }
        Ok((st == 200, format!("{}/dashboard/preview/{id}", self.base), warn.join(" ; ")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streams() {
        assert_eq!(clean_stream("all").unwrap(), ALL);
        assert_eq!(clean_stream("").unwrap(), ALL);
        assert_eq!(clean_stream("starred").unwrap(), STAR);
        assert_eq!(clean_stream("feed/12").unwrap(), "feed/12");
        assert_eq!(clean_stream("user/-/label/Actu tech").unwrap(), "user/-/label/Actu tech");
        assert!(clean_stream("feed/abc").is_err());
        assert!(clean_stream("../../etc").is_err());
        assert!(clean_stream("user/-/label/a\nb").is_err());
    }

    #[test]
    fn paths_keep_slashes() {
        assert_eq!(stream_path("feed/12"), "feed/12");
        assert_eq!(stream_path("user/-/label/Économie & co"), "user/-/label/%C3%89conomie%20%26%20co");
        assert_eq!(stream_path(ALL), "user/-/state/com.google/reading-list");
    }

    #[test]
    fn urls() {
        assert_eq!(normalize_freshrss_url("freshrss.example.com/"), "https://freshrss.example.com");
        assert_eq!(normalize_freshrss_url("https://x.org/rss/api/greader.php/reader"), "https://x.org/rss");
        assert_eq!(normalize_freshrss_url("https://x.org/i/"), "https://x.org");
        assert_eq!(Karakeep::new("kk.local/api/v1", "k", "", " #a, b ,,", false).tags, vec!["a", "b"]);
        assert_eq!(Karakeep::new("kk.local/api/v1/", "k", "", "", false).base, "https://kk.local");
    }

    #[test]
    fn images() {
        assert_eq!(first_img(r#"<p><IMG class=x src="https://a/b.jpg"></p>"#).as_deref(), Some("https://a/b.jpg"));
        assert_eq!(first_img(r#"<img src="/rel.jpg">"#), None);
        assert_eq!(truncate_chars("éèà", 2), "éè");
    }
}
