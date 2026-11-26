FROM rust:1.82-slim AS builder
WORKDIR /app
COPY Cargo.toml ./
COPY src ./src
COPY tests ./tests
RUN cargo build --release

FROM debian:bookworm-slim
RUN useradd -m -u 10001 chronos && mkdir -p /data && chown -R chronos:chronos /data
WORKDIR /app
COPY --from=builder /app/target/release/chronosdb /usr/local/bin/chronosdb
USER chronos
ENV CHRONOS_HOST=0.0.0.0 \
    CHRONOS_PORT=8080 \
    CHRONOS_DATA_DIR=/data \
    CHRONOS_SEED_DEMO=true
EXPOSE 8080
VOLUME ["/data"]
CMD ["chronosdb"]
