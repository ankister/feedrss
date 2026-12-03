#!/bin/bash
# Construit le paquet RPM dans dist/.
# Fedora : sudo dnf install rpm-build cargo rust gtk4-devel libadwaita-devel webkitgtk6.0-devel libsecret-devel
# Les options passées au script sont transmises à rpmbuild (ex. ./build-rpm.sh --define "dist .fc44").
set -euo pipefail
cd "$(dirname "$0")"
V=$(sed -n 's/^Version: *//p' feedrss.spec)
TOP=$(mktemp -d)
trap 'rm -rf "$TOP"' EXIT
mkdir -p "$TOP"/{SOURCES,SPECS,BUILD,RPMS,SRPMS} dist

# sources du projet
tar --transform "s,^,feedrss-$V/," -czf "$TOP/SOURCES/feedrss-$V.tar.gz" \
  Cargo.toml Cargo.lock src tests data LICENSE README.md feedrss.spec build-rpm.sh

# dépendances Rust (seule étape qui a besoin du réseau)
cargo vendor --locked --versioned-dirs "$TOP/vendor" >/dev/null
tar -C "$TOP" -czf "$TOP/SOURCES/feedrss-$V-vendor.tar.gz" vendor
rm -rf "$TOP/vendor"

cp feedrss.spec "$TOP/SPECS/"
rpmbuild --define "_topdir $TOP" "$@" -ba "$TOP/SPECS/feedrss.spec"
find "$TOP/RPMS" "$TOP/SRPMS" -name '*.rpm' -exec cp {} dist/ \;
ls -l dist/
