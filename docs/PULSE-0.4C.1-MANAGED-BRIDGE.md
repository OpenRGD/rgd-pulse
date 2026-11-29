# PULSE-0.4C.1 — Managed Bridge Lifecycle

**Status: source-only candidate, not installed or commissioned.** This is the historical 0.4C.1 design; 0.4C.1A supersedes the provisional serial-less identity and managed CLI with [an explicit hardware binding](PULSE-0.4C.1A-HARDWARE-IDENTITY.md). Based on frozen 0.4B source commit bb28e208302cd666952fa28147f2f12f26f500ee. No firmware changes, new sensor owners, service activation or module-registry promotion.

## Responsibility

Pulse owns a single local USB CDC consumer/display session. Paky-01's exclusive WIT/CH340 publisher and its future PERIPH-managed lifecycle remain independent. The Console owns its read-only local fan-out. RI is not in the live path. K1/K2 remain unbacked by real Somatic/History; K4 unsupported motor/CAN/voltage data remains N/A. No new API, commands, tokens, serial write to sensors or robot motion authority.

PERIPH main a36c2d7c42b0bb3f4b2e4c78b42b999be0fac6cd and PR #3 584348bd70b51d2f305430f373445eecd05a8e51 were reviewed: device identity/presence, acquisition lifecycle and stream freshness are distinct. This service does not implement or bypass PERIPH's operator authorization, lease or revocation protocol. It is a local user-managed consumer, not an externally authorized acquisition broker. A future Console/PERIPH control surface requires a separate owner-approved integration, no shell proxy.

## Lifecycle

* New explicit **mux-service <exact Pico by-id>** reuses the bounded mux's session code. The old mux-live and mux-bench remain bounded (1..600 s). No periodic forced disconnect during healthy service operation.
* One process, one serial handle and one cooperative same-UID lock for managed instances, retained across reconnect/backoff. Native TTY exclusivity also requested. A different already-open noncooperating process or privileged user is not defeated by this lock; verify free CDC before commissioning. Never terminate an unrelated owner.
* Before every managed USB open, the exact by-id symlink must resolve to /dev/ttyACM followed by digits; character-device identity, unique matching USB VID/PID (c0de:cafe), manufacturer/product are checked through Linux sysfs. Re-check binding and opened fd identity before sending protocol frames. The frozen Pico has no unique USB serial. This is a prototype binding, not cryptographic device attestation; two matching units fail closed, do not substitute an arbitrary device.
* Every reopened USB session performs HELLO + IMU PROBE/ACK + SYS PROBE/ACK and requests local page hints. No new packet kinds or navigation commands. Existing 5s lease suppresses forwarding; at 10s without a valid hint the managed session closes and retries.
* Device missing/busy/invalid or session fault -> close/drop port -> retry after 1, 2, 4, 8, 16, 30 seconds (30s cap); reset after a session lasting at least 30s. No busy spin or separate USB worker. K3 Console reconnect stays on existing 3s policy, only when K3 is selected; K4 remains independent. The prior per-I/O WS timeouts are not an absolute deadline against a malicious local slow peer.
* SIGTERM/SIGINT request orderly exit; no I/O in signal handler. Session closes/deasserts DTR where possible and releases lock. Device unplug may prevent DTR ioctl; descriptor closes regardless. Existing handshake limits and socket timeouts bound normal shutdown; systemd timeout and watchdog cover stalls. No stop/start of publisher or Console.
* User unit Type=notify; READY means supervisor running, **not hardware or robot ready**. STATUS updates on page changes and every 5s; bounded retry waits also feed the watchdog. 30s watchdog, Restart=on-failure, 5s restart delay, 4 starts/60s, 20s start/stop timeout. Journal transitions and 60s aggregate heartbeat replace routine sample logging. Counters reset at session reopen; no payload storage. No root, sudo, Docker socket, privileged groups, loginctl linger or enable requested. Existing user USB permissions required.

## Source-only validation

Build on a development checkout, not the frozen release branch:

    cargo test --workspace
    cargo fmt --all -- --check
    RUSTFLAGS="-D warnings" cargo build --release -p pulse-bridge

Unit tests exercise backoff, duplicate USB identity with synthetic sysfs paths, invalid tty names, real same-UID cooperative lock contention/release using temporary files, abstract notify datagrams, page hint expiry and existing protocol/source contracts. These do not assert actual USB reconnect or user-systemd watchdog behavior. No new crate dependency.

## Operator commissioning (next gated step)

The example unit is deploy/systemd/openrgd-pulse-bridge.service. It uses the specific existing Paky-01 prototype by-id and a dedicated binary path in the operator home. Do not install, start or enable from CI. First review SHA, actual sysfs/udev identity, USB permissions, free port (all owners), rootless manager availability and existing unit/binary inventory. The new mux-service-check command uses the same binding checks but never opens the CDC or creates the runtime lock; it does not establish exclusivity or permission to start. Then explicitly stage the release binary and unit without overwriting another deployment. Validate the user unit with systemd-analyze verify in the actual host environment, daemon-reload, start only after approval. Never start alongside an existing manual Pulse client. A second managed command must fail lock acquisition even if the Pico is absent. Keep boot enablement and linger out of this initial qualification.

Acceptance:
1. Start with Pico disconnected: active supervisor in waiting/retry, no other device opened.
2. Attach exact Pico: same process negotiates three protocols; K1/K2 idle, K3 real publisher feed if available, K4 real Linux. Unplug/replug at least three times with no competing reader, all handshakes renewed, fresh samples only.
3. Stop temporary publisher: K3 stale/NO FEED as appropriate; K4 still updates. Restart only the existing independent publisher. Do not induce a shared production Console outage without owner coordination; use an isolated authorized test first. Verify actual WS loss/recovery without restarting Pico.
4. Stop the user unit: clean exit within timeout, no service restart, free CDC and no-feed display; no impact on PERIPH/Console or publisher. Test second instance denial and deliberate process stall/crash recovery in controlled lab, not by killing unrelated processes.
5. Repeat legacy 20/20 + 100/100 CRC ACK after service stops; inspect cold-boot preferences without reflashing. Monitor CPU/RSS, descriptors, journal growth, restart count and source/drop events during a separate bounded endurance pilot. No threshold claims from the short 0.4B bench.

Qualification of real reconnect, watchdog, endurance, staged install/rollback and eventual boot activation is separate 0.4C.2+. Source merge does not install or activate anything. Preserve frozen 0.4B refs.
