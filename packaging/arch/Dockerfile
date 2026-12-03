# syntax=docker/dockerfile:1.7
# Paquet Arch (.pkg.tar.zst) via makepkg, depuis n'importe quelle machine avec Docker.
#   docker buildx build -f packaging/arch/Dockerfile --platform linux/amd64 --output dist/arch .
FROM archlinux:base-devel AS build

# Dans un conteneur (surtout émulé) : pas de vérification d'espace ni de sandbox pacman.
RUN sed -i -e 's/^CheckSpace/#CheckSpace/' -e 's/^#DisableSandbox/DisableSandbox/' /etc/pacman.conf \
    && pacman -Syu --noconfirm --needed rust nodejs npm webkit2gtk-4.1 gtk3 \
       libayatana-appindicator dbus hicolor-icon-theme \
    && pacman -Scc --noconfirm

# makepkg refuse de tourner en root.
RUN useradd -m builder && mkdir /out && chown builder /out
COPY --chown=builder . /src
USER builder
WORKDIR /src/packaging/arch
ENV PKGDEST=/out
RUN --mount=type=cache,id=greener-arch-cargo,target=/home/builder/.cargo/registry,uid=1000 \
    makepkg -f --noconfirm

FROM scratch
COPY --from=build /out /
