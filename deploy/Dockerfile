FROM node:24-trixie-slim AS web
WORKDIR /src
COPY package.json package-lock.json icon.png ./
COPY plugin/package.json ./plugin/
COPY tools/package.json ./tools/
COPY web ./web
RUN npm ci --ignore-scripts && npm run build --workspace web

FROM rust:1.98.1-slim-trixie AS build
WORKDIR /src
ENV SQLX_OFFLINE=true
COPY server/Cargo.toml server/Cargo.lock ./
COPY server/.sqlx ./.sqlx
COPY server/crates ./crates
COPY deploy/compatibility.json /deploy/compatibility.json
COPY plugin/ghost.json /plugin/ghost.json
RUN cargo build --release --locked --bin a3-118

FROM debian:trixie-slim
RUN apt-get update && apt-get install -y --no-install-recommends git && rm -rf /var/lib/apt/lists/* \
    && install -d -o 65534 -g 65534 /var/lib/a3-118
USER 65534:65534
COPY --from=build /etc/ssl/certs/ca-certificates.crt /etc/ssl/certs/ca-certificates.crt
COPY --from=build /src/target/release/a3-118 /usr/local/bin/a3-118
COPY --from=web /src/web/dist /srv/web
ENV A3_LISTEN=0.0.0.0:8118 A3_WEB=/srv/web A3_CODE_DIR=/var/lib/a3-118/code
EXPOSE 8118
HEALTHCHECK --interval=30s --timeout=5s --start-period=5s CMD ["/usr/local/bin/a3-118", "machines"]
ENTRYPOINT ["/usr/local/bin/a3-118"]
CMD ["serve"]
