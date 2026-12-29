FROM rust:1.98.1-slim-trixie AS build
WORKDIR /src
COPY server/Cargo.toml server/Cargo.lock ./
COPY server/crates ./crates
RUN cargo build --release --locked --bin a3-118

FROM debian:trixie-slim
USER 65534:65534
COPY --from=build /etc/ssl/certs/ca-certificates.crt /etc/ssl/certs/ca-certificates.crt
COPY --from=build /src/target/release/a3-118 /usr/local/bin/a3-118
ENV A3_LISTEN=0.0.0.0:8118
EXPOSE 8118
HEALTHCHECK --interval=30s --timeout=5s --start-period=5s CMD ["/usr/local/bin/a3-118", "machines"]
ENTRYPOINT ["/usr/local/bin/a3-118"]
CMD ["serve"]
