# syntax=docker/dockerfile:1
# WireRoost container image: the server as a static musl binary on a minimal base,
# running as a non-root user, with its data in the volume /var/lib/wireroost.
#
#   docker build -t wireroost .
#   docker run --rm -v wireroost-data:/var/lib/wireroost wireroost add alice --owner --url http://roost.local:8080
#   docker run -d --name wireroost -p 8080:8080 -v wireroost-data:/var/lib/wireroost wireroost
# Start only after creating the owner in the same volume; publish the port on a trusted network.

FROM rust:1.89-alpine AS build
RUN apk add --no-cache musl-dev build-base
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src ./src
COPY assets ./assets
COPY client ./client
# The MCP bridge is a member of the workspace, so cargo needs its manifest and source to be
# there. It is not built: the command below builds the server alone.
COPY wireroost-mcp ./wireroost-mcp
# The release profile of Cargo.toml builds a small binary, and the musl target of this image
# links it statically by default. Do not set crt-static in RUSTFLAGS here: without --target it
# also applies to the procedural macro crates, and cargo refuses to build those.
RUN cargo build --release --locked

FROM alpine:3.22
RUN addgroup -S -g 10001 wireroost \
 && adduser -S -D -H -u 10001 -G wireroost -s /sbin/nologin wireroost \
 && mkdir -p /var/lib/wireroost \
 && chown wireroost:wireroost /var/lib/wireroost \
 && chmod 0700 /var/lib/wireroost
COPY --from=build /src/target/release/wireroost /usr/local/bin/wireroost
COPY LICENSE LICENSE-APACHE NOTICE THIRD-PARTY-NOTICES.md /usr/share/licenses/wireroost/
# The default configuration: listen on every interface, data in the volume.
# Initialize the owner with the add command before running serve. Keep the volume writable.
RUN printf 'listen = "0.0.0.0:8080"\ndb_path = "/var/lib/wireroost/wireroost.db"\n' > /var/lib/wireroost/wireroost.toml \
 && chown wireroost:wireroost /var/lib/wireroost/wireroost.toml \
 && chmod 0600 /var/lib/wireroost/wireroost.toml
USER wireroost
WORKDIR /var/lib/wireroost
VOLUME ["/var/lib/wireroost"]
EXPOSE 8080
# The page is served without a token; a reply means the server accepts connections.
HEALTHCHECK --interval=30s --timeout=5s --start-period=5s --retries=3 \
  CMD wget -q -O /dev/null http://127.0.0.1:8080/ || exit 1
ENTRYPOINT ["/usr/local/bin/wireroost"]
CMD ["serve", "--config", "/var/lib/wireroost/wireroost.toml"]
