#!/bin/sh
# Démarrage dans le conteneur : les données du jeu et le code des plugins fournis suivent la
# version de l'image (comme avec install.sh) ; tout le reste de /srv/basalt est gardé.
set -eu
cd /srv/basalt
mkdir -p data
cp -r /opt/basalt/data/. data/
for d in /opt/basalt/plugins/*/; do
    [ -f "$d/plugin.yml" ] || continue
    t="plugins/$(basename "$d")"
    rm -rf "$t/src" "$t/resources" "$t/main.lua" "$t/generators"
    mkdir -p "$t"
    cp -r "$d". "$t/"
done
exec /opt/basalt/basalt "$@"
