# Image Docker de Basalt.
#
#   docker build -t basalt .
#   docker run -it --name basalt -p 19132:19132/tcp -p 19140:19140/udp \
#       -v basalt-data:/srv/basalt basalt
#
# Tout ce que le serveur écrit (mondes, réglages, plugins, sauvegardes, journaux) est dans
# /srv/basalt : gardez ce dossier dans un volume. Voir docs/INSTALLER.md, « Docker ».

FROM rust:1-bookworm AS build
WORKDIR /src
COPY . .
RUN cargo build --release --locked && strip target/release/basalt

FROM debian:bookworm-slim
# Lua 5.4 (plugins) et SQLite (bases des plugins) sont chargés à l'exécution ; curl sert aux
# requêtes HTTP des plugins, à la connexion Xbox et aux mises à jour des données du jeu
RUN apt-get update \
    && apt-get install -y --no-install-recommends liblua5.4-0 libsqlite3-0 curl ca-certificates tini \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 1000 --home-dir /srv/basalt --create-home basalt
COPY --from=build /src/target/release/basalt /opt/basalt/basalt
COPY data /opt/basalt/data
COPY plugins /opt/basalt/plugins
COPY docker/entrypoint.sh /opt/basalt/entrypoint.sh
RUN chmod 755 /opt/basalt/entrypoint.sh /opt/basalt/basalt
USER basalt
WORKDIR /srv/basalt
VOLUME /srv/basalt
# 19132/tcp : signalisation NetherNet ; 19140/udp : liaison WebRTC des joueurs ;
# 19132/udp : Query (si query.enabled) ; 25575/tcp : RCON (si rcon.password)
EXPOSE 19132/tcp 19140/udp 19132/udp 25575/tcp
ENTRYPOINT ["/usr/bin/tini", "--", "/opt/basalt/entrypoint.sh"]
