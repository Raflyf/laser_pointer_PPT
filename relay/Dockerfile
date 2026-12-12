# PointerPPT relay — server penerus WebSocket kecil (paham kode ruang, buta isi).
# Build dari root repo: docker build -f relay/Dockerfile -t pointer-relay .
FROM rust:1-slim AS builder
WORKDIR /build
COPY Cargo.toml Cargo.lock* ./
COPY crates ./crates
COPY apps/desktop/src-tauri/Cargo.toml ./apps/desktop/src-tauri/Cargo.toml
RUN cargo build --release -p pointer-relay && cp target/release/pointer-relay /pointer-relay

FROM debian:bookworm-slim
RUN groupadd -r relay && useradd -r -g relay relay
COPY --from=builder /pointer-relay /usr/local/bin/pointer-relay
USER relay
EXPOSE 8787
ENV PORT=8787
CMD ["pointer-relay"]
