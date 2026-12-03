//! Mises à jour depuis les releases GitHub du projet.
//!
//! 1. `check()` lit la dernière release publiée et la compare à la version en cours.
//! 2. `download()` récupère le paquet RPM de l'architecture courante et vérifie son
//!    empreinte SHA-256 (fichier `SHA256SUMS` de la release, ou empreinte fournie par GitHub).
//! 3. `install()` lance `pkexec dnf install` : Fedora demande le mot de passe administrateur.
//!
//! Toutes les fonctions sont bloquantes : l'interface les appelle via `ui::run`.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::api::{truncate_chars, ApiError, Result};

pub const REPO: &str = "ankister/feedrss";
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
const MAX_RPM: u64 = 200 * 1024 * 1024;

/// Adresse de l'API GitHub ; `FEEDRSS_UPDATE_API` permet de la remplacer (tests).
pub fn api_base() -> String {
    std::env::var("FEEDRSS_UPDATE_API").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "https://api.github.com".into())
}

pub fn releases_page() -> String {
    format!("https://github.com/{REPO}/releases")
}

#[derive(Debug, Clone, PartialEq)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: u64,
    /// « sha256:… » fourni par GitHub, s'il existe
    pub digest: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Release {
    pub version: String,
    pub notes: String,
    pub page: String,
    pub rpm: Option<Asset>,
    pub sums: Option<Asset>,
}

/// « v2.1.0 » → (2, 1, 0). Les préversions (« 2.1.0-rc1 ») sont ignorées.
pub fn parse_version(v: &str) -> Option<(u64, u64, u64)> {
    let v = v.trim().trim_start_matches(['v', 'V']);
    if v.contains('-') {
        return None;
    }
    let mut it = v.split('.').map(|p| p.parse::<u64>().ok());
    let r = (it.next()??, it.next().unwrap_or(Some(0))?, it.next().unwrap_or(Some(0))?);
    it.next().is_none().then_some(r)
}

pub fn is_newer(remote: &str, local: &str) -> bool {
    match (parse_version(remote), parse_version(local)) {
        (Some(r), Some(l)) => r > l,
        _ => false,
    }
}

fn arch() -> &'static str {
    std::env::consts::ARCH
}

fn asset(v: &Value) -> Asset {
    let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
    Asset { name: s("name"), url: s("browser_download_url"), size: v["size"].as_u64().unwrap_or(0), digest: v["digest"].as_str().map(String::from) }
}

/// Lit la réponse de `/releases/latest`.
pub fn parse_release(v: &Value, arch: &str) -> Option<Release> {
    let tag = v["tag_name"].as_str()?;
    if v["draft"].as_bool() == Some(true) || v["prerelease"].as_bool() == Some(true) {
        return None;
    }
    parse_version(tag)?;
    let assets: Vec<Asset> = v["assets"].as_array().into_iter().flatten().map(asset).collect();
    let suffix = format!(".{arch}.rpm");
    Some(Release {
        version: tag.trim_start_matches(['v', 'V']).to_string(),
        notes: truncate_chars(v["body"].as_str().unwrap_or("").trim(), 1500).to_string(),
        page: v["html_url"].as_str().map(String::from).unwrap_or_else(releases_page),
        rpm: assets.iter().find(|a| a.name.ends_with(&suffix) && !a.name.ends_with(".src.rpm")).cloned(),
        sums: assets.iter().find(|a| a.name == "SHA256SUMS").cloned(),
    })
}

fn agent(timeout: u64) -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(timeout)))
        .user_agent(crate::api::UA)
        .build()
        .into()
}

fn get(url: &str, limit: u64, timeout: u64) -> Result<(u16, Vec<u8>)> {
    let mut r = agent(timeout)
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| ApiError(format!("GitHub injoignable : {e}")))?;
    let st = r.status().as_u16();
    let mut data = Vec::new();
    r.body_mut()
        .as_reader()
        .take(limit + 1)
        .read_to_end(&mut data)
        .map_err(|e| ApiError(format!("Téléchargement interrompu : {e}")))?;
    if data.len() as u64 > limit {
        return Err(ApiError("Fichier trop gros".into()));
    }
    Ok((st, data))
}

/// Dernière release publiée si elle est plus récente que la version en cours.
pub fn check() -> Result<Option<Release>> {
    let (st, data) = get(&format!("{}/repos/{REPO}/releases/latest", api_base()), 2 * 1024 * 1024, 20)?;
    match st {
        404 => return Ok(None), // aucune release publiée
        403 | 429 => return Err(ApiError("GitHub limite les requêtes : réessaie plus tard".into())),
        s if s >= 400 => return Err(ApiError(format!("GitHub a répondu {s}"))),
        _ => {}
    }
    let v: Value = serde_json::from_slice(&data).map_err(|_| ApiError("Réponse illisible de GitHub".into()))?;
    Ok(parse_release(&v, arch()).filter(|r| is_newer(&r.version, CURRENT)))
}

/// Empreinte attendue d'un fichier dans un `SHA256SUMS` (format de `sha256sum`).
pub fn sum_for(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|l| {
        let mut p = l.split_whitespace();
        let (h, f) = (p.next()?, p.next()?);
        (f.trim_start_matches('*') == name && h.len() == 64).then(|| h.to_lowercase())
    })
}

pub fn sha256_hex(data: &[u8]) -> String {
    Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect()
}

/// Télécharge le paquet dans `dir` et vérifie son empreinte. Sans empreinte, on refuse.
pub fn download(rel: &Release, dir: &Path) -> Result<PathBuf> {
    let Some(rpm) = &rel.rpm else {
        return Err(ApiError(format!("Pas de paquet {} dans cette version : télécharge-la depuis GitHub", arch())));
    };
    if rpm.name.contains('/') || rpm.name.starts_with('.') {
        return Err(ApiError("Nom de fichier inattendu".into()));
    }
    let expected = match (&rel.sums, &rpm.digest) {
        (Some(s), _) => {
            let (st, data) = get(&s.url, 64 * 1024, 30)?;
            if st >= 400 {
                return Err(ApiError(format!("SHA256SUMS : GitHub a répondu {st}")));
            }
            sum_for(&String::from_utf8_lossy(&data), &rpm.name)
        }
        (None, Some(d)) => d.strip_prefix("sha256:").map(|h| h.to_lowercase()),
        _ => None,
    };
    let Some(expected) = expected else {
        return Err(ApiError("Empreinte SHA-256 introuvable : installation refusée par sécurité".into()));
    };
    let (st, data) = get(&rpm.url, MAX_RPM, 600)?;
    if st >= 400 {
        return Err(ApiError(format!("Téléchargement : GitHub a répondu {st}")));
    }
    if sha256_hex(&data) != expected {
        return Err(ApiError("Le paquet téléchargé ne correspond pas à son empreinte : installation annulée".into()));
    }
    std::fs::create_dir_all(dir).map_err(|e| ApiError(format!("Dossier de téléchargement : {e}")))?;
    // les anciens paquets téléchargés ne servent plus
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if e.path().extension().is_some_and(|x| x == "rpm") {
            let _ = std::fs::remove_file(e.path());
        }
    }
    let path = dir.join(&rpm.name);
    std::fs::write(&path, &data).map_err(|e| ApiError(format!("Écriture du paquet : {e}")))?;
    Ok(path)
}

/// Installe le paquet avec dnf ; Fedora affiche la demande de mot de passe administrateur.
pub fn install(rpm: &Path) -> Result<()> {
    let out = Command::new("pkexec").args(["dnf", "install", "-y"]).arg(rpm).output();
    let out = match out {
        Ok(o) => o,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(ApiError(format!("pkexec introuvable : installe le paquet à la main avec « sudo dnf install {} »", rpm.display())))
        }
        Err(e) => return Err(ApiError(format!("Impossible de lancer l'installation : {e}"))),
    };
    match out.status.code() {
        Some(0) => Ok(()),
        Some(126) | Some(127) => Err(ApiError("Installation annulée (mot de passe administrateur non saisi)".into())),
        _ => {
            let err = String::from_utf8_lossy(&out.stderr);
            let last = err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("erreur inconnue");
            Err(ApiError(format!("dnf a échoué : {}", truncate_chars(last.trim(), 200))))
        }
    }
}

/// Chemin du programme installé, pour le relancer après la mise à jour.
pub fn installed_binary() -> PathBuf {
    let p = PathBuf::from("/usr/bin/feedrss");
    if p.exists() {
        p
    } else {
        std::env::current_exe().unwrap_or(p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn versions() {
        assert_eq!(parse_version("v2.1.3"), Some((2, 1, 3)));
        assert_eq!(parse_version("2.1"), Some((2, 1, 0)));
        assert_eq!(parse_version("v2.1.0-rc1"), None);
        assert_eq!(parse_version("2.x"), None);
        assert_eq!(parse_version("1.2.3.4"), None);
        assert!(is_newer("v2.0.1", "2.0.0"));
        assert!(is_newer("2.10.0", "2.9.9"));
        assert!(!is_newer("v2.0.0", "2.0.0"));
        assert!(!is_newer("v1.9.0", "2.0.0"));
        assert!(!is_newer("nimporte", "2.0.0"));
    }

    #[test]
    fn release() {
        let v = json!({"tag_name": "v2.1.0", "html_url": "https://github.com/x/y/releases/tag/v2.1.0", "body": "Nouveautés",
            "assets": [
                {"name": "feedrss-2.1.0-1.fc44.src.rpm", "browser_download_url": "u0", "size": 1},
                {"name": "feedrss-2.1.0-1.fc44.aarch64.rpm", "browser_download_url": "u1", "size": 2},
                {"name": "feedrss-2.1.0-1.fc44.x86_64.rpm", "browser_download_url": "u2", "size": 3, "digest": "sha256:ab"},
                {"name": "SHA256SUMS", "browser_download_url": "u3", "size": 4}]});
        let r = parse_release(&v, "x86_64").unwrap();
        assert_eq!(r.version, "2.1.0");
        assert_eq!(r.rpm.as_ref().unwrap().url, "u2");
        assert_eq!(r.rpm.unwrap().digest.as_deref(), Some("sha256:ab"));
        assert_eq!(r.sums.unwrap().url, "u3");
        assert_eq!(parse_release(&v, "aarch64").unwrap().rpm.unwrap().url, "u1");
        assert!(parse_release(&v, "riscv64").unwrap().rpm.is_none());
        let mut pre = v.clone();
        pre["prerelease"] = json!(true);
        assert!(parse_release(&pre, "x86_64").is_none());
    }

    #[test]
    fn sums() {
        let h = "a".repeat(64);
        let s = format!("{h}  feedrss-2.1.0-1.fc44.x86_64.rpm\n{}  *autre.rpm\n", "b".repeat(64));
        assert_eq!(sum_for(&s, "feedrss-2.1.0-1.fc44.x86_64.rpm"), Some(h));
        assert_eq!(sum_for(&s, "autre.rpm"), Some("b".repeat(64)));
        assert_eq!(sum_for(&s, "absent.rpm"), None);
        assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}
