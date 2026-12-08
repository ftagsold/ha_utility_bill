# podman build -t ha_utility_bill .

FROM docker.io/library/node:24-slim AS panel
WORKDIR /panel
COPY panel/package.json panel/package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY panel ./
RUN npm run build

FROM docker.io/library/rust:1.100-slim-trixie AS service
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl cmake g++ && rm -rf /var/lib/apt/lists/*
WORKDIR /build
COPY models ./models
RUN models/download.sh
# dependencies first, they change rarely
COPY Cargo.toml Cargo.lock ./
RUN mkdir src && echo 'fn main() {}' > src/main.rs && touch src/lib.rs && cargo build --release --locked
COPY src ./src
COPY migrations ./migrations
COPY templates ./templates
COPY fonts ./fonts
COPY --from=panel /panel/dist ./panel/dist
RUN touch src/main.rs src/lib.rs && cargo build --release --locked

FROM docker.io/library/debian:trixie-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/* \
    && install -d -o 65532 -g 65532 /run/utility-bill /run/utility-bill/landlord /run/utility-bill/tenant
COPY --from=service /build/models/rec.onnx /usr/share/ha-utility-bill/rec.onnx
COPY --from=service /build/target/release/ha-utility-bill /usr/local/bin/ha-utility-bill
ENV OCR_MODEL=/usr/share/ha-utility-bill/rec.onnx \
    LANDLORD_SOCKET=/run/utility-bill/landlord/service.sock \
    TENANT_SOCKET=/run/utility-bill/tenant/service.sock
USER 65532:65532
ENTRYPOINT ["/usr/local/bin/ha-utility-bill"]
