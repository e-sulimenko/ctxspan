# syntax=docker/dockerfile:1.7
#
# ctxspan in a container: build from source, run as non-root with no network.
#
#   docker build -t ctxspan:dev .
#   docker run --rm --network none -v "$PWD:/repo" --user "$(id -u):$(id -g)" ctxspan:dev index /repo
#
# The builder is pinned by the release packaging workflow; the runtime image is
# distroless (glibc + libgcc only, no shell, no package manager). The binary
# links against libc/libm/libgcc_s, so cc-debian12 is sufficient. Alpine/musl
# is not supported.
ARG RUST_IMAGE=rust:1.95-bookworm

FROM ${RUST_IMAGE} AS builder
WORKDIR /src
# Only the manifests first so the dependency layer is reused.
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
# ctxspan/src/setup embeds the OpenCode plugin with include_str!.
COPY .opencode/plugins/ctxspan.ts ./.opencode/plugins/ctxspan.ts
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,target=/src/target,sharing=locked \
    cargo build --locked --release -p ctxspan \
 && cp target/release/ctxspan /src/ctxspan \
 && strip /src/ctxspan

FROM gcr.io/distroless/cc-debian12:nonroot

ARG CTXSPAN_VERSION=dev

LABEL org.opencontainers.image.title="ctxspan" \
      org.opencontainers.image.description="Impact graph for code changes: routes, tables, env vars, queues" \
      org.opencontainers.image.source="https://github.com/e-sulimenko/ctxspan" \
      org.opencontainers.image.url="https://github.com/e-sulimenko/ctxspan" \
      org.opencontainers.image.documentation="https://github.com/e-sulimenko/ctxspan/blob/main/docs/INSTALL.md" \
      org.opencontainers.image.licenses="MIT OR Apache-2.0" \
      org.opencontainers.image.version="${CTXSPAN_VERSION}"

COPY --from=builder --chown=nonroot:nonroot /src/ctxspan /usr/local/bin/ctxspan

# index writes only graph/sqlite files; keep home config out of the bind mount.
WORKDIR /repo
ENV CTXSPAN_HOME=/tmp/ctxspan
USER nonroot:nonroot
ENTRYPOINT ["ctxspan"]
CMD ["--help"]
