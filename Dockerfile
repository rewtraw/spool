# Spool in a container: the server, its web app, and the helper tools it calls.
#
#   docker build -t spool .
#   docker run -p 7979:7979 -e PUID=1000 -e PGID=1000 -v spool-data:/data -v /path/to/media:/media spool
#
# It starts as root and at once becomes the user PUID and PGID name (crates/spool/src/user.rs).
# Run as a user of its own with `user:`, it stays that one.
#
# deploy/helper.sh builds the binary itself, faster than a build in here could, and has this
# put it in the same image: SPOOL_BINARY=prebuilt, with the folder holding it given as the
# build context named "binary". The stages that build it are then skipped.
ARG SPOOL_BINARY=build

FROM oven/bun:1 AS web
WORKDIR /src/web
COPY web/package.json web/bun.lock ./
RUN bun install --frozen-lockfile
COPY web/ ./
RUN bun run build

FROM rust:1-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates crates
# The server embeds the built web app.
COPY --from=web /src/web/dist web/dist
RUN cargo build --release --locked -p spool

FROM scratch AS prebuilt
COPY --from=binary spool /src/target/release/spool

FROM ${SPOOL_BINARY} AS spool

# 7-Zip from its authors: the build in Debian's main archive leaves out RAR support.
FROM debian:bookworm-slim AS sevenzip
ARG TARGETARCH
ARG SEVENZIP_VERSION=26.01
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl xz-utils \
 && case "$TARGETARCH" in arm64) arch=arm64 ;; *) arch=x64 ;; esac \
 && file="7z$(echo "$SEVENZIP_VERSION" | tr -d .)-linux-${arch}.tar.xz" \
 && curl -fsSL "https://github.com/ip7z/7zip/releases/download/${SEVENZIP_VERSION}/${file}" | tar -xJ -C /usr/local/bin 7zz

# yt-dlp, which fetches videos, from its authors: sites change and only a recent one reads them,
# so an image is given the newest there is, or the one named, checked against their list.
FROM debian:bookworm-slim AS ytdlp
ARG TARGETARCH
ARG YT_DLP_VERSION=latest
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl \
 && case "$TARGETARCH" in arm64) file=yt-dlp_linux_aarch64 ;; *) file=yt-dlp_linux ;; esac \
 && case "$YT_DLP_VERSION" in latest) from=latest/download ;; *) from="download/$YT_DLP_VERSION" ;; esac \
 && cd /tmp && for f in "$file" SHA2-256SUMS; do curl -fsSLO "https://github.com/yt-dlp/yt-dlp/releases/$from/$f"; done \
 && grep " $file\$" SHA2-256SUMS | sha256sum -c - \
 && install -m 755 "$file" /usr/local/bin/yt-dlp

FROM debian:bookworm-slim AS final
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates par2 ffmpeg tini \
 && rm -rf /var/lib/apt/lists/*
COPY --from=sevenzip /usr/local/bin/7zz /usr/local/bin/7zz
COPY --from=ytdlp /usr/local/bin/yt-dlp /usr/local/bin/yt-dlp
# What yt-dlp reads YouTube with.
COPY --from=denoland/deno:bin /deno /usr/local/bin/deno
COPY --from=spool /src/target/release/spool /usr/local/bin/spool

# Everything Spool keeps (database, backups, saved NZBs, artwork, log) lives in /data.
# HOME points there too so the container runs as any user without extra setup.
ENV SPOOL_DATA_DIR=/data HOME=/data SPOOL_BIND=0.0.0.0:7979
# Writable by whichever user the container is run as, so a named volume works without anyone
# having to make a folder and hand it over first. What Spool keeps there it keeps to itself.
RUN mkdir -p /data && chmod 1777 /data
VOLUME /data
EXPOSE 7979
# Wherever it was told to answer: SPOOL_BIND names the port when it is not the usual one.
HEALTHCHECK --interval=30s --timeout=5s --start-period=20s CMD bash -c 'exec 3<>/dev/tcp/127.0.0.1/${SPOOL_BIND##*:}' || exit 1
ENTRYPOINT ["tini", "--", "spool"]
CMD ["serve"]
