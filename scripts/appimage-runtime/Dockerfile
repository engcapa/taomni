# The upstream static musl runtime currently omits liblzma. Build the same
# reviewed source with XZ enabled so the compressed core stays below 100 MB.
FROM alpine:3.21.6@sha256:c3f8e73fdb79deaebaa2037150150191b9dcbfba68b4a46d70103204c53f4709 AS builder
RUN apk add --no-cache bash alpine-sdk util-linux strace file autoconf automake \
    libtool xz xz-dev xz-static eudev-dev gettext-dev linux-headers meson \
    zstd-dev zstd-static zlib-dev zlib-static clang musl-dev mimalloc-dev
WORKDIR /work
COPY source/ ./
COPY build-inner.sh /build-inner.sh
RUN bash /build-inner.sh

FROM scratch
COPY --from=builder /work/out/runtime-* /
COPY --from=builder /work/out/build-identity.txt /build-identity.txt
COPY --from=builder /work/LICENSE /LICENSE
