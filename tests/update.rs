//! Mise à jour contre une fausse release GitHub (tests/mock_server.py, nécessite python3).

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};

use feedrss::update;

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
    let mut child = Command::new("python3").args(["-I", script, "0"]).stdout(Stdio::piped()).spawn().expect("python3 requis");
    let mut line = String::new();
    BufReader::new(child.stdout.as_mut().unwrap()).read_line(&mut line).unwrap();
    Mock { url: format!("http://127.0.0.1:{}", line.trim()), child }
}

#[test]
fn verifie_telecharge_et_refuse_un_paquet_altere() {
    if std::env::consts::ARCH != "x86_64" {
        return; // la fausse release ne contient qu'un paquet x86_64
    }
    let m = mock();
    // seul test de ce fichier : la variable d'environnement ne gêne aucun autre test
    std::env::set_var("FEEDRSS_UPDATE_API", &m.url);
    let rel = update::check().unwrap().expect("9.9.0 est plus récente");
    assert_eq!(rel.version, "9.9.0");
    assert!(rel.notes.contains("Nouvelle fonction A"));
    assert!(rel.rpm.as_ref().unwrap().name.ends_with(".x86_64.rpm"));

    let dir = std::env::temp_dir().join(format!("feedrss-maj-{}", std::process::id()));
    let path = update::download(&rel, &dir).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"FAUX-RPM-".repeat(500));

    // empreinte qui ne correspond pas : rien n'est écrit
    let mut bad = rel.clone();
    bad.sums.as_mut().unwrap().url = format!("{}/dl/BADSUMS", m.url);
    std::fs::remove_file(&path).unwrap();
    let e = update::download(&bad, &dir).unwrap_err();
    assert!(e.0.contains("ne correspond pas"), "{e}");
    assert!(!path.exists());

    // aucune empreinte disponible : refus
    let mut none = rel.clone();
    none.sums = None;
    none.rpm.as_mut().unwrap().digest = None;
    assert!(update::download(&none, &dir).unwrap_err().0.contains("introuvable"));
    let _ = std::fs::remove_dir_all(&dir);

    // aucune release publiée : pas d'erreur
    std::env::set_var("FEEDRSS_UPDATE_API", format!("{}/rien", m.url));
    assert_eq!(update::check().unwrap(), None);
}
