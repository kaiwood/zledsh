# Experimental Section 3 image; not a qualified POSIX utility environment.
# Keep the build context to a git archive of the candidate revision.
FROM rust:1.95-bookworm@sha256:6258907abe69656e41cd992e0b705cdcfabcbbe3db374f92ed2d47121282d4a1 AS base

FROM base AS build
RUN cargo install --locked --version 0.12.0 uu_printf --root /artifacts -j 2
WORKDIR /source
COPY Cargo.toml Cargo.lock build.rs ./
COPY src ./src
RUN cargo install --locked --path . --root /artifacts -j 2

FROM base AS probe
# Use the signed, dated archive for the added packages. Expiration is disabled
# only for this immutable snapshot; APT still authenticates the archive.
RUN rm -f /etc/apt/sources.list /etc/apt/sources.list.d/debian.sources \
    && printf '%s\n' 'deb [check-valid-until=no] https://snapshot.debian.org/archive/debian/20260501T000000Z/ bookworm main' \
       > /etc/apt/sources.list.d/issue8-snapshot.list \
    && apt-get update -o APT::Update::Error-Mode=any \
    && apt-get install -y --no-install-recommends bc=1.07.1-3 pax=1:20201030-1 ed=1.19-1 sharutils=1:4.15.2-9 gettext=0.21-12 time=1.9-0.2 \
    && rm -rf /var/lib/apt/lists/*
COPY --from=build /artifacts/bin/zledsh /opt/zledsh
COPY --from=build /artifacts/bin/printf /usr/bin/printf
COPY scripts/probe-host-utilities.sh /opt/probe-host-utilities.sh
# Change the default sh only after package installation, and run the probe
# through the independent host shell rather than through the candidate.
RUN ln -sfn /opt/zledsh /usr/bin/sh
ENTRYPOINT ["/bin/dash", "/opt/probe-host-utilities.sh", "/opt/zledsh"]
