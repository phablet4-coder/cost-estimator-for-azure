# syntax=docker/dockerfile:1.7
# Dev and test runner for the Rust crates. Docker is for local development only;
# the desktop app itself is built natively on Windows.
FROM rust:1.100-slim-bookworm

# Bicep CLI, pinned and checksum-checked (sha256 is the GitHub release digest), so tests compile
# every generated template (task 006). It is self-contained .NET; the slim image has no ICU.
ARG BICEP_VERSION=0.49.2
ADD --checksum=sha256:0ab9de90c2493f206f8281bae74f9ee2d5ed3605548dab1adf41fef185e1f7c5 \
    https://github.com/Azure/bicep/releases/download/v${BICEP_VERSION}/bicep-linux-x64 /usr/local/bin/bicep
RUN chmod 0755 /usr/local/bin/bicep
ENV DOTNET_SYSTEM_GLOBALIZATION_INVARIANT=1

RUN useradd --create-home --uid 1000 dev \
 && mkdir -p /work /cache/target /cache/cargo /home/dev/.bicep \
 && chown -R dev:dev /work /cache /home/dev/.bicep

ENV CARGO_TARGET_DIR=/cache/target \
    CARGO_HOME=/cache/cargo \
    PATH=/usr/local/cargo/bin:$PATH

USER dev
WORKDIR /work
COPY --chown=dev:dev . /work

CMD ["cargo", "test", "--workspace", "--locked"]
