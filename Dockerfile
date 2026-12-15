# syntax=docker/dockerfile:1
FROM rust:1-slim-bookworm AS build
WORKDIR /src
COPY rust-toolchain.toml .
RUN rustup toolchain install
COPY . .
# The target directory is a cache mount, so the binary is copied out of it
# before the step ends.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked \
    && cp target/release/minibricks /usr/local/bin/ \
    && mkdir /data

FROM gcr.io/distroless/cc-debian12:nonroot
COPY --from=build /usr/local/bin/minibricks /usr/local/bin/
COPY --from=build --chown=nonroot:nonroot /data /data
ENV MINIBRICKS_WAREHOUSE=/data
VOLUME /data
EXPOSE 8080
# The server shuts down cleanly on Ctrl+C, which is SIGINT.
STOPSIGNAL SIGINT
ENTRYPOINT ["minibricks"]
CMD ["serve", "--addr", "0.0.0.0:8080", "--headless"]
