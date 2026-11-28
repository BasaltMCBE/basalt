#!/bin/sh
# Démarre Basalt (macOS) : un double-clic dans le Finder ouvre le Terminal sur le serveur.
# Tapez « stop » pour l'arrêter proprement.
cd "$(dirname "$0")" || exit 1
if [ ! -x ./basalt ]; then
    echo "basalt est introuvable dans $(pwd)."
    echo "Ce fichier doit rester dans le dossier du serveur."
    read -r _
    exit 1
fi
./basalt "$@"
status=$?
echo
echo "Le serveur s'est arrêté. Appuyez sur Entrée pour fermer cette fenêtre."
read -r _
exit $status
