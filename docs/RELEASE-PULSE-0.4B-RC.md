# PULSE-0.4B.4 — Repository consolidation / source release candidate

**Review:** 2026-11-29. **Disposition: physical functional and local build/file acceptance complete; GO recommendation for source consolidation, pending explicit operator merge authorization and exact-head CI.** Observation-only physical prototype, not an unattended service or signed/reproducible binary release.

## Exact source references

| Ref | SHA | Evidence |
|---|---|---|
| Existing main at review | `6a7f6cdf0c94422ba03547980f1a32f7b1e4b3ab` | prior consolidated 0.3C line |
| Frozen 0.3C rollback | `cd2d640d0823e22a1b89e049d2e46a83dd5e2ce8` | unchanged; source freeze, not signed binary |
| #12 K4 | `b143465247815a79dcc15843d52b5f18987d7ac6` | 6/6 exact-head checks PASS |
| #13 initial physical mux firmware source | `3b82c83a163278d6478a953852a2e3769572ecea` | expected source of physical test installation; binary hash not captured |
| #13 0.4B.1 tested host diagnostics | `2cdc688dd4d6a9a5e5fcb0ccbc3a9cfcffff84da` | physical 120s mux + legacy ACK |
| #13 0.4B.3 host candidate | `8e2f929eed224377916e0b45998365b518d780e0` | 113 Rust tests, 6 Python tests, release -D warnings, 4/4 CI PASS; operator release benchmarks |
| #13 before consolidation review | `46dc2d3e5b424ccdd5beaefe23a563d6e1b880cd` | only Markdown changes after 0.4B.3; 4/4 CI PASS |
| #14 original coordination review | `d811f5daea323010f226e4454025efeb8a64a637` | 2/2 CI PASS, docs only |

Git comparisons: main → #12 is 18 commits ahead/0 behind; #12 → #13 is 26 ahead/0 behind at the pre-review head. #14 changes exactly two handoff Markdown files, disjoint from #12/#13. All three were open, Draft and mergeable at review. From expected physical 0.4B firmware source to #13 pre-review head, changes are host bridge, host workflow, scripts and documentation only: no firmware, pulse-ui/protocol, memory map or firmware dependency inputs changed. **Source-tree equivalence is not a measurement of installed flash bytes.** Cargo.lock is not tracked in either workspace at review; an exact source pin is not a bit-for-bit reproducible dependency/toolchain guarantee. Do not silently change Cargo/module versions or canonical registry declarations in this documentation wave.

## Consolidated acceptance

| Gate | Disposition |
|---|---|
| K4 real Linux host status | Physical functional PASS, 21/29 Nov; SYS-1 handshake and 47 forwarded snapshots in optimized bench |
| Single CDC, adaptive K1–K4 | Physical PASS; zero source forwarding or WS attempts on K1/K2 |
| K3 real source | Physical PASS, 539 IMU forwarded, 5/5 K3 visits nonempty in 0.4B.1; 549 IMU in 0.4B.3 |
| Legacy PULSE/1 | Physical PASS 20/20 + 100/100, zero unexpected frames; synthetic only |
| Initial absent source, recovery, publisher-stop | Operator physical PASS RAW/STALE/NO FEED; no bridge restart required to acquire a newly started publisher |
| Preference retention | Operator cold power-cycle PASS Italia/K4 |
| Performance | Physical release 180s + 90s normal exit; all page dwell windows >=20s across runs. Live bench 219.905ms process CPU / 180.106s (~0.1221% one core), RSS boundaries 2496–2664 KiB; idle K1 47.086s / 0.081%, K2 37.782s / 0.078%, RSS 2648 KiB |
| Host source quality | 113 Rust + 6 Python tests PASS, rustfmt and warning-free release build PASS on 0.4B.3 |
| Console loopback reconnect | Synthetic silent-handshake failure then successful upgrade PASS; actual deployed outage/automatic recovery not exercised |
| Historical flash evidence | Offline decoder PASS for three operator-reported 8192-byte backups; named pre-0.4A and pre-0.4B files have identical SHA-256 and nine valid records each, zero invalid. Historical full flash transcript and installed-image digest remain unverified. |
| Current local build-only UF2 | PASS (operator transcript, 29 Nov): exact RC1 source, 221 UF2 blocks below 0x101FE000; file SHA-256 recorded below |
| Other visual/freshness checks | Operator visual LCD/color/border PASS, independent post-stop Console GET JSON null PASS. Numeric offsets, exact stale/TTL transition timing and independent K4 timed sender-pause remain unmeasured. |
| Long-running service | Deferred to 0.4C: reconnect/endurance/managed lifecycle; not a prerequisite to document bounded physical function, required before unattended activation |

Source: [0.4A bench](PULSE-0.4A-K4-SYSTEM-READONLY.md), [0.4B bench](PULSE-0.4B-ADAPTIVE-MULTIPLEX.md), [0.3C freeze](RELEASE-PULSE-0.3C.md). The raw 120s log SHA-256 was rechecked during review against the supplied file: e82a9709a4ee9947d0eac0bb20c2619120dab1c7d514b5b4163937178ec6faa2. It contains 56 sampled ages, min/median/max 1/4/237 ms. No raw personal host paths are republished.

## Final non-destructive operator checks

Use the existing clean 0.4B checkout, fast-forward only to the reviewed candidate ref. Build on the actual Ubuntu host, outside Docker. The following is **build/file audit only** (requires the existing Rust RP2040 toolchain and elf2uf2-rs; do not install or flash automatically). No Pico USB open, BOOTSEL, device read/write, or service restart is needed.

```sh
git rev-parse HEAD
cargo test --workspace
cargo fmt --all -- --check
RUSTFLAGS="-D warnings" cargo build --release -p pulse-bridge
target/release/pulse-bridge system-preview
python3 scripts/pulse_mux_imu_preflight.py
# A nonzero exit / NO_FRESH_SOURCE is expected if the publisher is off.
# Separately inspect exact Console latest JSON null via GET.
(
  set -e
  cd firmware/pico-w
  cargo build --release
  elf2uf2-rs target/thumbv6m-none-eabi/release/pulse-pico-w pulse-pico-w-0.4b-rc-audit.uf2
  python3 ../../scripts/check-pulse-uf2-prefs.py pulse-pico-w-0.4b-rc-audit.uf2
  sha256sum pulse-pico-w-0.4b-rc-audit.uf2
)
```

Record candidate commit, toolchain/dependency resolution, local UF2 guard and digest separately from historical physical binary evidence. Verify actual normal-start LCD alignment/colors visually, with no reflash or settings changes. Locate any existing prior preference backup; decode only an identified 8192-byte file with `scripts/inspect-pulse-preferences-dump.py`. If none exists, record missing historical evidence rather than imply it exists or force a BOOTSEL cycle. A new backup cannot prove a historic pre-flash backup. No live shared Console shutdown requested; schedule true outage/recovery with explicit owner coordination in 0.4C.

## Reality Ingress compatibility

The RI #4 head reviewed on 29 Nov is `5372f758df79c93fc887f3858d878635447f4a4d`. Its RI→Pulse handoff blob `7f1782363235311c2e2f970360fe2c93c4eede80` and consumer-ref schema blob `3d92e074e71593bf6db0a735394c628ea131668d` match the 25 Nov review. That schema is not present on RI main at the reviewed head. It remains a candidate: all source/robot/history/actuation verification flags false, source time/Chronograf anchor unknown/null. No new runtime adapter, RI dependency, second reader or transport is needed. K3 Console→Pulse stays unchanged; K4 real Linux status remains independent; K2 Chronons must come from verified History/Chronograf receipts. #14 is documentation-only and has its own owner review; compatibility is not RI contract promotion.

## Merge plan (prepared, not executed)

1. Preserve historical 0.3C ref. Pin the 0.4B source candidate after this documentation update on `release/pulse-0.4b-rc1-20261129` (source ref only, not a signed binary or stable publication).
2. Resolve/record the remaining operator evidence and any explicit deferral; ensure exact current CI is green. Obtain explicit permission to promote/merge.
3. Merge #12 to main using a merge commit (not squash/rebase), retaining its ancestry. Verify #12 is contained in main. Keep its branch until dependent #13 is retargeted.
4. Retarget #13 to main after #12 merges; recheck merge base, diff and CI, then merge using a merge commit. Confirm the resulting runtime tree matches the reviewed candidate and no extra changes were included.
5. Review and merge #14 independently if owner approval is obtained, with no runtime dependency on RI #4. Keep it Draft until then.
6. Record final main SHA and release disposition. Preserve the frozen candidate/ref, no force-update/delete, no physical flash. Do not mark a GitHub binary artifact or signed release as created.

**0.4C next:** a separately reviewed, opt-in rootless service with one physical Pico owner, strict identity and exclusive ownership, bounded reconnect/backoff, graceful shutdown and actual outage/endurance tests. Keep the IMU publisher lifecycle with PERIPH/Paky-01. No auto-enable or actuator access.

## Operator build-only UF2 audit — 29 November 2026

**PASS — build and file-address guard on the exact frozen RC1 source.** The operator fast-forwarded the clean 0.4B checkout from `8e2f929e` to `5edd7a915c0a0ef03b367862384b67dcbb261b3c` and built the embedded release locally. The supplied terminal transcript records:

```text
rustc 1.99.1 (58cf8f9c3 2026-10-13)
cargo 1.99.1 (5f94df478 2026-08-27)
UF2 SAFE: 221 blocks, all below persistent region 0x101FE000
06c5340c493bc39a951f3cb4b6b4b0566b4cdd26de33cb3b945fc4029a248bf4  pulse-pico-w-0.4b-rc-audit.uf2
=== BUILD AUDIT COMPLETE ===
```

The build succeeded in release profile with two nonfatal **embedded** Rust warnings in `firmware/pico-w/src/render.rs`: unused import `RgbColor` (line 15) and unread field `RenderData::invalid_frames` (line 176). These are distinct from the six host bridge warnings already resolved in 0.4B.3. Preserve the exercised embedded source in RC1; defer warning cleanup and any use of the invalid-frame counter to a separate reviewed firmware change.

The digest is **operator-reported for the generated local UF2 file**, not an independent readback or hash of the currently installed Pico firmware. No UF2 binary was uploaded or flashed. The existing address guard passed for all 221 blocks; this does not certify actual physical chip identity, full power-loss behavior, dependency resolution or the historical pre-flash journal backup. Toolchain versions are captured, dependency lockfiles/complete build provenance and the historical installed image digest remain unverified.

**Disposition:** close the current local build-only UF2 gate; retain the historical flash/backup evidence gap, separate LCD geometry/color observation and independent post-stop Console GET as residual review items. Do not force a new flash or BOOTSEL solely to recover historical evidence. Actual deployed Console outage recovery and service endurance remain separate 0.4C qualification. RC1 source branch remains pinned to `5edd7a915c0a0ef03b367862384b67dcbb261b3c`; this evidence-only addition goes to the PR #13 feature branch, not the frozen source ref. No merge, service activation or firmware/runtime change.

## Operator Console, LCD and historical backup inventory — 29 November 2026

**PASS — independent no-source GET and operator visual confirmation.** With the temporary publisher no longer running, the read-only Console endpoint `GET http://127.0.0.1:8088/api/v1/robots/paky-01/imu` returned JSON `null`, reported as `PASS: no fresh source (null)`. This confirms absent fresh data at the observation time; it does not measure the exact TTL transition. The operator also confirmed the Chronoscope display was correct following the requested visual check (LCD/colors/borders; no independent numeric offset measurement or photograph supplied).

**Historical backup inventory recovered (operator transcript).** A read-only search of the local OpenRGD tree found three regular files with the exact 8192-byte preference-journal size:

- `pulse-prefs-20261027T060726Z.bin`
- `pulse-prefs-before-04a-20261121T162401Z.bin`
- `pulse-prefs-before-04b-20261122T100520Z.bin`

The last two filenames correspond to the previously missing 0.4A/0.4B pre-flash backup evidence. Existence and size are confirmed by the supplied listing; contents, CRC-valid record counts, and digests are not yet verified. Filename timestamps are not independent proof of the capture sequence. Next, inspect the two identified dumps with the existing read-only decoder and record SHA-256 and restore targets. Do not read or write the Pico, enter BOOTSEL, or alter the backups. The current installed-image digest remains unknown; no signed/reproducible binary release is claimed.

The frozen RC1 reference remains unchanged. This evidence-only update is on PR #13. Actual deployed outage/recovery and endurance remain separate 0.4C qualification. Final source merge requires explicit authorization after the residual evidence review.

## Historical preference backups — offline decoder acceptance, 29 November 2026

**PASS (operator-reported, read-only file audit):** all three identified backups were read through the existing `scripts/inspect-pulse-preferences-dump.py` decoder, with a successful command exit. No device connection, new backup, file modification or flash operation was requested.

| File | Bytes | Erased pages | Valid records | Invalid/non-record pages | Latest valid restore target | SHA-256 |
|---|---:|---:|---:|---:|---|---|
| `pulse-prefs-20261027T060726Z.bin` | 8192 | 27 | 5 | 0 | seq 5, sector 0 slot 4, Italia / K2 CHRONONS | `478cb8f8eaa2952f402f901e24c4ba0c9262cafe81163a13cd16e0769ac7a3cc` |
| `pulse-prefs-before-04a-20261121T162401Z.bin` | 8192 | 23 | 9 | 0 | seq 9, sector 0 slot 8, Italia / K4 SYSTEM | `f14fac1b49f5d1995b180a655533021ece348173546d6fb70fe0e7c82526f9e5` |
| `pulse-prefs-before-04b-20261122T100520Z.bin` | 8192 | 23 | 9 | 0 | seq 9, sector 0 slot 8, Italia / K4 SYSTEM | `f14fac1b49f5d1995b180a655533021ece348173546d6fb70fe0e7c82526f9e5` |

The last two reported SHA-256 values are identical. Both files have the same decoded valid record count, erased-page count, and restore target, consistent with journal preservation during the 0.4A→0.4B progression. Identical file digests do not independently prove the acquisition sequence, separate captures, or the installed firmware contents. All three dumps were validated using the existing format/CRC decoder; no raw dump or local username/path was republished. The 29 Nov operator cold boot independently confirmed physical Italia/K4 restoration. The October dump is a later journal state (seq 5, Italia/K2) than the earlier seq 4 Italia/K3 observation in the historical 0.3C acceptance record; these observations do not conflict.

**Current consolidation disposition:** functional physical acceptance, continuous page dwell, warning-free host build, local RC1 UF2 address guard, backup decoder audit, Console no-source GET, and operator visual LCD checks are complete. Recommend consolidating the bounded observation-only source baseline via the planned #12 → retarget #13 → #13, then independently approved #14 documentation review, after exact-head CI and explicit operator approval. Do not promote the source candidate as a signed, byte-reproducible, or independently read-back firmware binary. The frozen RC1 and 0.3C refs stay unchanged. Record residual limitations rather than repeating destructive hardware operations: historical full flash transcript and installed image hash, dependency lock/toolchain completeness, exact timing and K4 sender-pause measurement, matched before/after comparison only if quantitative savings are claimed, and the two nonfatal embedded warnings. Actual shared Console outage/reconnect, unattended supervision, graceful service stop and endurance remain required for 0.4C deployment qualification, not passed by these bounded benches. No runtime code, firmware, service, canonical RI contract, or merge change in this evidence update.
