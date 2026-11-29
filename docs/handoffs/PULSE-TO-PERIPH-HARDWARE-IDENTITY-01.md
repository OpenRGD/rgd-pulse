# HANDOFF — PULSE-0.4C.1A → PERIPH

**Candidate / coordination only.** Review source: OpenRGD/rgd-periph PR #3 head 584348bd70b51d2f305430f373445eecd05a8e51, descriptor schema blob 84ba411243c08ebbf06a0de22759d913d40ed6ec and host allowlist blob bdf69f984d08021bb5101e8f7f790bf1ba143aaa. PERIPH owns resource lifecycle/authorization; Pulse owns its local non-actuating display CDC consumer. No acquisition starts, service changes, authority issuance or registry publication.

Pulse proposes a persistent USB serial RGD-CS-<64-bit supported flash UID>; existing model VID/PID remains prototype-only. Distinguish local observed device match from device attestation, operator enrollment, robot identity and permission. No serial or binding_ref is a bearer credential, cryptographic identity, physical-source attestation or effect grant.

Mapping for review (not a registered descriptor):
- robot_id = paky-01 currently, because Console WS endpoint is fixed; later robot selection must be independently reviewed.
- peripheral_id = operator-assigned chronoscope-01 (example); category generic is a possible descriptor classification; transport usb_serial.
- binding_ref = usb:chronoscope:rgd-cs-<16 lowercase hex>; fits current descriptor pattern. Keep verification configured_unverified until the owning registry records real operator verification.
- hardware serial + VID/PID + exact sysfs match are local facts; no implicit global identity, admission, source verification or lifecycle authorization.
- local user unit openrgd-pulse-bridge.service, manual startup only. No stream/source/publisher acquisition is newly exposed; do not fabricate required sensor stream entries to force current sensor-oriented descriptor compliance.

**Incompatibility to reconcile:** existing host allowlist requires device_by_path under /dev/serial/by-path and has additionalProperties=false. A by-path lock binds the USB socket, not the peripheral. Do not inject by-id into that field or change the historical schema in Pulse. Request a separately reviewed typed binding selector (legacy by-path vs stable USB serial + VID/PID/interface), conflict/duplicate handling, explicit enrollment/rebind and versioned migration, using the current external authority/revocation model. Keep private device paths local. Existing contracts and PERIPH code untouched. No new control endpoint or broker; this is an interoperability request, not an approval. Pulse's private JSON is transitional local configuration, not the canonical owner registry or a grant.
