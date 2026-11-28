# The upstream static musl runtime currently omits liblzma. Build the same
# reviewed source with XZ enabled so the compressed core stays below 100 MB.
FROM alpine:3.21.6@sha256:22e0ec13c0db6b3e1ba3280e831fc50ba7bffe58e81f31670a64b1afede247bc AS builder
RUN apk add --no-cache bash alpine-sdk util-linux strace file autoconf automake \
    libtool xz=5.8.4-r0 xz-dev=5.8.4-r0 xz-static=5.8.4-r0 eudev-dev gettext-dev linux-headers meson \
    zstd-dev zstd-static zlib-dev zlib-static clang musl-dev mimalloc-dev
WORKDIR /work
COPY source/ ./
COPY build-inner.sh /build-inner.sh
RUN bash /build-inner.sh

FROM scratch
COPY --from=builder /work/out/runtime-x86_64 /runtime-x86_64
COPY --from=builder /work/out/build-identity.txt /build-identity.txt
COPY --from=builder /work/LICENSE /LICENSE
