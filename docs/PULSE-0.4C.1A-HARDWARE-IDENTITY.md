# PULSE-0.4C.1A — Persistent Hardware Identity

**Source candidate, stacked on #15. No flash, enrollment, installation or activation.**
The stable 0.4B source remains frozen. Changes are limited to USB descriptor identity and local managed binding. Existing PULSE/1, IMU-1, SYS-1 wire frames, VID/PID, product/manufacturer, preferences layout and observation semantics are unchanged. The firmware reads the existing journal before USB startup rather than after the splash; there is no new flash sector or write for identity.

## Identity levels

| Layer | Source and meaning |
|---|---|
| Model / USB descriptors | Existing OpenRGD, RGD Pulse Pico W prototype, c0de:cafe (prototype VID/PID, not production allocation) |
| Hardware serial | RGD-CS- plus 16 lowercase hexadecimal digits from the 8-byte external flash UID |
| Local logical peripheral | Operator-selected peripheral_id (e.g. chronoscope-01); never derived from port, never stored in firmware |
| Robot scope | Explicit local robot_id; only paky-01 currently accepted because Console WS is hardcoded to it |
| Binding ref | usb:chronoscope: plus lowercase hardware serial; local candidate reference, not RIN/DID or credential |

RP2040 has no immutable MCU UID of this type. Read the external SPI flash with Embassy RP 0.3.1 blocking_unique_id after the JEDEC probe, on CORE0 before USB startup. Supported allowlist is EF4015/EF7015 (Winbond 64-bit UID). Require two equal successful reads and reject all uniform bytes; no random/machine-name/port fallback. Other flash chips (including 16-byte UID devices) require reviewed profiles. On failure USB retains the old serial-less prototype descriptor for bounded manual diagnostics, but managed mode refuses it. No real chip JEDEC/UID has yet been confirmed on this Chronoscope. The UID is persistent while the flash is unchanged, readable/spoofable, not cryptographic attestation. A replacement flash may change identity. Do not publish a real hardware UID in public fixtures.

References: Embassy RP v0.3.1 flash HAL, https://github.com/embassy-rs/embassy/blob/embassy-rp-v0.3.1/embassy-rp/src/flash.rs ; Winbond W25Q16JV datasheet, Read Unique ID (4Bh), Manufacturer and Device Identification (EF4015/EF7015 variants). The UID command is read-only.

## Binding and migration

The new managed command deliberately replaces the **unmerged** 0.4C.1 prototype-only argument with a private JSON binding file:

    pulse-bridge mux-identity-check <observed-exact-new-by-id>
    pulse-bridge mux-service-check "$HOME/.config/openrgd/pulse/chronoscope-binding.json"
    pulse-bridge mux-service "$HOME/.config/openrgd/pulse/chronoscope-binding.json"

Manual mux-live/mux-bench/serial-demo/system-live/imu-live retain the existing explicit port CLI. No automatic enrollment or fallback to the serial-less prototype in managed mode. The unit now uses the binding file path, not an embedded robot/device serial. Local JSON has a closed schema (contracts/pulse.chronoscope-binding.v0.1-candidate.schema.json), bounded to 4096 bytes; owned regular file mode 0600, no symlink, exact schema/version/robot/transport/UID, actuation_enabled=false. It is loaded once on explicit process start; binding changes require explicit stop/review/start. No claim of durable PERIPH revocation enforcement. A synthetic example (replace the serial with the actual observed device after explicit review; never use fixture identity for enrollment):

    {
      "schema_version": "pulse.chronoscope-binding.v0.1-candidate",
      "robot_id": "paky-01",
      "peripheral_id": "chronoscope-01",
      "transport": "usb_serial",
      "hardware_serial": "RGD-CS-0123456789abcdef",
      "actuation_enabled": false
    }

The expected Linux udev by-id is /dev/serial/by-id/usb-OpenRGD_RGD_Pulse_Pico_W_prototype_RGD-CS-<uid>-if00. This spelling must be confirmed physically (udev implementation is not firmware). The exact symlink must point to a ttyACM character device, with VID/PID, product/manufacturer and matching serial on its sysfs USB ancestor. Two matching devices with the same serial reject; two different serials can coexist, but the supervisor remains single-instance per user/host. A wrong UID, legacy serial-less unit, renamed symlink, unavailable/ambiguous device or failed handshake never selects a substitute. Resolve again after exclusive open and compare the actual device fd identity; check every reconnect. Descriptor matching is not authenticated proof or protection against a privileged/malicious local process. No new device access beyond existing CDC.

## PERIPH boundary

See docs/handoffs/PULSE-TO-PERIPH-HARDWARE-IDENTITY-01.md. Existing PERIPH contracts are NOT extended here. The private binding can later be reconciled with the real owner registry; a local check does not upgrade verification to operator_verified, grant acquisition or lifecycle permission, or imply stream readiness. Pulse does not start the IMU publisher.

## Physical acceptance and rollback (not run)

1. Confirm supported flash JEDEC through the existing read-only PREFS overlay (K3+K4 long hold), with motor power off. If unsupported/unknown, stop before flash and review a chip-specific UID profile. No guessed actual UID.
2. Compile exact candidate, run existing UF2 guard, record SHA-256. No flash yet. Reconcile existing rollback UF2 and take a new verified 8192-byte preferences backup before any separately authorized flash. Preserve 0x101FE000..0x10200000; no mass erase.
3. After explicit controlled flash, inspect udev by-id and sysfs serial; compare two cold boots and at least two USB ports (tty may change). Check operator visual colors and Italia/K4 retention. Record actual UID locally, not in public repository.
4. Run read-only mux-identity-check; create the private binding only after operator selection, then mux-service-check. Test wrong binding/legacy/duplicate and different UID fixtures; if a second physical unit exists, qualify separately. Do not install the user unit yet.
5. Run existing 20/100 ACK and bounded live K3/K4 plus source loss tests using the new exact by-id, not the old one. Verify old UID-independent 0.4B manual tool compatibility. If rollback needed, use separately reviewed 0.4B UF2 and matching legacy host source; do not enable the new managed unit against serial-less firmware.
6. 0.4C.1B remains required before unattended activation: preferences saves are suppressed with CDC DTR asserted; this identity change does not solve persistent-service flash scheduling.

Offline tests exercise deterministic encoding, supported chip list, invalid/mismatched UID, exact descriptor selection, distinct/duplicate serials, wrong robot, JSON schema fields and local file permissions. Actual device ID, udev naming, cold boot, USB relocation and future PERIPH registration remain physical/owner gates.

**Successor:** [0.4C.1B Permanent Preferences](PULSE-0.4C.1B-PERMANENT-PREFERENCES.md) adds explicit local save coordination without changing the persistent identity or the private binding. This 0.4C.1A document remains the historical rollback contract.
