# PULSE-0.4B — One USB owner, visible-page telemetry

**Status:** source candidate, not physically flashed or accepted.
**Source parent:** PULSE-0.4A draft `feat/pulse-0.4-k4-system-readonly`.
**Physically accepted rollback:** `release/pulse-0.3c-physical-20261027`.

## Resource policy

| Resource | K1 SOMATIC / K2 CHRONONS | K3 IMU | K4 SYSTEM |
| --- | --- | --- | --- |
| Linux host sampler | OFF | OFF | ON, max 1 Hz |
| Console HTTP /healthz | OFF | OFF | ON, max 1 Hz |
| Pulse read-only IMU WS | closed | connected | closed |
| IMU USB forwarding | OFF | <=10 Hz | OFF |
| SYS USB forwarding | OFF | OFF | <=1 Hz |
| Pico redraw | on UI change | on new accepted IMU / status | on accepted SYSTEM / status |

The separately operated WIT/CH340 **IMU publisher must not be stopped automatically** when K3 is hidden; it may have other Console consumers. This optimization reduces the incremental work of the Chronoscope bridge, not independently owned sensor acquisition. With both K3/K4 hidden, only the bounded blocking serial wait for page changes remains.

## Safe protocol extension

- **Existing** PULSE/1 `RP` (HELLO, synthetic DEMO/ACK) and PULSE/IMU-1 `IM` (Probe/ACK, real sensor observations) remain separate and unmodified.
- PULSE/SYS-1 `SY` adds two **opt-in** non-actuating frames: `SubscribePage` (host -> Pico, request *only* UI observation) and `PageHint` (Pico -> host, page index 0..3 and monotonic sequence). Page hints use the same 18-byte CRC-checked SYS framing; no commands to change the page exist.
- Pico **never emits page hints for old clients**, because only `mux-live` subscribes. `imu-live` and `system-live` remain backward-compatible.
- Pico emits hints on visible page change and then every 1500ms, with **no LCD redraw or flash write**. Host discards duplicate/out-of-order hints; a missing hint for >5s disables both source forwarders until a fresh page is received.
- Every CDC session requires PULSE/1 HELLO, IMU Probe/ACK and SYS Probe/ACK; `mux-live` refuses to transmit observations to unknown/old firmware. Page hints carry only local UI selection, not robot status or authentication.
- The Pico K4 SystemView still expires after 2500ms and K3 ImuView after 800ms. Old samples remain marked STALE/muted when hidden; on USB DTR close samples clear to NO SOURCE.

## One host-owned USB device

The new command is:

```bash
cargo run -p pulse-bridge -- mux-live \
  /dev/serial/by-id/usb-OpenRGD_RGD_Pulse_Pico_W_prototype-if00 120
```

It opens exactly one Pico USB CDC port. It **never** opens the WIT/CH340 IMU serial, CAN bus, motor driver or voltage sensors. Serial port identity is validated; no guessing `ttyACM0`, no arbitrary host/URL for the Console. It uses the existing trusted-local, loopback-only Console WS solely while K3 is visible, not an authenticated public endpoint.

`imu-live` and `system-live` still exist for dedicated regressions; **never run any of these in parallel** with `mux-live`.

The PULSE/SYS-1 host read-only probe and Console /healthz are not robot readiness or motion/safety authority. All unsupported CAN, motors and drive voltage remain `N/A` on K4.

## Host-only tests

```bash
cd ~/openrgd/worktrees/rgd-pulse-mux04b
cargo test --workspace
cargo fmt --all -- --check
cargo run -p pulse-bridge -- system-preview
```

No Pico USB access is required for the tests. The host preview must report Linux RAM/uptime and Console health as before, not simulated/guessed motor telemetry.

## Firmware build-only verification

```bash
cd ~/openrgd/worktrees/rgd-pulse-mux04b/firmware/pico-w
cargo build --release
elf2uf2-rs \
  target/thumbv6m-none-eabi/release/pulse-pico-w \
  pulse-pico-w-0.4b-mux-candidate.uf2
python3 ../../scripts/check-pulse-uf2-prefs.py \
  pulse-pico-w-0.4b-mux-candidate.uf2
```

Do **not** flash until host + Pico CI, UF2 protection and physical device identity are independently verified. Before flashing standard RP2040 Pico W in BOOTSEL, use `picotool` read-only backup of the last 8KiB journal `0x101FE000..0x10200000`. Never mass-erase, flash STM32, touch ST-LINK/CAN or power motors.

## Physical acceptance matrix — pending

1. Preserve 0.3C source and the existing protected preferences; flash only reviewed 0.4B UF2 to a confirmed RP2040 Pico W. Verify 0.3C colors/MADCTL, LCD X=1 Y=2, Italia skin/K3 persistence and button mappings.
2. Close old Pico CDC serial clients, not the separately owned IMU publisher. If publisher is running, ensure it is **the only WIT serial owner**. If not, K4 should still work while K3 correctly reports no fresh source.
3. Start bounded `mux-live <exact-pico-by-id> 120`. Expect HELLO, IMU Probe/ACK, SYS Probe/ACK and page subscription. Keep this as the **sole** Pico serial client.
4. Select **K3**. Host log should say `PICO VIEW = K3`, then `Console read-only WS subscribed`, then `K3 IMU #...`. Real K3 sensor-frame values update; missing IMU data must become STALE/NO SOURCE rather than DEMO.
5. Select **K4**. Host log says `PICO VIEW = K4`, K4 Linux RAM/uptime and verified Console process status update at 1Hz; motors/CAN/drive voltage remain `N/A`.
6. Select **K1** then **K2** for at least 3s each. No additional K3/K4 source frames should be forwarded while hidden; the bridge remains connected and CPU should be low, not spin-looping.
7. Return K3 then K4. Each page refreshes without restarting the bridge, extra publisher, WIT serial reader or Pico CDC process.
8. Allow `mux-live` to exit, then run **separate** `serial-demo` 20/20 and 100/100 CRC ACK, and verify DTR reopen. Repeat real K3 and K4 standalone regressions only when Pico CDC is free.
9. Independently test source loss, WebSocket unavailable, invalid/replayed page hints and safe rollback to the frozen 0.3C if necessary.

## CI and physical gates

- [ ] Host tests and format; page hint CRC, invalid page, replay/timeout, source-selection tests.
- [ ] Pico BOOT2/vector and flash partition compile gates.
- [ ] Local UF2 address map below `0x101FE000`.
- [ ] Per-page CPU/memory and fd baselines measured separately; preliminary single mux-live process snapshot: 0.3% CPU, 3864 KiB RSS (22 Nov). No publisher comparison yet.
- [x] Physical K1↔K4 page hints and real K4 Linux RAM/uptime/Console in one Pico CDC process (22 Nov). K3 **WebSocket subscription only** verified; no forwarded IMU sample line in supplied logs.
- [x] PULSE/1 sequential 20/20 + 100/100 CRC ACK (29 Nov; all sequences/values checked, zero unexpected).
- [x] Physical source activation/recovery, publisher-stop STALE and bridge-close NO FEED on 0.4B (29 Nov operator report).
- [ ] Independent post-stop Console GET and unavailable WebSocket/reconnect regressions; exact transition timing not measured.
- [ ] No motor/CAN commands, no container-as-host metrics, no untrusted "healthy robot" claims.

## Future always-on deployment

After the complete physical acceptance, operate **one** managed host service for the multiplexed bridge with bounded restart/backoff and strict device identity, no sudo and no duplicate serial ownership. Do not auto-install or auto-enable in this candidate. Source acquisition (publisher) remains a separate, explicit service with its own lifecycle. No control surface should automatically start motors or sensors.

## Physical adaptive mux bench — 22 November 2026

**Operator-reported functional PASS for USB negotiation, page selection and K4 data.**
The actual mini-PC `pulse-bridge mux-live` process was observed at elapsed
`01:36` (within a bounded 120s session), using:

```text
PID 134989   %CPU 0.3   RSS 3864 KiB   ELAPSED 01:36
PULSE/1 HELLO OK
PULSE/IMU-1 PROBE/ACK OK
PULSE/SYS-1 PROBE/ACK OK
PULSE/SYS-1 page subscription requested (Pico decides current K page)
Adaptive policy: K3 IMU only when viewed, K4 Linux at 1Hz when viewed
PICO VIEW = K4
K4 HOST #1 uptime=430645s RAM=42% Console /healthz=OK
K4 HOST #2 uptime=430646s RAM=42% Console /healthz=OK
K4 HOST #3 uptime=430647s RAM=42% Console /healthz=OK
PICO VIEW = K1
PICO VIEW = K2
PICO VIEW = K3
Console read-only WS subscribed (K3 visible)
PICO VIEW = K4
K4 HOST #10 uptime=430665s RAM=41% Console /healthz=OK
K4 HOST #20 uptime=430675s RAM=42% Console /healthz=OK
PICO VIEW = K1
PICO VIEW = K2
PICO VIEW = K3
Console read-only WS subscribed (K3 visible)
PICO VIEW = K4
K4 HOST #30 uptime=430692s RAM=41% Console /healthz=OK
K4 HOST #40 uptime=430703s RAM=41% Console /healthz=OK
PICO VIEW = K1
PICO VIEW = K2
PICO VIEW = K3
Console read-only WS subscribed (K3 visible)
```

**Proven by this captured output:** three independent protocol negotiation
responses accepted; Pico-to-host page hints received for all four K pages;
read-only Console WS subscription initiated only for K3; K4 host Linux
uptime/RAM and `/healthz` sampled and forwarded; one Pulse Bridge process
remained active throughout the observed page switching. No concurrent Pico
serial reader is reported.

**Observed resource sample:** `%CPU 0.3` and `RSS 3864 KiB` (~3.77 MiB)
at elapsed `01:36`. This is a **single process snapshot**, not a controlled
per-page utilization comparison or proof of 24/7 stability. PID is session
ephemeral, not a contractual device identity.

**Open gates:** The pasted trace shows K3 WS subscriptions but **no**
`K3 IMU #... forwarded` lines. Therefore real IMU sample delivery in
`mux-live` remains **UNVERIFIED**; the separately managed IMU publisher
may have been stopped. Test a fresh Console IMU GET while K3 is visible,
then inspect bridge IMU summary. The trace does not include the final
`PULSE MUX SUMMARY`, a controlled source-stop `STALE/N/A` test, or
post-update `PULSE/1` serial-demo 20/100 ACK regressions. Do not merge
0.4B until these are addressed.

No claims of measured motor/CAN/drive voltage or motion readiness.
The accepted 0.3C source rollback branch is unchanged.


## PULSE-0.4B.1 — K3 source readiness & reproducible regression (25 Nov 2026)

**Scope of changes:** host Pulse Bridge diagnostics, read-only Console GET
preflight and offline tests only. The firmware already installed in the
Pico from the prior 0.4B test does **not** need to be reflashed for these
changes. `PULSE/1`, `PULSE/IMU-1`, `PULSE/SYS-1` wire frames, Pico
flash, hardware ownership, and the 0.3C rollback branch are unchanged.

### Why K3 showed a WebSocket but no IMU lines

The 22 Nov log proves the Console WS was **connected**, not that the
publisher had sent a fresh real IMU observation. No `K3 IMU #...` or
`PULSE MUX SUMMARY` was supplied. The missing publisher is a plausible
cause, **not verified root cause**; first inspect Console's physical
observation GET and whether the sole WIT/CH340 reader is running.

The mux now distinguishes:
- `Console WS ... awaiting physical samples`: subscriber connection only;
- `K3 IMU #...`: an accepted real Console sample sent over Pico USB;
- `K3 NO VERIFIED IMU SAMPLES after 4s`: K3 displayed without any
  accepted sample; warns once per K3 visit, does not auto-start publisher;
- `PULSE MUX SUMMARY ... K3_visits/N_empty/WS_imu_received/WS_connect_failures`:
  helps distinguish no source, rejected samples, and forwarding.

No source or failed validation automatically remains `STALE/N/A`, and K4
keeps working. Changing pages cannot turn a Console health check into
a sensor-health claim.

### Read-only preflight (no Pico port opened)

On the physical Ubuntu mini-PC, not in Docker:

```bash
cd ~/openrgd/worktrees/rgd-pulse-mux04b
git fetch origin feat/pulse-0.4b-adaptive-multiplex
git merge --ff-only origin/feat/pulse-0.4b-adaptive-multiplex
python3 scripts/pulse_mux_imu_preflight.py
```

Expected: `IMU_CONSOLE_STATUS=FRESH_CONSOLE_OBSERVATION` followed by
sequence and same-host observation age. A Console `null` yields
`NO_FRESH_SOURCE`; invalid schema/source/time/robot/motion claims fail
closed and exit nonzero. Preflight does **not** authenticate the WIT
device independently and does not open sensor serial or change publisher
lifecycle.

If `NO_FRESH_SOURCE`, inspect the independently managed Paky-01 IMU
publisher; do **not** spawn a second reader on CH340. Correct the
source-lifecycle problem before claiming multiplex K3 PASS.

### Bounded operator acceptance: K3 + K4 + PULSE/1

```bash
cd ~/openrgd/worktrees/rgd-pulse-mux04b
bash scripts/pulse-mux-acceptance.sh
```

This script fails before USB use if the Console cannot supply a fresh
claimed physical IMU observation; validates one by-id Pico CDC, refuses a
busy serial device, runs one `mux-live` for 120 seconds and records logs
in `~/openrgd/reports`. While running, select K3 for >=10s, then K4 for
>=5s, K1 and K2, and K3 again. It requires *nonzero* real IMU and K4
forwarding, actual K3/K4 page hints, and a final mux summary. Once
mux-live has closed the Pico serial, it runs **sequential** synthetic
20/20 and 100/100 PULSE/1 ACK regressions, with zero unexpected frames.

This test **never flashes the Pico**, opens WIT/CH340, installs a
service, starts a publisher, reads CAN, or issues motor commands. It is
an operator physical test, not an unattended background process.

Separate gates still remain: calibrated end-to-end rate/latency,
publisher-stop `RAW→STALE`, cold-boot preference retention after 0.4B,
long-run stability and a controlled per-page CPU/RAM comparison. Do not
merge PR #12/#13 solely on the basis of passing unit tests, preflight,
or one short mux session.

**Reality Ingress note:** [Pulse PR #14](https://github.com/OpenRGD/rgd-pulse/pull/14)
is coordination-only and does not alter this real IMU flow. RI evidence
refs cannot be promoted to K3 physical samples or History/Chronons.


## PULSE-0.4B.1 — Physical multiplex and legacy USB acceptance — 29 Nov 2026

**PASS — operator's Paky-01 mini-PC / physical Chronoscope, bounded 120-second mux session followed by two sequential legacy USB sessions.** The operator updated the host checkout to the 0.4B.1 candidate (expected source SHA `2cdc688dd4d6a9a5e5fcb0ccbc3a9cfcffff84da`) and ran its offline Python tests (6/6 PASS). Firmware was not reflashed for the host diagnostics patch. The log does not itself include a git HEAD or installed binary hash, so source identity is based on the documented update procedure and operator report.

The prior host check found the user-level managed IMU unit not installed, no manually running IMU publisher and no fresh Console source. The operator reactivated the existing bounded exclusive Paky-01 publisher following hardware/token/owner checks; no new service installation or new reader was requested. Preflight then returned:

```text
IMU_CONSOLE_STATUS=FRESH_CONSOLE_OBSERVATION
sequence=216 host_observation_age_ms=99
K3 SOURCE READY: Console has a fresh claimed physical sensor observation.
```

The supplied report is named `pulse-mux-0.4b-20261129T033857Z.log`, SHA-256 `e82a9709a4ee9947d0eac0bb20c2619120dab1c7d514b5b4163937178ec6faa2`. Only relevant aggregate data and redacted excerpts are retained here; do not publish the raw local log containing host paths.

```text
PULSE/1 HELLO OK
PULSE/IMU-1 PROBE/ACK OK
PULSE/SYS-1 PROBE/ACK OK
PICO VIEW = K3
Console read-only WS connected (K3 visible; awaiting physical samples)
K3 IMU #1 seq=618 age=186ms RAW / YAW_UNCAL
K3 IMU #2 seq=619 age=79ms RAW / YAW_UNCAL
K3 IMU #3 seq=621 age=4ms RAW / YAW_UNCAL
...
PICO VIEW = K4
K4 HOST #1 uptime=578589s RAM=49% Console /healthz=OK
...
PULSE MUX SUMMARY: IMU forwarded=539 SYS forwarded=7 rejected=0 K3_visits=5 K3_empty=0 WS_imu_received=1037 WS_connect_failures=0 (source-only)
PULSE ACK SUMMARY: 20/20 confirmed, 0 unexpected frames
PULSE ACK SUMMARY: 100/100 confirmed, 0 unexpected frames
```

Review of every ACK in both serial-demo sections confirmed all 120 expected sequence/value pairs in order, without duplicates. Of 56 individually logged IMU forwardings, host observation age min/median/max = 1/4/237 ms; this is a sampled host-side age, not an end-to-end display latency distribution. The difference between received and forwarded IMU counts is compatible with adaptive/rate-limited forwarding, not proof of transport loss. USB IMU writes counted as forwarded are not per-sample Pico ACKs.

All four K pages were selected; K3 WS subscriptions and new IMU samples resumed on all five K3 visits; K4 Linux metrics were sent. This closes the previously missing K3 physical source/forwarding and legacy 20/100 regression gates from 22/25 Nov. Operator reported the full acceptance script PASS. Publisher availability and read-side observations are not independent physical identity, pose, calibration, or actuation attestation.

**Remaining physical/quality gates:**
- Controlled loss of the *same manually started* IMU publisher with mux and K3 still connected: observe RAW → STALE, Console latest null after expiry, K4 still live, and N/A after CDC closes; never terminate a different service or start a second reader.
- Cold power-cycle persistence for applied skin and last K page on the current firmware, with CDC closed and sufficient idle time for preference journal writes; preserve the 0.3C rollback.
- Controlled per-page CPU/RAM and long-running/reconnect measurement; earlier 0.3% CPU / 3864 KiB RSS was a preliminary snapshot only.
- Local build-only UF2 guard and journal-backup evidence remain to be reconciled; no new flash requested.
- Local debug compilation reported six non-fatal warnings (unused imports `thread` and `Read`; dead-code `REST_LATEST_URL`, `NotImu`, `parse_rest_latest`, `StreamGuard::reset`). Track a separate source cleanup after acceptance rather than change the physically tested code now.

**Disposition:** keep #12/#13 Draft pending remaining agreed gates; no merge, firmware changes, service installation, or RI integration changes.

## PULSE-0.4B.2 — Physical source loss and recovery — 29 Nov 2026

**PASS (operator-confirmed, physical Pico): initial no-source, source activation during an existing mux session, live IMU, source stop to STALE, USB close to NO FEED.**

A bounded 300-second `mux-live` session was explicitly started with the existing IMU publisher off and the Console returning NO_FRESH_SOURCE. All three protocol handshakes passed. With K3 selected, the bridge connected to the Console WebSocket and emitted the expected warning after 4s without accepted IMU observations. The independently managed temporary Paky-01 publisher was then started; the same mux process began forwarding accepted samples without any USB reconnect or bridge restart.

Selected host log evidence:

```text
PICO VIEW = K3
Console read-only WS connected (K3 visible; awaiting physical samples)
K3 NO VERIFIED IMU SAMPLES after 4s: WS connection is not sensor evidence
K3 IMU #1 seq=1 age=7ms RAW / YAW_UNCAL
K3 IMU #2 seq=3 age=4ms RAW / YAW_UNCAL
...
K3 IMU #120 seq=261 age=1ms RAW / YAW_UNCAL
PICO VIEW = K4
K4 HOST #3 uptime=579996s RAM=50% Console /healthz=OK
PICO VIEW = K3
Console read-only WS connected (K3 visible; awaiting physical samples)
K3 NO VERIFIED IMU SAMPLES after 4s: WS connection is not sensor evidence
```

The operator stopped only the manually started publisher with Ctrl+C while the mux remained connected, and confirmed K3 physically showed STALE. After stopping mux-live with Ctrl+C, the display showed NO FEED. K4 produced valid host snapshots in the same session, independently of K3. The exact ordering of the K4 snapshot relative to publisher stop was not separately timestamped.

Publisher shutdown report:

```json
{"valid_wit_frames":1048,"checksum_errors":0,"discarded_bytes":0,"accepted_or_previewed":262,"skipped_incomplete":0,"http_failed":0,"delivery_errors":{}}
```

The publisher counters describe the operator's bounded run; do not equate decoded WIT frames with complete IMU observations or USB ACKs. The mux log was interrupted intentionally, so this run has no final mux summary. The earlier completed 120-second 0.4B.1 bench supplies the forwarding counters and 20/100 USB ACK evidence.

**Remaining:** exact stale-delay measurement, independent Console GET null after publisher stop, unavailable WebSocket/reconnect test, cold-boot preference/geometry regression, per-page CPU/RAM and long-run acceptance, UF2/backup evidence reconciliation, and six non-fatal host compilation warnings. The initial NO_FRESH_SOURCE and later source recovery are distinct from a Console process outage. No firmware or publisher modification, no permanent service installation, no automatic merge, and no new hardware owners.

## PULSE-0.4B.2 — Physical cold-boot preference retention — 29 Nov 2026

**PASS (operator-confirmed):** after fully removing and restoring power to the
Chronoscope, the firmware restored the previously selected **Italia** skin
and **K4 SYSTEM** page. This verifies the requested persistent UI choices
on the current physical 0.4B installation, after the mux/USB/source-loss
benches. No BOOTSEL, new firmware, or journal modification was requested
for this regression.

The operator did not separately report LCD offsets/colors, a flash-journal
readback, saved-record sequence, exact power-off interval or a second
skin/page combination in this test. Those are not newly certified by
the reported retention PASS.

The remaining acceptance work is host-side per-page CPU/RSS and endurance
measurement, separately documented Console GET/WS loss/recovery evidence,
UF2/backup evidence reconciliation, and cleanup of the six compiler
warnings before repository consolidation. Preserve the physically
accepted 0.3C fallback. No new runtime changes, publisher lifecycle owner,
RI integration, deployment or merge.

## PULSE-0.4B.3 — Performance & final polishing (29 Nov 2026)

Host-only follow-up; the Pico firmware, USB protocol and preference journal are frozen. The six observed Rust warnings are resolved without relaxing live source validation: unused imports and unreachable NotImu branch removed; offline REST parser/URL retained in test builds; the existing StreamGuard reset is used on a new subscription. Normal mux-live remains bounded and adaptive. The fixed loopback Console connection now applies TCP and per-I/O timeouts before the upgrade; no redirect following. A failed Pong in mux schedules a reconnect rather than closing the Pico session. These are per-I/O limits, not a hard deadline against a malicious slow peer. Local synthetic tests exercise failed silent upgrades and a subsequent successful upgrade; no production Console outage is induced.

Opt-in `mux-bench` uses the same bridge loop, with per-page lease-window metrics. It measures process CPU time (CLOCK_PROCESS_CPUTIME_ID) divided by elapsed wall time, as a percentage of **one CPU core**, and samples VmRSS (KiB) at the start and end of each window. Boundary RSS is not peak memory; this measures the Rust bridge alone, not Console, the publisher or the whole robot. Page transitions and the final normal exit delimit windows, not exact physical display timestamps. In ordinary mux-live, profiling performs no additional /proc or clock reads. Each report includes deltas of actual host forwarding and WS counters (not per-sample Pico ACKs). No new payload storage or acquisition.

Physical benchmark procedure: build the release bridge, start the existing sole bounded IMU publisher if necessary using its previously reviewed preflight, then confirm fresh Console data. With motor power off and exactly one identified free Pico CDC, run `target/release/pulse-bridge mux-bench "$PICO" 180` and keep each page K1, K2, K3 and K4 visible for at least 20 seconds (then return to K3). Let the session finish normally. Record PULSE PERF lines and final summary. K1/K2 windows must have no IMU/SYS forwarding or WS connect attempts; K3 must have fresh IMU forwarding with SYS=0; K4 must have SYS forwarding with IMU and WS connect attempts=0. Zero source rejects/connect failures are desired in a healthy run; a source outage is a separate test. No arbitrary CPU threshold is declared before measuring. Note measurement overhead and scheduling effects, compare with the previous preliminary debug-build snapshot only descriptively. Long-running managed-service endurance belongs to 0.4C.

Pending physical gates: measured page windows, post-stop Console GET, LCD color/geometry observation, reconciliation of existing UF2 guard/backup evidence; real Console outage not required on the live shared stack for the synthetic WS test. Keep PRs Draft, no merges or hardware/service changes.

## PULSE-0.4B.3 — Physical release-build profiling — 29 Nov 2026

**PASS — adaptive forwarding and observed low bridge resource use; partial coverage of planned dwell-duration gate.** The operator ran the optimized 0.4B.3 `mux-bench` on Paky-01's physical mini-PC with the Chronoscope and the existing temporary IMU publisher. The source candidate is `8e2f929eed224377916e0b45998365b518d780e0` (previous update/build procedure; the supplied bench transcript does not independently include a Git HEAD or binary digest).

Preflight: `FRESH_CONSOLE_OBSERVATION`, sequence 112, age 149 ms. PULSE/1 HELLO, IMU-1 PROBE/ACK and SYS-1 PROBE/ACK all passed. The nominal 180-second bench ended normally and produced eight closed profiling windows and a complete mux summary.

### Physical measurements

| Page | Visits | Wall ms | CPU ms | Weighted CPU % of one core | Boundary RSS KiB min–max | IMU | SYS | WS received | WS connect attempts | Rejected |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| K1 | 1 | 2802 | 2.727 | 0.0973 | 2656–2656 | 0 | 0 | 0 | 0 | 0 |
| K2 | 2 | 8076 | 6.757 | 0.0837 | 2656–2656 | 0 | 0 | 0 | 0 | 0 |
| K3 | 3 | 121425 | 147.759 | 0.1217 | 2496–2664 | 549 | 0 | 1068 | 3 | 0 |
| K4 | 2 | 47803 | 62.662 | 0.1311 | 2496–2660 | 0 | 47 | 0 | 0 | 0 |
| Total | 8 | 180106 | 219.905 | 0.1221 | 2496–2664 | 549 | 47 | 1068 | 3 | 0 |

CPU percentages are derived as 100 × summed process CPU ms / summed window wall ms, not unweighted averages of individual percentages. The eight rounded wall intervals sum to 180.106s. Boundary RSS is approximately 2.44–2.60 MiB, not peak RSS or PSS. These are bridge-process measurements only; neither the publisher nor Console/container load is included. This is an optimized release bench, so the earlier debug-build 0.3%/3864 KiB lifetime snapshot is not a controlled before/after comparison.

```text
PULSE MUX SUMMARY: IMU forwarded=549 SYS forwarded=47 rejected=0 K3_visits=3 K3_empty=0 WS_imu_received=1068 WS_connect_failures=0 WS_disconnects=0 (source-only)
```

All per-window counts sum exactly to the corresponding session totals. K1/K2 had no IMU/SYS forwarding or WS attempts; K3 had only accepted IMU forwarding; K4 had only SYSTEM forwarding. All three K3 visits forwarded observations. No rejected samples, unexpected WS disconnects or failed WS connections were logged. Physical interaction was reported correct by the operator. The SYS rate was about 0.983 samples/s over K4 windows; IMU forwarding averaged 4.52 samples/s across K3 wall time (first window 5.16/s, final window 4.04/s). The publisher was started with a 180s operating duration rather than 600s, before the benchmark began. Earlier expiry during the final K3 visit is plausible but is not proven by this trace; do not infer packet loss or reduced hardware sensor rate from these averages. Forwarded counts are host writes, not per-sample Pico ACKs.

**Remaining measurement gate:** K1 had only 2.802s, K2 8.076s total over two short visits; neither satisfies the planned >=20s continuous per-page dwell. K3 and K4 each have a qualifying window. A focused repeat holding K1 and K2 for >=25s each with the publisher already off can complete idle-page dwell evidence without repeating the live-IMU acceptance. Do not claim equal-duration controlled A/B savings or unattended endurance based on this run. Actual deployed WS outage/recovery is separate from successful resubscription on page entry; the offline loopback test remains the verified failure/recovery test.

**Disposition:** document the successful physical 0.4B.3 functional bench now. Keep the short idle-page dwell, post-stop Console GET, separate LCD and existing UF2/journal evidence reconciliation explicit before repository consolidation. No new source, firmware, service, flash, or merge. Long-running service endurance remains 0.4C.

## PULSE-0.4B.3 — Idle-page dwell acceptance — 29 Nov 2026

**PASS — all four planned continuous page dwell windows now covered across the two physical release-build benches.** The follow-up 90-second `mux-bench` began on K3 with no source samples and then visited K1 and K2. All three USB protocol handshakes passed; K3 emitted its expected no-sample warning after 4 seconds. The run ended normally.

| Page | Wall ms | CPU ms | CPU % of one core | Boundary RSS KiB start–end | IMU | SYS | WS received | WS connect attempts | Rejected |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| K3 (no feed) | 5131 | 2.500 | 0.049 | 2492–2648 | 0 | 0 | 0 | 1 | 0 |
| K1 | 47086 | 38.072 | 0.081 | 2648–2648 | 0 | 0 | 0 | 0 | 0 |
| K2 | 37782 | 29.434 | 0.078 | 2648–2648 | 0 | 0 | 0 | 0 | 0 |

```text
PULSE MUX SUMMARY: IMU forwarded=0 SYS forwarded=0 rejected=0 K3_visits=1 K3_empty=1 WS_imu_received=0 WS_connect_failures=0 WS_disconnects=0 (source-only)
```

Both idle-page windows exceed 30 seconds, and neither requested IMU/SYS forwarding nor initiated a WS connection. The idle windows total 84.868s and 67.506ms process CPU time (weighted 0.07954% of one core); boundary RSS stayed at 2648 KiB (~2.586 MiB). All three rounded windows sum to 89.999s and 70.006ms CPU (weighted ~0.07779%). These figures describe the bridge process only and are not peak RSS/PSS, a matched-condition A/B comparison or endurance evidence. The K3 empty visit is expected for a deliberately absent source, not a rejection or connection failure.

Together with the first 180-second physical run, this completes the adaptive-routing and per-page dwell measurement gate. The first run's live IMU/SYS observations and second run's idle behavior remain separate observations rather than a matched live/idle experiment. No further performance tuning is justified by these results.

**Next:** 0.4B.4 consolidation review: reconcile prior build/UF2 guard and journal-backup evidence without reflashing, separate LCD geometry/color observation and post-stop Console GET; document limits of the synthetic WS recovery test versus actual deployed outage/reconnect. Long-running supervision remains 0.4C. No changes to runtime code, firmware, hardware ownership, services or contracts; keep PR #13 Draft pending consolidation.

## PULSE-0.4B.4 — Consolidation disposition

The 29 Nov consolidation review reconciles the historical gates and later operator evidence in [RELEASE-PULSE-0.4B-RC.md](RELEASE-PULSE-0.4B-RC.md). The code exercised in 0.4B.3 is pinned; all subsequent changes on this branch are documentation only. No earlier unchecked gate is silently converted to PASS. The README and roadmap describe the candidate rather than an already published binary release.
