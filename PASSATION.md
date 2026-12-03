# FeedRSS (application Linux / Fedora) : passation

Document de reprise du projet **FeedRSS**. À jour au 3 décembre 2026, version **2.0.0 (Rust)**.
Dépôt : **https://github.com/ankister/feedrss** (public, branche `main`). Les paquets RPM sont publiés dans les **Releases** GitHub.

## En bref

- Nom de l'application : **FeedRSS** (paquet et commande `feedrss`, identifiant `io.github.ankister.FeedRSS`). Elle s'appelait « Lecteur RSS » en version 1.0.
- Application GNOME native pour **Fedora**, qui se connecte **directement à un serveur FreshRSS** (API Google Reader).
- Écrite en **Rust** : gtk4-rs 0.11, libadwaita-rs 0.9, webkit6-rs 0.6, libsecret 0.9. La v1.0 en Python n'est plus maintenue.
- Licence GPL-3.0-or-later. Publiée sur GitHub le 3 décembre 2026 (ankister/feedrss).
- **Règle du projet : aucune adresse de serveur ni nom de domaine personnel** dans le code, la doc, les tests ou les exemples. On utilise des adresses génériques (`https://freshrss.example.com`, `example.org`, `127.0.0.1`).
- **Reprise de la v1** : au premier lancement, si `~/.config/feedrss/config.json` n'existe pas, FeedRSS copie `config.json` et `secrets.json` depuis `~/.config/lecteur-rss`. Les mots de passe du trousseau rangés sous l'ancien identifiant sont lus puis recopiés sous le nouveau.
- Le RPM remplace l'ancien paquet `lecteur-rss` (`Obsoletes: lecteur-rss < 2.0.0`).

## Fonctions

- Abonnements par catégorie (repliables) avec non lus, filtre « seulement les abonnements avec des non lus ».
- Liste détaillée (extrait, vignette recadrée) ou compacte (une ligne : point non lu, ☆, source, titre, date courte).
- Filtre Non lus / Tous, recherche dans les articles chargés (Ctrl+F), chargement de la suite en bas de liste.
- Lecture dans l'app : HTML nettoyé, JavaScript désactivé, liens ouverts dans le navigateur, thème clair / sombre, taille du texte réglable.
- Lu / non lu (envoi groupé après 0,8 s, et envoi des actions en attente à la fermeture), favoris, « tout marquer comme lu » (avec confirmation), synchronisés avec FreshRSS.
- Partage vers X, Mastodon, Threads, Bluesky : format modifiable (`{titre}`, `{lien}`, `{source}`, `\n`), compteur par réseau, ouverture dans le navigateur (pas de publication par API).
- « Lire plus tard » vers Karakeep : liste et tags facultatifs, sans doublon, marquage lu après l'ajout (option).
- Actualisation automatique (10 min par défaut), notification des nouveaux articles.
- Fenêtre étroite (< 1000 px) : abonnements en volet, barre réduite, icônes seules.
- Catégories et abonnements triés sans tenir compte des accents.
- **Mise à jour intégrée** : au démarrage (désactivable) ou via ☰ → « Rechercher des mises à jour », FeedRSS lit `GET https://api.github.com/repos/ankister/feedrss/releases/latest`. Si la version est plus récente, un bandeau propose : Installer / Voir sur GitHub / Ignorer cette version / Plus tard. Installer = télécharger le `.x86_64.rpm`, vérifier son SHA-256 avec le `SHA256SUMS` de la release (refus si absent ou différent), lancer `pkexec dnf install -y`, puis proposer de redémarrer (le programme se relance via `exec /usr/bin/feedrss`). Préversions et brouillons ignorés. Variable `FEEDRSS_UPDATE_API` pour pointer vers un faux GitHub (tests).
- Secrets dans le trousseau GNOME (libsecret), sinon `~/.config/feedrss/secrets.json` (droits 600). Réglages : `~/.config/feedrss/config.json`. Cache des images : `~/.cache/feedrss/images` (14 jours, ménage au démarrage).

Raccourcis : `j`/`k` · `s` favori · `m` lu / non lu · `o` original · `l` lire plus tard · `p` partager · `r` actualiser · `Ctrl+F` · `F9` · `Ctrl+,` · `Ctrl+?` · `Ctrl+Q`.

## Structure du code (environ 3 800 lignes dont tests)

```
feedrss/
├── Cargo.toml / Cargo.lock
├── src/
│   ├── main.rs              point d'entrée
│   ├── lib.rs
│   ├── api.rs               clients FreshRSS (GReader) et Karakeep, bloquants (ureq + rustls)
│   ├── config.rs            réglages JSON + secrets (libsecret, repli fichier), reprise de la v1
│   ├── article.rs           nettoyage HTML (ammonia), page de lecture, dates en français
│   ├── share.rs             texte de partage, comptage, adresses des réseaux
│   ├── update.rs            mise à jour depuis les releases GitHub
│   └── ui/
│       ├── mod.rs           Adw.Application, actions, aide des raccourcis, À propos, run()
│       ├── window.rs        fenêtre principale (abonnements | liste | lecture), clavier
│       ├── images.rs        cache favicons / vignettes
│       ├── share_dialog.rs  fenêtre de partage
│       ├── updates.rs       bandeau / fenêtres de mise à jour, redémarrage
│       └── prefs.rs         préférences (Compte, Affichage, Partage)
├── tests/
│   ├── api.rs               14 tests du client contre le faux serveur
│   ├── update.rs            test de la mise à jour (fausse release 9.9.0, paquet altéré refusé)
│   └── mock_server.py       faux FreshRSS + Karakeep + fausse release GitHub (demo / api-secret, clé kk-key)
├── .github/workflows/
│   ├── ci.yml               tests + clippy dans Fedora 44 à chaque envoi sur main
│   └── release.yml          tag vX.Y.Z → tests, RPM construit dans Fedora 44, release avec SHA256SUMS
├── data/                    .desktop, metainfo, icône SVG (io.github.ankister.FeedRSS.*)
├── feedrss.spec             paquet RPM (crates vendorisées, compilation hors ligne)
├── build-rpm.sh
├── README.md
└── LICENSE
```

### Points techniques à connaître

- **API FreshRSS** : `…/api/greader.php`, connexion `accounts/ClientLogin` avec le **mot de passe d'API**. Écritures : jeton `T` (`/token`), puis `/edit-tag` ou `/mark-all-as-read` (`ts` en microsecondes).
- **Piège déjà corrigé** : dans `/stream/contents/<flux>`, les `/` de l'identifiant ne sont **pas** encodés (`stream_path()` dans api.rs). Le faux serveur renvoie une erreur 400 si un `%2F` arrive.
- Flux acceptés : `all`, `starred`, `feed/<n>`, `user/-/label/<nom>` (`clean_stream()`).
- Le réseau tourne dans `gio::spawn_blocking`, le résultat revient dans l'interface via `glib::spawn_future_local` (`ui::run()`). Un compteur `gen` ignore les réponses d'un ancien filtre.
- L'état de la fenêtre est dans `RefCell<State>` : ne jamais garder un emprunt pendant un appel GTK qui peut émettre un signal.
- HTTP via rustls avec le magasin de certificats du système (un CA perso installé dans Fedora est reconnu). Option « certificat auto-signé » dans les préférences.
- Rust ≥ 1.92 requis. Dépendances de compilation Fedora : `cargo rust gcc gtk4-devel libadwaita-devel webkitgtk6.0-devel libsecret-devel`.

## Installer / construire

```bash
sudo dnf install ./feedrss-2.0.0-1.fc44.x86_64.rpm    # installer (remplace lecteur-rss)
sudo dnf remove feedrss                               # désinstaller

cargo run                                             # lancer depuis les sources
cargo test                                            # 28 tests (python3 requis pour le faux serveur)
sudo dnf install rpm-build && ./build-rpm.sh          # reconstruire le RPM (dist/)
```

Première connexion : FreshRSS → Administration → Authentification (autoriser l'API) ; Profil → Gestion de l'API (mot de passe d'API) ; dans FeedRSS : adresse du serveur (par exemple `https://freshrss.example.com`), utilisateur, mot de passe d'API, **Tester**.

### Publier une version

Changer la version dans `Cargo.toml`, `feedrss.spec` (+ `%changelog`) et la metainfo, `cargo build` (Cargo.lock), envoyer sur main, puis **Actions → Release → Run workflow** sur GitHub (crée le tag d'après Cargo.toml) ou `git tag vX.Y.Z && git push origin vX.Y.Z`. L'action refuse une version incohérente entre tag, Cargo.toml et spec. Les sessions Claude ne peuvent pas pousser de tags (refus du proxy) : utiliser le bouton.

## Vérifications faites (v2.0.0)

- 28 tests passent : 13 unitaires (dont versions, choix du paquet, SHA256SUMS), 1 test de mise à jour contre une fausse release (téléchargement, paquet altéré refusé, empreinte absente refusée, aucune release), et 14 contre le faux FreshRSS + Karakeep (connexion, mauvais mot de passe, API introuvable, serveur injoignable, arborescence, pagination, catégorie « Économie & co », favoris, flux invalide, lu / non lu, tout lu, Karakeep ajout + doublon + liste intelligente, mauvaise clé, images).
- App lancée en vraie fenêtre (Xvfb) contre le faux serveur : clair, sombre, compact, étroit, partage, préférences, « lire plus tard ». Reprise des réglages de la v1 vérifiée (connexion directe avec l'ancien dossier seul). Parcours de mise à jour vérifié en fenêtre avec un faux `pkexec` : bandeau, fenêtre avec notes de version, téléchargement vérifié, commande `dnf install -y <rpm>`, proposition de redémarrer.
- `.desktop` et metainfo validés. Le RPM indique bien qu'il remplace `lecteur-rss`.
- Le RPM des releases GitHub est construit dans un conteneur Fedora 44 par l'action « Release ».
- **Limites** : pas encore testé sur un vrai poste Fedora ni contre un vrai FreshRSS ; l'installation réelle par `pkexec dnf` n'a pas pu être essayée hors Fedora. En cas de souci : lancer `feedrss` dans un terminal.

## Pistes ouvertes

- Tester sur Fedora (F43 / F44) avec le vrai serveur FreshRSS.
- Paquet aarch64 dans les releases (runner ARM), signature GPG des RPM, Flatpak ou dépôt COPR.
- Publication directe en un clic sur les réseaux (existe dans le dashboard, pas dans l'app).
- Lecture des articles enregistrés dans Karakeep.
