# syntax=docker/dockerfile:1.7
# Build Linux de Greener (.deb, .rpm, AppImage), depuis n'importe quelle machine avec Docker.
#   docker buildx build -f packaging/linux/Dockerfile --platform linux/arm64 --output dist/linux/arm64 .
# En émulation (x86_64 sur Mac ARM), linuxdeploy échoue : pas d'AppImage.
#   docker buildx build -f packaging/linux/Dockerfile --platform linux/amd64 --build-arg BUNDLES=deb,rpm --output dist/linux/amd64 .
# Ubuntu 22.04 : glibc 2.35, les binaires tournent sur les distributions plus récentes.
FROM ubuntu:22.04 AS build
ARG DEBIAN_FRONTEND=noninteractive
ARG RUST_VERSION=1.100.1
ARG NODE_VERSION=22.12.0
ARG TARGETARCH
ARG BUNDLES=deb,rpm,appimage

RUN apt-get update && apt-get install -y --no-install-recommends \
      build-essential curl wget file ca-certificates pkg-config xz-utils \
      libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev \
      librsvg2-dev libssl-dev libxdo-dev libdbus-1-dev patchelf \
    && rm -rf /var/lib/apt/lists/*

RUN curl -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain ${RUST_VERSION}
ENV PATH=/root/.cargo/bin:$PATH

RUN ARCH=$(dpkg --print-architecture | sed 's/amd64/x64/') \
    && curl -fsSL https://nodejs.org/dist/v${NODE_VERSION}/node-v${NODE_VERSION}-linux-${ARCH}.tar.xz \
       | tar -xJ -C /usr/local --strip-components=1

WORKDIR /src
COPY . .

# linuxdeploy (AppImage) est lui-même une AppImage : pas de FUSE dans un conteneur.
ENV APPIMAGE_EXTRACT_AND_RUN=1 \
    CARGO_TARGET_DIR=/cache/target
RUN --mount=type=cache,id=greener-cargo-registry,target=/root/.cargo/registry \
    --mount=type=cache,id=greener-target-${TARGETARCH},target=/cache/target \
    cd crates/app && npm ci --no-fund --no-audit \
    && rm -rf /cache/target/release/bundle \
    && npx tauri build --bundles ${BUNDLES} \
    && mkdir -p /out \
    && find /cache/target/release/bundle \( -name '*.deb' -o -name '*.rpm' -o -name '*.AppImage' \) -exec cp {} /out/ \;

FROM scratch
COPY --from=build /out /
