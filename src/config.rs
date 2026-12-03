//! Réglages (~/.config/feedrss/config.json) et secrets (trousseau GNOME via libsecret).
//!
//! Le format du fichier est celui de la version 1.0 (« Lecteur RSS ») : au premier
//! lancement, ses réglages (~/.config/lecteur-rss) et ses mots de passe sont repris.
//! Si le trousseau n'est pas disponible, les secrets vont dans un fichier lisible par
//! toi seul (~/.config/feedrss/secrets.json, droits 600).

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::Write;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

pub const APP_ID: &str = "io.github.ankister.FeedRSS";
/// Identifiant et dossier de la version 1.0, pour reprendre ses réglages et ses secrets.
const OLD_APP_ID: &str = "io.github.ankister.LecteurRSS";
const OLD_DIR: &str = "lecteur-rss";
pub const NETWORKS: [&str; 4] = ["X", "Mastodon", "Threads", "Bluesky"];

pub fn config_dir() -> PathBuf {
    gtk::glib::user_config_dir().join("feedrss")
}

pub fn cache_dir() -> PathBuf {
    gtk::glib::user_cache_dir().join("feedrss")
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    pub url: String,
    pub user: String,
    pub insecure: bool,
    pub refresh_minutes: i64,
    pub notify: bool,
    pub compact: bool,
    pub unread_only: bool,
    pub oldest_first: bool,
    pub page_size: i64,
    pub show_images: bool,
    pub mark_on_open: bool,
    pub stream: String,
    pub collapsed: Vec<String>,
    pub pane: i32,
    pub width: i32,
    pub height: i32,
    pub maximized: bool,
    pub share_template: String,
    pub share_networks: Vec<String>,
    pub mastodon_instance: String,
    pub karakeep_url: String,
    pub karakeep_list: String,
    pub karakeep_tags: String,
    pub karakeep_insecure: bool,
    pub karakeep_read: bool,
    pub font_scale: i64,
    pub check_updates: bool,
    /// version proposée que l'utilisateur a choisi d'ignorer
    pub skipped_version: String,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            url: String::new(),
            user: String::new(),
            insecure: false,
            refresh_minutes: 10,
            notify: true,
            compact: false,
            unread_only: true,
            oldest_first: false,
            page_size: 40,
            show_images: true,
            mark_on_open: true,
            stream: "all".into(),
            collapsed: vec![],
            pane: 380,
            width: 1280,
            height: 820,
            maximized: false,
            share_template: "{titre} - {lien}".into(),
            share_networks: NETWORKS.iter().map(|s| s.to_string()).collect(),
            mastodon_instance: String::new(),
            karakeep_url: String::new(),
            karakeep_list: String::new(),
            karakeep_tags: String::new(),
            karakeep_insecure: false,
            karakeep_read: true,
            font_scale: 100,
            check_updates: true,
            skipped_version: String::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Service {
    FreshRss,
    Karakeep,
}

impl Service {
    fn key(self) -> &'static str {
        match self {
            Service::FreshRss => "freshrss",
            Service::Karakeep => "karakeep",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretStore {
    Keyring,
    File,
}

impl Config {
    fn path() -> PathBuf {
        config_dir().join("config.json")
    }

    /// Copie config.json et secrets.json de la version 1.0 si FeedRSS n'a pas encore de réglages.
    fn migrate() {
        let old = gtk::glib::user_config_dir().join(OLD_DIR);
        if Self::path().exists() || !old.join("config.json").exists() {
            return;
        }
        for f in ["config.json", "secrets.json"] {
            if let Ok(data) = fs::read(old.join(f)) {
                use std::os::unix::fs::OpenOptionsExt;
                let mode = if f == "secrets.json" { 0o600 } else { 0o644 };
                if let Ok(mut out) = fs::OpenOptions::new().write(true).create_new(true).mode(mode).open(config_dir().join(f)) {
                    let _ = out.write_all(&data);
                }
            }
        }
    }

    pub fn load() -> Self {
        let _ = fs::create_dir_all(config_dir());
        Self::migrate();
        let _ = fs::create_dir_all(cache_dir());
        Self::from_json(&fs::read_to_string(Self::path()).unwrap_or_default())
    }

    /// Une valeur illisible n'empêche pas de lire les autres : elle reprend sa valeur par défaut.
    pub fn from_json(text: &str) -> Self {
        let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(text) else {
            return Config::default();
        };
        let mut base = serde_json::to_value(Config::default()).unwrap();
        for (k, v) in map {
            if let Some(slot) = base.get_mut(&k) {
                let old = std::mem::replace(slot, v);
                if serde_json::from_value::<Config>(base.clone()).is_err() {
                    base[&k] = old;
                }
            }
        }
        serde_json::from_value(base).unwrap_or_default()
    }

    pub fn save(&self) {
        let p = Self::path();
        let tmp = p.with_extension("json.tmp");
        let Ok(text) = serde_json::to_string_pretty(self) else { return };
        if fs::write(&tmp, text).is_ok() {
            let _ = fs::rename(&tmp, &p);
        }
    }

    fn account(&self, service: Service) -> String {
        match service {
            Service::FreshRss => self.user.clone(),
            Service::Karakeep => "api".into(),
        }
    }

    // ---- secrets : mot de passe d'API FreshRSS, clé Karakeep ----
    fn schema_named(name: &str) -> libsecret::Schema {
        let mut attrs = HashMap::new();
        attrs.insert("service", libsecret::SchemaAttributeType::String);
        attrs.insert("account", libsecret::SchemaAttributeType::String);
        libsecret::Schema::new(name, libsecret::SchemaFlags::NONE, attrs)
    }

    fn schema() -> libsecret::Schema {
        Self::schema_named(APP_ID)
    }

    fn file_secrets() -> BTreeMap<String, String> {
        fs::read_to_string(config_dir().join("secrets.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    fn write_file_secrets(s: &BTreeMap<String, String>) -> std::io::Result<()> {
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(config_dir().join("secrets.json"))?;
        f.write_all(serde_json::to_string(s).unwrap_or_default().as_bytes())
    }

    pub fn get_secret(&self, service: Service) -> String {
        let account = self.account(service);
        let mut attrs = HashMap::new();
        attrs.insert("service", service.key());
        attrs.insert("account", account.as_str());
        if let Ok(Some(v)) = libsecret::password_lookup_sync(Some(&Self::schema()), attrs.clone(), gtk::gio::Cancellable::NONE) {
            return v.to_string();
        }
        // mot de passe enregistré par la version 1.0 : recopié sous le nom FeedRSS
        if let Ok(Some(v)) = libsecret::password_lookup_sync(Some(&Self::schema_named(OLD_APP_ID)), attrs, gtk::gio::Cancellable::NONE) {
            self.set_secret(service, &v);
            return v.to_string();
        }
        Self::file_secrets().remove(service.key()).unwrap_or_default()
    }

    pub fn set_secret(&self, service: Service, value: &str) -> SecretStore {
        let account = self.account(service);
        let mut attrs = HashMap::new();
        attrs.insert("service", service.key());
        attrs.insert("account", account.as_str());
        let label = match service {
            Service::FreshRss => "FeedRSS — mot de passe d'API FreshRSS",
            Service::Karakeep => "FeedRSS — clé d'API Karakeep",
        };
        let stored = libsecret::password_store_sync(
            Some(&Self::schema()),
            attrs,
            Some(libsecret::COLLECTION_DEFAULT),
            label,
            value,
            gtk::gio::Cancellable::NONE,
        );
        let mut s = Self::file_secrets();
        if stored.is_ok() {
            // le trousseau a pris le relais : on efface la copie fichier
            if s.remove(service.key()).is_some() {
                let _ = Self::write_file_secrets(&s);
            }
            SecretStore::Keyring
        } else {
            s.insert(service.key().into(), value.into());
            let _ = Self::write_file_secrets(&s);
            SecretStore::File
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_python_config() {
        let c = Config::from_json(r#"{"url": "https://freshrss.example.com", "page_size": 60, "collapsed": ["user/-/label/Sport"], "inconnu": 1, "pane": "abc"}"#);
        assert_eq!(c.url, "https://freshrss.example.com");
        assert_eq!(c.page_size, 60);
        assert_eq!(c.collapsed, vec!["user/-/label/Sport"]);
        assert_eq!(c.pane, 380, "valeur invalide → valeur par défaut");
        assert_eq!(c.refresh_minutes, 10);
        assert_eq!(Config::from_json("pas du json"), Config::default());
    }
}
