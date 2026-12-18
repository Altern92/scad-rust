# Build the runtime first with:
# docker build -t scad-rust-validator-runtime --target runtime -f scripts/linux-runner/Dockerfile .
FROM scad-rust-validator-runtime AS runtime

FROM runtime AS builder
ARG RUST_TOOLCHAIN=1.98.0
ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo PATH=/opt/cargo/bin:$PATH
RUN apt-get update && apt-get install -y --no-install-recommends build-essential cmake pkg-config \
    && rm -rf /var/lib/apt/lists/* \
    && curl -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain "${RUST_TOOLCHAIN}"
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p scad-check --manifest-path scad-modeler/rust/Cargo.toml

FROM runtime AS validator
RUN apt-get purge -y curl git && rm -rf /var/lib/apt/lists/*
RUN useradd --system --uid 10001 --create-home --shell /usr/sbin/nologin validator \
    && mkdir -p /in /scratch \
    && chown validator:validator /scratch
COPY --from=builder /src/scad-modeler/rust/target/release/scad-check /usr/local/bin/scad-check
COPY scripts/validator/copy_project.sh /usr/local/bin/validator-copy-project
RUN chmod 755 /usr/local/bin/validator-copy-project
ENV OPENSCAD=/usr/local/bin/openscad \
    OPENSCADPATH=/opt/openscad-libraries \
    SCAD_RECEIPT_KEY=/run/secrets/receipt.key
USER validator
WORKDIR /in
CMD ["validate", "--all"]
