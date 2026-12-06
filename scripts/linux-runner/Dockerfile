# Linux test runner for scad-rust: the same OpenSCAD, BOSL2 and Linux userland as .github/workflows/ci-fast.yml.
# OpenSCAD publishes the snapshot AppImage for x86_64 only; see the arm64 note below.
# Built and used by scripts/linux-runner/run.sh.
FROM ubuntu:24.04 AS runtime

ARG OPENSCAD_ASSET=OpenSCAD-2026.06.04-x86_64.AppImage
ARG OPENSCAD_SHA256=898fb86e7dd39d7743a91ac24fc562aaf9c3a72ba1cc1cb7dc0db763658c8c12
ARG BOSL2_REF=8bf2408c2a5f5e10abfac93f9fb00d01739618ca
ARG GMSH_VERSION=4.12.1+ds1-1.1build2

ENV DEBIAN_FRONTEND=noninteractive
# OpenSCAD's runtime libraries: the headless rendering list ci-fast.yml installs (libfuse2t64 not
# needed: the AppImage is extracted) plus what `ldd` finds that the GitHub runner image already has.
ARG OPENSCAD_LIBS="libegl1 libgl1 libglx-mesa0 libxkbcommon-x11-0 libxcb-cursor0 libxcb-icccm4 \
    libxcb-image0 libxcb-keysyms1 libxcb-randr0 libxcb-render-util0 libxcb-shape0 libxcb-xfixes0 \
    libxcb-xinerama0 libopengl0 libglvnd0 libgl1-mesa-dri libfontconfig1 libfreetype6 libharfbuzz0b \
    libice6 libsm6 libgmp10 libc6 libstdc++6 libgcc-s1 libx11-6 libx11-xcb1 libxcb1 libdrm2 libgbm1 \
    libexpat1 zlib1g libbz2-1.0 libbrotli1 libgraphite2-3 libwayland-client0 libbsd0 libcom-err2 \
    libffi8 libgpg-error0 libmd0 libuuid1 libxau6 libxdmcp6 libglx0"
# On arm64 (OrbStack on Apple silicon) Rust builds natively and only the x86_64 OpenSCAD runs
# emulated (Rosetta/binfmt), with its libraries from the amd64 archive. A fully emulated amd64
# container is not usable there: Rosetta reports FMA without AVX and gemm (check-fea) crashes.
RUN set -eux; sfx=""; \
    if [ "$(dpkg --print-architecture)" != amd64 ]; then \
      sfx=":amd64"; dpkg --add-architecture amd64; \
      sed -i "/^Components:/a Architectures: $(dpkg --print-architecture)" /etc/apt/sources.list.d/ubuntu.sources; \
      printf 'Types: deb\nURIs: http://archive.ubuntu.com/ubuntu\nSuites: noble noble-updates\nComponents: main universe\nArchitectures: amd64\nSigned-By: /usr/share/keyrings/ubuntu-archive-keyring.gpg\n\nTypes: deb\nURIs: http://security.ubuntu.com/ubuntu\nSuites: noble-security\nComponents: main universe\nArchitectures: amd64\nSigned-By: /usr/share/keyrings/ubuntu-archive-keyring.gpg\n' \
        > /etc/apt/sources.list.d/amd64.sources; \
    fi; \
    apt-get update; \
    apt-get install -y --no-install-recommends ca-certificates curl git xvfb xauth "gmsh=${GMSH_VERSION}" $(for p in $OPENSCAD_LIBS; do echo "$p$sfx"; done); \
    rm -rf /var/lib/apt/lists/*

WORKDIR /opt/openscad
RUN curl -fsSL -o openscad.AppImage "https://files.openscad.org/snapshots/${OPENSCAD_ASSET}" \
    && echo "${OPENSCAD_SHA256}  openscad.AppImage" | sha256sum -c - \
    && chmod +x openscad.AppImage && ./openscad.AppImage --appimage-extract >/dev/null \
    && rm openscad.AppImage \
    && printf '#!/bin/sh\nexec /opt/openscad/squashfs-root/AppRun "$@"\n' > /usr/local/bin/openscad \
    && chmod +x /usr/local/bin/openscad \
    && xvfb-run -a openscad --version \
    && echo "cube(1);" > /tmp/c.scad && openscad --backend=Manifold --render -o /tmp/c.stl /tmp/c.scad && rm /tmp/c.*

RUN git init -q /opt/openscad-libraries/BOSL2 && cd /opt/openscad-libraries/BOSL2 \
    && git fetch -q --depth 1 https://github.com/BelfrySCAD/BOSL2 "${BOSL2_REF}" \
    && git checkout -q FETCH_HEAD && rm -rf .git

FROM runtime AS runner
ARG RUST_TOOLCHAIN=1.98.0
ARG CARGO_MUTANTS_VERSION=27.1.0
ARG CARGO_NEXTEST_VERSION=0.9.151
RUN apt-get update && apt-get install -y --no-install-recommends build-essential cmake pkg-config patch \
    && rm -rf /var/lib/apt/lists/*
ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo PATH=/opt/cargo/bin:$PATH
RUN curl -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain "${RUST_TOOLCHAIN}" -c rustfmt \
    && cargo install --locked "cargo-mutants@${CARGO_MUTANTS_VERSION}" "cargo-nextest@${CARGO_NEXTEST_VERSION}" \
    && rm -rf /opt/cargo/registry /opt/cargo/git

# same test environment as ci-fast.yml; registry and target live in named volumes (run.sh)
ENV OPENSCAD=/usr/local/bin/openscad \
    OPENSCADPATH=/opt/openscad-libraries \
    SCAD_TEST_BOSL2=1 \
    MANIFOLD_CSG_NO_SCCACHE=1 \
    CMAKE_POLICY_VERSION_MINIMUM=3.5 \
    CARGO_TARGET_DIR=/target \
    CARGO_TERM_COLOR=never
WORKDIR /work
