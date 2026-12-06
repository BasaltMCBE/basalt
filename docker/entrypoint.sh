#!/bin/sh
# Démarrage dans le conteneur : les données du jeu suivent la version de l'image (comme avec
# install.sh) ; tout le reste de /srv/basalt (mondes, réglages, plugins) est gardé.
set -eu
cd /srv/basalt
mkdir -p data
cp -r /opt/basalt/data/. data/
exec /opt/basalt/basalt "$@"
