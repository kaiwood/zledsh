# Section 3: Debian arm64 utility candidate

The selected configuration is **`zled-issue8-debian-arm64`**, a disposable Linux arm64 image built with [`scripts/host-utilities.Dockerfile`](../scripts/host-utilities.Dockerfile). The distribution supplies this image for the assessment; it does not assume that a user's workstation supplies the required utilities. The base is Debian 12.14 with Rust 1.95 Bookworm image digest `sha256:6258907abe69656e41cd992e0b705cdcfabcbbe3db374f92ed2d47121282d4a1`. Added packages come from the signed `20260501T000000Z` Bookworm snapshot: `bc=1.07.1-3`, `pax=1:20201030-1`, `ed=1.19-1`, `sharutils=1:4.15.2-9`, `gettext=0.21-12`, and `time=1.9-0.2`. Base-image package versions are fixed by the digest. The image uses locked Rust builds of the candidate `zledsh` and `uu_printf` 0.12.0. The ordinary and default search paths are `/usr/bin:/bin`. `/usr/bin/sh` points to `/opt/zledsh`; other names are supplied by the image or by the shell's documented native utilities.

## Frozen inventory

[`requirements.txt`](../scripts/section3/requirements.txt) freezes 112 named obligations before execution: 111 Chapter 3 utility pages with a base synopsis form and the separate `[` spelling from `test`. Source: [XCU Chapter 3](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap03.html), the [contents index](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/contents.html#tag_20), and the unmarked synopsis forms on the linked pages (see [XBD option notation](https://pubs.opengroup.org/onlinepubs/9799919799/basedefs/V1_chap01.html#tag_01_08_01)). For example, `ar`, `df`, `ls`, `pr`, `ps`, `tabs`, `who`, and `xargs` retain unmarked behavior despite marked options. This does not include entirely optional Chapter 3 utilities or redo the Chapter 2 special-builtin ledger. Each row specifies a base behavior to test and also requires lookup via `command -p` with an invalid caller `PATH`. This inventory does not enumerate all options and operand classes of each utility; success in it alone is not a conformance result. Package presence and shell dispatch are separate from provider behavior. Cross-cutting fixtures use [`command`](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/command.html), [`printf`](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/printf.html), and [XBD §2.1.3.2](https://pubs.opengroup.org/onlinepubs/9799919799/basedefs/V1_chap02.html#tag_02_01_03_02).

## Fresh installation and results

Build and run from the repository root. The image is disposable: its `/usr/bin/sh` and `/usr/bin/printf` replacements must not be applied to the developer machine.

```sh
git archive d30e93e | docker build --platform linux/arm64 \
  -f scripts/host-utilities.Dockerfile -t zled-issue8-debian-arm64:s3 -
docker run --rm --platform linux/arm64 zled-issue8-debian-arm64:s3
docker run --rm --platform linux/arm64 --user 65534:65534 \
  --entrypoint /usr/bin/python3 -v "$PWD/scripts/section3:/audit:ro" \
  zled-issue8-debian-arm64:s3 /audit/verify.py /opt/zledsh >section3-results.jsonl
```

The fresh image ID was `sha256:4bbf2c4bdc5e52280b55b23a8758cbf25fef315d4265664078933e2569f20855`. SHA-256 of `/opt/zledsh`: `9a6f9f366b071f2ee67c52d8c47fe69a103ad2ab214205ef4ccae819916d25fc`; `/usr/bin/printf`: `d995ac027205feccb15801d82fb049b48a71655935367bc30eed6d6cd1c1c5e6`. The base reported coreutils `9.1-1` and glibc `2.36-9+deb12u14`; the added packages matched the versions above. The smoke run exited 0, including the standard `sh` identity, numbered `printf`, diagnostic comparison, and the sparse-file count above 4 GiB.

The [per-entry results](../scripts/section3/debian-arm64-results.jsonl) record all 112 rows in frozen order: **100 verified for the stated fixture, 12 blocked, zero failed**. The matrix exited **1** because blockers are not passes. External fixtures compare direct and `command -p` executions, with semantic checks instead of literal equality for variable output such as timing. Native utility evidence is kept separate. No shell sources or Section 2 dispositions were changed.

The blocked cases are `at`, `batch`, `crontab` (missing providers and isolated scheduling services); `lp`, `mailx` (missing providers and isolated print/mail services); `write` (missing provider and second authenticated terminal); `logger` (no syslog receiver); `logname`, `who` (no known login session); `newgrp` (no authorized alternate group in the fixture account); `localedef` (missing locale sources and writable installation target); and `tabs` (no terminal emulator to observe tab stops). The row-level reasons and lookup results are recorded in the JSONL. No extra requirements were added after the freeze.

**Checklist reconciliation:** deployment selection and pinned setup are complete. The frozen inventory run and fresh candidate installation are recorded, but the mandatory behavior/default-path verification item remains open because of the blocked rows and unverified behavior beyond the fixtures. The fresh installation of a **qualified** utility set remains open because no such set has passed the verification gate; the fresh candidate installation itself passed its smoke checks. No utility-environment conformance claim follows.
