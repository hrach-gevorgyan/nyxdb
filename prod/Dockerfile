# Two stages: build the release binary, then copy it into a slim runtime
# image that runs as an unprivileged user with its data on a volume.
FROM rust:1-slim-trixie AS builder
WORKDIR /app
COPY Cargo.toml Cargo.lock ./
COPY db ./db
# --locked: exactly the dependency versions the tests ran against.
RUN cargo build --release --locked --manifest-path db/Cargo.toml

FROM debian:trixie-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --create-home --home-dir /data --shell /usr/sbin/nologin nyxdb
COPY --from=builder /app/target/release/nyxdb /usr/local/bin/nyxdb
ENV NYXDB_ADDR=0.0.0.0:5984
ENV NYXDB_DATA=/data
VOLUME ["/data"]
EXPOSE 5984
USER nyxdb
ENTRYPOINT ["/usr/local/bin/nyxdb"]
