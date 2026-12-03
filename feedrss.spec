%{!?_metainfodir: %global _metainfodir %{_datadir}/metainfo}
# binaire déjà allégé par cargo (strip = true)
%global debug_package %{nil}

Name:           feedrss
Version:        2.0.0
Release:        1%{?dist}
Summary:        Lecteur de flux RSS pour FreshRSS (GTK4 / libadwaita)
License:        GPL-3.0-or-later
URL:            https://github.com/ankister/feedrss
Source0:        %{name}-%{version}.tar.gz
# dépendances Rust téléchargées par build-rpm.sh (cargo vendor) : la compilation se fait hors ligne
Source1:        %{name}-%{version}-vendor.tar.gz

ExclusiveArch:  x86_64 aarch64 ppc64le s390x

BuildRequires:  cargo >= 1.92
BuildRequires:  rust >= 1.92
BuildRequires:  gcc
BuildRequires:  pkgconfig(gtk4) >= 4.12
BuildRequires:  pkgconfig(libadwaita-1) >= 1.5
BuildRequires:  pkgconfig(webkitgtk-6.0)
BuildRequires:  pkgconfig(libsecret-1)

# les bibliothèques (gtk4, libadwaita, webkitgtk6.0, libsecret) sont ajoutées automatiquement par rpm
Requires:       gtk4 >= 4.12
Requires:       libadwaita >= 1.5
Recommends:     gnome-keyring
# installation des mises à jour depuis l'application (pkexec dnf install)
Recommends:     polkit
# ancien nom de l'application (versions 1.x)
Obsoletes:      lecteur-rss < 2.0.0
Provides:       lecteur-rss = %{version}-%{release}

%description
Lecteur de flux natif GNOME qui se connecte directement à un serveur FreshRSS
(API Google Reader) : catégories et abonnements, affichage détaillé ou compact,
lecture dans l'application, lu / non lu / favoris synchronisés, partage vers
X, Mastodon, Threads et Bluesky, « lire plus tard » avec Karakeep,
notifications et raccourcis clavier. Écrit en Rust.

%prep
%autosetup
tar xzf %{SOURCE1}
mkdir -p .cargo
cat > .cargo/config.toml <<EOF
[source.crates-io]
replace-with = "vendored-sources"

[source.vendored-sources]
directory = "vendor"
EOF

%build
cargo build --release --offline --locked

%install
install -Dm755 target/release/feedrss %{buildroot}%{_bindir}/feedrss
install -Dm644 data/io.github.ankister.FeedRSS.desktop %{buildroot}%{_datadir}/applications/io.github.ankister.FeedRSS.desktop
install -Dm644 data/io.github.ankister.FeedRSS.metainfo.xml %{buildroot}%{_metainfodir}/io.github.ankister.FeedRSS.metainfo.xml
install -Dm644 data/io.github.ankister.FeedRSS.svg %{buildroot}%{_datadir}/icons/hicolor/scalable/apps/io.github.ankister.FeedRSS.svg

%files
%license LICENSE
%doc README.md
%{_bindir}/feedrss
%{_datadir}/applications/io.github.ankister.FeedRSS.desktop
%{_metainfodir}/io.github.ankister.FeedRSS.metainfo.xml
%{_datadir}/icons/hicolor/scalable/apps/io.github.ankister.FeedRSS.svg

%changelog
* Thu Dec 03 2026 FeedRSS <noreply@example.org> - 2.0.0-1
- Nouveau nom : FeedRSS (paquet feedrss, remplace lecteur-rss)
- Mise à jour intégrée depuis les releases GitHub (empreinte SHA-256 vérifiée)
- Réécriture en Rust (gtk4-rs, libadwaita-rs, webkit6-rs)
- Réglages et mots de passe de la version 1.0 repris au premier lancement
- Catégories et abonnements triés sans tenir compte des accents

* Thu Dec 03 2026 FeedRSS <noreply@example.org> - 1.0.0-1
- Première version (Python)
