//! Tests du client contre un faux FreshRSS + Karakeep (tests/mock_server.py, nécessite python3).

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};

use feedrss::api::{fetch_bytes, FreshRss, Karakeep, ALL};

struct Mock {
    child: Child,
    url: String,
}

impl Drop for Mock {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn mock() -> Mock {
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/mock_server.py");
    let mut child = Command::new("python3").args(["-I", script, "0"]).stdout(Stdio::piped()).spawn().expect("python3 requis pour les tests");
    let mut line = String::new();
    BufReader::new(child.stdout.as_mut().unwrap()).read_line(&mut line).unwrap();
    Mock { url: format!("http://127.0.0.1:{}", line.trim()), child }
}

fn client(m: &Mock) -> FreshRss {
    FreshRss::new(&format!("{}/api/greader.php", m.url), "demo", "api-secret", false)
}

#[test]
fn connexion_et_resume() {
    let m = mock();
    let msg = client(&m).test().unwrap();
    assert!(msg.starts_with("Connecté · 6 abonnements · "), "{msg}");
}

#[test]
fn mauvais_mot_de_passe() {
    let m = mock();
    let e = FreshRss::new(&m.url, "demo", "faux", false).test().unwrap_err();
    assert!(e.0.contains("mot de passe d'API"), "{e}");
}

#[test]
fn identifiants_manquants() {
    let e = FreshRss::new("", "demo", "x", false).login().unwrap_err();
    assert!(e.0.contains("manquant"));
}

#[test]
fn api_introuvable() {
    let m = mock();
    let e = FreshRss::new(&format!("{}/pas-freshrss", m.url), "demo", "api-secret", false).login().unwrap_err();
    assert!(e.0.starts_with("API introuvable"), "{e}");
}

#[test]
fn serveur_injoignable() {
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let e = FreshRss::new(&format!("http://127.0.0.1:{port}"), "demo", "x", false).login().unwrap_err();
    assert!(e.0.starts_with("Serveur injoignable"), "{e}");
}

#[test]
fn arborescence() {
    let m = mock();
    let t = client(&m).tree().unwrap();
    let names: Vec<&str> = t.categories.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["Économie & co", "Tech", "Ville"], "tri sans tenir compte des accents");
    let tech = &t.categories[1];
    assert_eq!(tech.feeds.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["Fedora Magazine", "LinuxFr.org", "Phoronix"]);
    // icône relative résolue par rapport à l'adresse de FreshRSS
    assert_eq!(tech.feeds[1].icon, format!("{}/f.php?fav", m.url));
    let sum: i64 = t.categories.iter().map(|c| c.unread).sum();
    assert_eq!(t.unread, sum);
    assert!(t.unread > 0);
}

#[test]
fn pagination_sans_doublon() {
    let m = mock();
    let c = client(&m);
    let total = c.tree().unwrap().unread;
    let mut seen = std::collections::HashSet::new();
    let mut cont: Option<String> = None;
    let mut pages = 0;
    loop {
        let p = c.stream("all", true, 10, false, cont.as_deref()).unwrap();
        pages += 1;
        for i in &p.items {
            assert!(!i.read);
            assert!(seen.insert(i.id.clone()), "doublon {}", i.id);
        }
        cont = p.continuation;
        if cont.is_none() {
            break;
        }
    }
    assert_eq!(seen.len() as i64, total);
    assert!(pages >= 3);
}

#[test]
fn categorie_avec_accent_espace_et_esperluette() {
    let m = mock();
    let p = client(&m).stream("user/-/label/Économie & co", false, 40, false, None).unwrap();
    assert!(!p.items.is_empty());
    assert!(p.items.iter().all(|i| i.source == "Les Échos"));
}

#[test]
fn abonnement_favoris_et_contenu() {
    let m = mock();
    let c = client(&m);
    let p = c.stream("feed/2", false, 40, true, None).unwrap();
    assert!(p.items.iter().all(|i| i.feed_id == "feed/2"));
    assert!(p.items.windows(2).all(|w| w[0].published <= w[1].published), "plus anciens d'abord");
    let s = c.stream("starred", false, 40, false, None).unwrap();
    assert_eq!(s.items.len(), 2);
    assert!(s.items.iter().all(|i| i.starred));
    let with_img = c.stream("all", false, 40, false, None).unwrap().items.into_iter().find(|i| i.content.contains("<img")).unwrap();
    assert_eq!(with_img.image, Some(format!("{}/img/thumb.jpg", m.url)), "vignette tirée du contenu");
    assert!(with_img.link.starts_with("https://example.org/"));
}

#[test]
fn flux_invalide_refuse() {
    let m = mock();
    for bad in ["feed/x", "user/-/state/com.google/read", "../etc", "label/Tech"] {
        assert_eq!(client(&m).stream(bad, true, 10, false, None).unwrap_err().0, "Flux inconnu");
    }
}

#[test]
fn lu_non_lu_et_favori() {
    let m = mock();
    let c = client(&m);
    let before = c.tree().unwrap().unread;
    let ids: Vec<String> = c.stream("all", true, 10, false, None).unwrap().items.iter().take(3).map(|i| i.id.clone()).collect();
    c.mark(&ids, Some(true), None).unwrap();
    assert_eq!(c.tree().unwrap().unread, before - 3);
    c.mark(&ids[..1], Some(false), Some(true)).unwrap();
    assert_eq!(c.tree().unwrap().unread, before - 2);
    let starred = c.stream("starred", false, 40, false, None).unwrap();
    assert!(starred.items.iter().any(|i| i.id == ids[0]));
    c.mark(&ids[..1], None, Some(false)).unwrap();
    assert!(!c.stream("starred", false, 40, false, None).unwrap().items.iter().any(|i| i.id == ids[0]));
}

#[test]
fn tout_marquer_comme_lu() {
    let m = mock();
    let c = client(&m);
    let p = c.stream("user/-/label/Tech", true, 10, false, None).unwrap();
    c.mark_all_read("user/-/label/Tech", Some(&p.loaded_at)).unwrap();
    let t = c.tree().unwrap();
    assert_eq!(t.categories.iter().find(|x| x.name == "Tech").unwrap().unread, 0);
    assert!(t.unread > 0, "les autres catégories ne bougent pas");
    assert!(c.stream("user/-/label/Tech", true, 10, false, None).unwrap().items.is_empty());
    c.mark_all_read("all", None).unwrap();
    assert_eq!(c.tree().unwrap().unread, 0);
    assert!(c.stream(ALL, true, 10, false, None).is_err(), "l'identifiant brut n'est pas accepté");
}

#[test]
fn karakeep_ajout_puis_doublon() {
    let m = mock();
    let k = Karakeep::new(&format!("{}/api/v1", m.url), "kk-key", "À lire", "#rss, veille", false);
    assert_eq!(k.test().unwrap(), "Connecté · 2 listes");
    let (existed, link, warn) = k.save("https://example.org/a", "Titre").unwrap();
    assert!(!existed);
    assert_eq!(warn, "");
    assert_eq!(link, format!("{}/dashboard/preview/bm1", m.url));
    let (existed, _, _) = k.save("https://example.org/a", "Titre").unwrap();
    assert!(existed, "statut 200 = déjà enregistré");
    // nouvelle liste créée à la volée ; liste intelligente refusée sans faire échouer l'ajout
    let (_, _, warn) = Karakeep::new(&m.url, "kk-key", "Nouvelle", "", false).save("https://example.org/b", "").unwrap();
    assert_eq!(warn, "");
    let (_, _, warn) = Karakeep::new(&m.url, "kk-key", "auto", "", false).save("https://example.org/c", "").unwrap();
    assert!(warn.contains("liste intelligente"), "{warn}");
}

#[test]
fn karakeep_mauvaise_cle_et_images() {
    let m = mock();
    assert_eq!(Karakeep::new(&m.url, "faux", "", "", false).test().unwrap_err().0, "Clé d'API Karakeep refusée");
    let png = fetch_bytes(&format!("{}/img/fav.png", m.url), false, 2_000_000).unwrap();
    assert_eq!(&png[1..4], b"PNG");
    assert!(fetch_bytes(&format!("{}/img/fav.png", m.url), false, 10).is_none(), "limite de taille");
    assert!(fetch_bytes(&format!("{}/rien", m.url), false, 2_000_000).is_none());
    assert!(fetch_bytes("file:///etc/passwd", false, 2_000_000).is_none());
}
