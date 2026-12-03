# FeedRSS

Lecteur de flux natif GNOME (GTK4 + libadwaita) pour **FreshRSS**, pensé pour Fedora et écrit en **Rust**.
Il se connecte directement à FreshRSS par son API Google Reader : pas besoin d'autre serveur.

## Fonctions

- Catégories et abonnements avec le nombre de non lus (repliables, filtre « seulement les non lus »)
- Liste détaillée (extrait, vignette) ou compacte (une ligne par article, comme dans FreshRSS)
- Lecture dans l'application : texte nettoyé, sans JavaScript ; les liens s'ouvrent dans le navigateur
- Lu / non lu, favoris et « tout marquer comme lu », synchronisés avec FreshRSS
- Recherche dans les articles chargés, chargement automatique de la suite
- Partage vers X, Mastodon, Threads et Bluesky avec texte modifiable (format enregistrable)
- « Lire plus tard » avec Karakeep (liste et tags facultatifs, sans doublon)
- Actualisation automatique et notification des nouveaux articles
- Thème clair / sombre du système, fenêtre étroite prise en charge

## Installation (Fedora 43 et plus récent)

Télécharger le fichier `feedrss-….x86_64.rpm` de la [dernière version](https://github.com/ankister/feedrss/releases/latest), puis :

```bash
sudo dnf install ./feedrss-2.0.0-1.fc44.x86_64.rpm
```

`dnf` installe aussi les bibliothèques nécessaires (gtk4, libadwaita, webkitgtk6.0, libsecret).
Le paquet remplace l'ancienne version 1.0 (paquet `lecteur-rss`) : ses réglages et mots de passe sont repris au premier lancement.

Désinstallation : `sudo dnf remove feedrss`

## Mises à jour

FeedRSS regarde au démarrage si une nouvelle version est publiée sur GitHub (désactivable dans les préférences ;
« Rechercher des mises à jour » dans le menu ☰ pour le faire à la main). Quand une version est disponible, un bandeau
propose de l'installer : FeedRSS télécharge le paquet RPM, vérifie son empreinte SHA-256 (fichier `SHA256SUMS` de la
release), puis l'installe avec `dnf` après la demande du mot de passe administrateur, et propose de redémarrer.
Une version peut aussi être ignorée.

## Première connexion

1. Dans FreshRSS : **Administration → Authentification**, cocher « Autoriser l'accès par API ».
2. Dans FreshRSS : **Profil → Gestion de l'API**, définir un **mot de passe d'API**.
3. Dans FeedRSS : **Se connecter à FreshRSS**, indiquer l'adresse de FreshRSS (par exemple `https://freshrss.example.com`), l'utilisateur et ce mot de passe d'API, puis **Tester**.

Le mot de passe d'API et la clé Karakeep sont rangés dans le trousseau GNOME
(à défaut dans `~/.config/feedrss/secrets.json`, droits 600).
Les réglages sont dans `~/.config/feedrss/config.json`, le cache des images dans `~/.cache/feedrss/images` (14 jours).

## Raccourcis clavier

| Touche | Action |
|---|---|
| `j` / `k` | Article suivant / précédent |
| `s` | Favori |
| `m` | Lu / non lu |
| `o` | Ouvrir l'original dans le navigateur |
| `l` | Lire plus tard (Karakeep) |
| `p` | Partager |
| `r` | Actualiser |
| `Ctrl+F` | Rechercher |
| `F9` | Abonnements |
| `Ctrl+,` | Préférences |
| `Ctrl+?` | Aide des raccourcis |
| `Ctrl+Q` | Quitter |

## Développement

```bash
sudo dnf install cargo rust gtk4-devel libadwaita-devel webkitgtk6.0-devel libsecret-devel
cargo run                 # lancer
cargo test                # tests (le faux serveur tests/mock_server.py demande python3)
python3 tests/mock_server.py 8099   # faux FreshRSS + Karakeep pour essayer l'app (demo / api-secret, clé kk-key)
```

Organisation :

| Fichier | Rôle |
|---|---|
| `src/api.rs` | clients FreshRSS (API Google Reader) et Karakeep, bloquants (ureq + rustls) |
| `src/config.rs` | réglages JSON + secrets (libsecret, repli fichier), compatibles avec la v1 |
| `src/article.rs` | nettoyage HTML (ammonia), mise en page de lecture clair / sombre, dates en français |
| `src/update.rs` | mise à jour : dernière release GitHub, téléchargement, vérification SHA-256, `pkexec dnf install` |
| `src/share.rs` | format du texte de partage, comptage des caractères, adresses des réseaux |
| `src/ui/window.rs` | fenêtre principale : abonnements, liste, lecture, actions, clavier |
| `src/ui/images.rs` | cache des favicons et vignettes (disque + mémoire) |
| `src/ui/share_dialog.rs`, `src/ui/prefs.rs` | fenêtres de partage et de préférences |
| `src/ui/updates.rs` | bandeau et fenêtres de mise à jour, redémarrage |
| `src/ui/mod.rs` | application, actions, aide des raccourcis, À propos |

## Construire le paquet

```bash
sudo dnf install rpm-build
./build-rpm.sh      # produit dist/feedrss-2.0.0-1.fc44.x86_64.rpm (et le .src.rpm)
```

Le script télécharge les dépendances Rust (`cargo vendor`), puis la compilation se fait hors ligne.

## Publier une version

1. Changer la version dans `Cargo.toml`, `feedrss.spec` (avec une entrée de `%changelog`) et `data/*.metainfo.xml`, puis `cargo build` pour mettre à jour `Cargo.lock`.
2. Envoyer les changements sur `main`, puis au choix :
   - sur GitHub : **Actions → Release → Run workflow** (le tag `vX.Y.Z` est créé d'après `Cargo.toml`) ;
   - ou en ligne de commande : `git tag v2.0.1 && git push origin v2.0.1`.

3. L'action GitHub « Release » compile et teste dans Fedora 44, construit le RPM, et publie la release avec `SHA256SUMS`.
   Les applications installées la proposent ensuite d'elles-mêmes.
