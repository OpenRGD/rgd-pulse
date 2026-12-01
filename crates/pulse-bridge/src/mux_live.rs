//! PULSE-0.4B: one USB CDC owner, on-demand K3 IMU or K4 Linux host.
//! The Pico selects its own visible page; host cannot navigate its UI.
//! No WIT/CH340 serial reader, CAN socket, motor command or actuation.
//! The IMU publisher is independent and is NEVER auto-started/stopped.
//! A single physical Pico CDC session is the only mutable transport handle.
//!
//! K3: subscribe to the existing Console read-only WS only while viewed;
//!       drop subscription when hidden, forward <=10Hz valid physical IMU.
//! K4: sample physical Linux /proc + loopback Console health at 1Hz while viewed.
//! K1/K2: no host sampler or IMU subscriber; only low-rate page hints.
//! CRC, PULSE/1 HELLO, IMU Probe/ACK and SYS Probe/ACK gates are unchanged.

use crate::{
    console_imu::{self, StreamGuard},
    imu_live, managed_bridge, mux_profile, system_host,
};
use pulse_protocol::{
    imu_wire::{self, Frame as ImuFrame},
    prefs_window::HostWindow,
    system_wire::{self, Frame as SystemFrame, PageHint, PrefsOutcome},
};
use pulse_ui::imu::Origin;
use std::{
    error::Error,
    io,
    time::{Duration, Instant},
};
use tungstenite::{Error as WsError, Message};

const PAGE_HINT_TTL: Duration = Duration::from_secs(5);
const IMU_MIN_TX_INTERVAL: Duration = Duration::from_millis(100);
const SYS_MIN_TX_INTERVAL: Duration = Duration::from_secs(1);
const WS_RECONNECT_INTERVAL: Duration = Duration::from_secs(3);
const PICO_READ_TIMEOUT: Duration = Duration::from_millis(50);
const K3_NO_FORWARD_WARNING: Duration = Duration::from_secs(4);
const MANAGED_PAGE_RECOVERY: Duration = Duration::from_secs(10);
const MANAGED_STATUS_INTERVAL: Duration = Duration::from_secs(5);
const MANAGED_LOG_INTERVAL: Duration = Duration::from_secs(60);
const PAGE_IMU: u8 = 2;
const PAGE_SYSTEM: u8 = 3;

#[derive(Default)]
struct PageLease {
    last_seq: Option<u32>,
    last_page: Option<u8>,
    last_received: Option<Instant>,
}

impl PageLease {
    /// Ignore replayed or malformed UI metadata; this is not authority
    /// over robot operations, but avoids incorrect bandwidth selection.
    fn observe(&mut self, hint: PageHint, now: Instant) -> bool {
        if hint.sequence == 0 || hint.page > PAGE_SYSTEM {
            return false;
        }
        if let Some(last) = self.last_seq {
            let diff = hint.sequence.wrapping_sub(last);
            if diff == 0 || diff >= 0x8000_0000 {
                return false;
            }
        }
        self.last_seq = Some(hint.sequence);
        self.last_page = Some(hint.page);
        self.last_received = Some(now);
        true
    }

    fn current(&self, now: Instant) -> Option<u8> {
        let (Some(page), Some(received)) = (self.last_page, self.last_received) else {
            return None;
        };
        if now
            .checked_duration_since(received)
            .map(|delta| delta <= PAGE_HINT_TTL)
            .unwrap_or(false)
        {
            Some(page)
        } else {
            None
        }
    }
}

/// Counts each K3 visit independently, so a healthy USB/WebSocket
/// handshake cannot be reported as successful physical IMU forwarding.
#[derive(Default)]
struct K3Evidence {
    entered: Option<Instant>,
    forwarded_at_entry: u32,
    warned: bool,
    visits: u32,
    empty_visits: u32,
}

impl K3Evidence {
    fn transition(&mut self, before: Option<u8>, after: Option<u8>, now: Instant, sent: u32) {
        if imu_needed(before) && !imu_needed(after) {
            if sent == self.forwarded_at_entry {
                self.empty_visits = self.empty_visits.saturating_add(1);
            }
            self.entered = None;
        }
        if !imu_needed(before) && imu_needed(after) {
            self.visits = self.visits.saturating_add(1);
            self.entered = Some(now);
            self.forwarded_at_entry = sent;
            self.warned = false;
        }
    }

    fn warn_if_no_forward(&mut self, now: Instant, sent: u32) -> bool {
        if self.warned || sent != self.forwarded_at_entry {
            return false;
        }
        let should_warn = self
            .entered
            .and_then(|since| now.checked_duration_since(since))
            .map(|elapsed| elapsed >= K3_NO_FORWARD_WARNING)
            .unwrap_or(false);
        if should_warn {
            self.warned = true;
        }
        should_warn
    }

    fn finish(&mut self, sent: u32) {
        if self.entered.is_some() {
            if sent == self.forwarded_at_entry {
                self.empty_visits = self.empty_visits.saturating_add(1);
            }
            self.entered = None;
        }
    }
}

fn page_recovery_due(page: &PageLease, started: Instant, now: Instant) -> bool {
    now.saturating_duration_since(page.last_received.unwrap_or(started)) >= MANAGED_PAGE_RECOVERY
}

fn imu_needed(page: Option<u8>) -> bool {
    page == Some(PAGE_IMU)
}

fn system_needed(page: Option<u8>) -> bool {
    page == Some(PAGE_SYSTEM)
}

fn due(last: Option<Instant>, interval: Duration, now: Instant) -> bool {
    last.and_then(|t| now.checked_duration_since(t))
        .map(|elapsed| elapsed >= interval)
        .unwrap_or(true)
}

/// Dedicated prototype port identity, never WIT CH340 or another ttyACM.
pub(crate) fn valid_pico_path(path: &str) -> bool {
    const PREFIX: &str = "/dev/serial/by-id/usb-OpenRGD_RGD_Pulse_Pico_W_";
    const SUFFIX: &str = "-if00";
    if !path.starts_with(PREFIX) || !path.ends_with(SUFFIX) {
        return false;
    }
    let mid = &path[PREFIX.len()..path.len() - SUFFIX.len()];
    !mid.is_empty()
        && mid
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// One subscription *only* while K3 is visible. A stale/missing WS cannot
/// prevent K4 from working, and no automatic publisher lifecycle is implied.
pub fn run(serial_by_id: &str, seconds: u64, profiling: bool) -> Result<(), Box<dyn Error>> {
    if !(1..=600).contains(&seconds) {
        return Err("duration must be 1..600 seconds".into());
    }
    if !valid_pico_path(serial_by_id) {
        return Err("explicit Pico CDC by-id required, never a WIT/CH340 or guessed tty".into());
    }
    // Check host provenance BEFORE opening the Pico. This rejects known
    // containers and fails cleanly on missing/malformed physical Linux data.
    let _ = system_host::host_snapshot(1)?;
    let mut port = serialport::new(serial_by_id, 115_200)
        .timeout(PICO_READ_TIMEOUT)
        .open()?;
    run_session(&mut *port, Some(seconds), profiling, false)
}

/// A session owns no device-discovery or service lifecycle policy.
/// None is reserved for the explicit managed supervisor; manual CLI
/// durations remain 1..600 seconds. The caller always owns port cleanup.
pub(crate) fn run_session(
    port: &mut dyn serialport::SerialPort,
    seconds: Option<u64>,
    profiling: bool,
    coordinated: bool,
) -> Result<(), Box<dyn Error>> {
    let managed = seconds.is_none();
    if coordinated && managed_bridge::stopping() {
        return Ok(());
    }
    imu_live::expect_pico_hello(port)?;
    println!("PULSE/1 HELLO OK");
    if coordinated && managed_bridge::stopping() {
        return Ok(());
    }
    imu_live::require_imu_capability(port)?;
    println!("PULSE/IMU-1 PROBE/ACK OK");
    if coordinated && managed_bridge::stopping() {
        return Ok(());
    }
    system_host::require_sys_capability(port)?;
    println!("PULSE/SYS-1 PROBE/ACK OK");

    // Host asks for page *observation*, not UI control. The Pico only
    // sends this if it accepted a SYS probe in the same USB CDC session.
    if coordinated && managed_bridge::stopping() {
        return Ok(());
    }
    port.write_all(&system_wire::encode(SystemFrame::SubscribePage))?;
    println!("PULSE/SYS-1 page subscription requested (Pico decides current K page)");
    println!("Adaptive policy: K3 IMU only when viewed, K4 Linux at 1Hz when viewed");
    println!("Publisher is independently managed; NO CH340/CAN/motor access");

    let mut page_decoder = system_wire::Decoder::new();
    let mut page = PageLease::default();
    let mut reader = [0u8; 64];
    let mut ws = None;
    let mut ws_retry_after = Instant::now();
    let mut source_guard = StreamGuard::default();
    let mut last_imu_tx: Option<Instant> = None;
    let mut last_sys_tx: Option<Instant> = None;
    let mut previous_page: Option<u8> = None;
    let mut imu_sent = 0u32;
    let mut sys_sent = 0u32;
    let mut imu_rejected = 0u32;
    let mut ws_imu_received = 0u32;
    let mut ws_connect_failures = 0u32;
    let mut ws_connect_attempts = 0u32;
    let mut ws_disconnects = 0u32;
    let mut profile = mux_profile::Profile::new(profiling);
    let mut k3 = K3Evidence::default();
    let started = Instant::now();
    let deadline = seconds.map(|n| started + Duration::from_secs(n));
    let mut prefs = HostWindow::new(coordinated, 0);
    let mut prefs_saved = 0u32;
    let mut prefs_cancelled = 0u32;
    let mut prefs_failed = 0u32;
    let mut max_quiet_ms = 0u64;
    if coordinated {
        port.write_all(&system_wire::encode(SystemFrame::PrefsEnable))?;
    }
    let mut last_status = None;
    let mut last_log = started;
    if managed {
        managed_bridge::report("USB negotiated; waiting for page hint")?;
    }

    while deadline.map(|end| Instant::now() < end).unwrap_or(true) || prefs.waiting() {
        if coordinated && managed_bridge::stopping() {
            break;
        }
        if prefs.timed_out(started.elapsed().as_millis() as u64) {
            return Err(
                "PULSE PREFS TIMEOUT: close CDC; never resume without matched completion".into(),
            );
        }
        // Only one thread reads/writes Pico CDC; no race with standalone
        // imu-live/system-live. 50ms bounded serial read avoids busy spinning.
        match port.read(&mut reader) {
            Ok(len) => {
                for byte in reader[..len].iter().copied() {
                    if let Some(Ok(frame)) = page_decoder.push(byte) {
                        let elapsed = started.elapsed().as_millis() as u64;
                        match frame {
                            SystemFrame::PageHint(hint) => {
                                if page.observe(hint, Instant::now())
                                    && previous_page != Some(hint.page)
                                {
                                    println!("PICO VIEW = K{}", hint.page + 1);
                                }
                            }
                            SystemFrame::PrefsReady if coordinated => {
                                if !prefs.ready(elapsed) {
                                    return Err("unexpected PULSE PREFS READY".into());
                                }
                                println!("PULSE PREFS READY: local saves only");
                            }
                            SystemFrame::PrefsRequest(id) if coordinated => {
                                if managed_bridge::stopping() {
                                    break;
                                }
                                if !prefs.request(id, elapsed) {
                                    return Err("unexpected PULSE PREFS REQUEST".into());
                                }
                                // Enter pause before sending grant. This same
                                // CDC owner is the only sender. Ordered USB
                                // delivery places earlier samples before grant.
                                port.write_all(&system_wire::encode(SystemFrame::PrefsGrant(id)))?;
                                println!("PULSE PREFS PAUSE id={id}");
                            }
                            SystemFrame::PrefsDone(done) if coordinated => {
                                let Some(quiet_ms) = prefs.done(done.request_id, elapsed) else {
                                    return Err("unexpected or late PULSE PREFS DONE".into());
                                };
                                max_quiet_ms = max_quiet_ms.max(quiet_ms);
                                match done.outcome {
                                    PrefsOutcome::Saved => {
                                        prefs_saved = prefs_saved.saturating_add(1)
                                    }
                                    PrefsOutcome::Cancelled => {
                                        prefs_cancelled = prefs_cancelled.saturating_add(1)
                                    }
                                    PrefsOutcome::Failed => {
                                        prefs_failed = prefs_failed.saturating_add(1)
                                    }
                                }
                                last_imu_tx = None;
                                last_sys_tx = None;
                                println!(
                                    "PULSE PREFS DONE id={} outcome={:?} journal_seq={} save_ms={} quiet_ms={}",
                                    done.request_id, done.outcome, done.sequence, done.elapsed_ms, quiet_ms
                                );
                            }
                            _ => {}
                        }
                    }
                }
            }
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                ) => {}
            Err(error) => return Err(Box::new(error)),
        }

        let now = Instant::now();
        if coordinated && managed_bridge::stopping() {
            break;
        }
        if prefs.timed_out(started.elapsed().as_millis() as u64) {
            return Err(
                "PULSE PREFS TIMEOUT: close CDC; never resume without matched completion".into(),
            );
        }
        if !prefs.waiting() && deadline.is_some_and(|end| now >= end) {
            break;
        }
        let active = page.current(now);
        if managed {
            if managed_bridge::stopping() {
                break;
            }
            // Stop both streams after the existing 5s page lease. If the
            // Pico never recovers its hints, recycle the CDC session after
            // 10s and renegotiate from scratch; never navigate the UI.
            if page_recovery_due(&page, started, now) {
                return Err("Pico page heartbeat missing; reopen CDC".into());
            }
            if active != previous_page || due(last_status, MANAGED_STATUS_INTERVAL, now) {
                let view = if prefs.waiting() {
                    "preferences quiet window / negotiation"
                } else {
                    match active {
                        Some(0) => "K1 idle",
                        Some(1) => "K2 idle",
                        Some(PAGE_IMU) if ws.is_some() => {
                            if last_imu_tx.is_some_and(|t| {
                                now.saturating_duration_since(t) <= Duration::from_millis(800)
                            }) {
                                "K3 WS connected; recent IMU forward"
                            } else {
                                "K3 WS connected; no recent IMU forward"
                            }
                        }
                        Some(PAGE_IMU) => "K3 waiting for Console WS",
                        Some(PAGE_SYSTEM) => "K4 host sampling",
                        _ => "no valid page lease",
                    }
                };
                managed_bridge::report(&format!(
                    "USB session: {view}; IMU forwarded={imu_sent}; SYS forwarded={sys_sent}"
                ))?;
                last_status = Some(now);
            }
            if now.duration_since(last_log) >= MANAGED_LOG_INTERVAL {
                println!(
                    "PULSE SERVICE HEARTBEAT: IMU={imu_sent} SYS={sys_sent} rejected={imu_rejected} WS_failures={ws_connect_failures} WS_disconnects={ws_disconnects}"
                );
                last_log = now;
            }
        }
        if active != previous_page {
            profile.transition(
                active,
                mux_profile::Counters {
                    imu: imu_sent,
                    system: sys_sent,
                    received: ws_imu_received,
                    connects: ws_connect_attempts,
                    rejected: imu_rejected,
                },
            );
            k3.transition(previous_page, active, now, imu_sent);
            // On each visible page transition give the new source a quick
            // refresh, rather than waiting for the old page's send interval.
            last_imu_tx = None;
            last_sys_tx = None;
            if imu_needed(previous_page) && !imu_needed(active) {
                ws = None; // drop local WS subscription: no unnecessary read
            }
            if !imu_needed(previous_page) && imu_needed(active) {
                // Re-entering K3 is an explicit fresh attempt; do not carry
                // a prior, unrelated WebSocket reconnection backoff.
                ws_retry_after = now;
            }
            previous_page = active;
        }

        // No telemetry writes or WS reads while a preference window is
        // outstanding. A short backlog is still subject to the existing
        // host receipt-age and sequence checks after completion. No source
        // restamp, new subscriber, publisher stop or synthetic sample.
        if !prefs.allows_telemetry() {
            continue;
        }

        if system_needed(active) && due(last_sys_tx, SYS_MIN_TX_INTERVAL, now) {
            let seq = sys_sent.checked_add(1).ok_or("SYS sequence overflow")?;
            let observation = system_host::host_snapshot(seq)?;
            if coordinated && managed_bridge::stopping() {
                break;
            }
            port.write_all(&system_wire::encode(SystemFrame::Snapshot(observation)))?;
            sys_sent = seq;
            last_sys_tx = Some(Instant::now());
            if !managed && (sys_sent <= 3 || sys_sent % 10 == 0) {
                println!(
                    "K4 HOST #{} uptime={}s RAM={}% Console /healthz={}",
                    sys_sent,
                    observation.host_uptime_s,
                    observation.ram_used_percent,
                    if observation.console_health_ok {
                        "OK"
                    } else {
                        "N/A"
                    },
                );
            }
        }

        // K1/K2/K4 never open or poll the Console IMU WS. IMU publisher
        // remains untouched and can still serve other Console subscribers.
        if !imu_needed(active) {
            ws = None;
            continue;
        }

        if ws.is_none() && now >= ws_retry_after {
            ws_connect_attempts = ws_connect_attempts.saturating_add(1);
            match imu_live::connect_console() {
                Ok(socket) => {
                    println!(
                        "Console read-only WS connected (K3 visible; awaiting physical samples)"
                    );
                    ws = Some(socket);
                    source_guard.reset();
                }
                Err(_) => {
                    // No secrets, arbitrary endpoints or verbose network
                    // error bodies; K3 goes STALE/NO SOURCE as designed.
                    ws_connect_failures = ws_connect_failures.saturating_add(1);
                    if ws_connect_failures <= 2 {
                        eprintln!(
                            "K3 Console WS unavailable; retrying locally (publisher untouched)"
                        );
                    }
                    ws_retry_after = Instant::now() + WS_RECONNECT_INTERVAL;
                }
            }
        }

        if coordinated && managed_bridge::stopping() {
            break;
        }
        let mut lost_ws = false;
        if let Some(socket) = ws.as_mut() {
            match socket.read() {
                Ok(Message::Text(json)) => {
                    // Parse and quantize only when K3 is actually visible.
                    let host_now_ns = imu_live::host_monotonic_ns()?;
                    match console_imu::parse_stream_frame(
                        &json,
                        host_now_ns,
                        Origin::ConsoleReadOnlyObservation,
                    ) {
                        Ok(Some((sample, source_ns))) => {
                            ws_imu_received = ws_imu_received.saturating_add(1);
                            if let Err(reason) = source_guard.accept(sample, source_ns, host_now_ns)
                            {
                                imu_rejected = imu_rejected.saturating_add(1);
                                if imu_rejected <= 3 {
                                    eprintln!("K3 observation rejected by guard: {reason:?}");
                                }
                                continue;
                            }
                            if !due(last_imu_tx, IMU_MIN_TX_INTERVAL, Instant::now()) {
                                continue;
                            }
                            match console_imu::to_wire(sample) {
                                Ok(wire) => {
                                    if coordinated && managed_bridge::stopping() {
                                        break;
                                    }
                                    port.write_all(&imu_wire::encode(ImuFrame::SensorSample(
                                        wire,
                                    )))?;
                                    imu_sent = imu_sent.saturating_add(1);
                                    last_imu_tx = Some(Instant::now());
                                    if !managed && (imu_sent <= 3 || imu_sent % 10 == 0) {
                                        println!(
                                            "K3 IMU #{} seq={} age={}ms RAW / YAW_UNCAL",
                                            imu_sent,
                                            sample.source_sequence,
                                            sample.host_age_at_forward_ms.unwrap_or(u32::MAX),
                                        );
                                    }
                                }
                                Err(_) => {
                                    imu_rejected = imu_rejected.saturating_add(1);
                                }
                            }
                        }
                        Ok(None) => {} // heartbeat, telemetry, non-IMU event
                        Err(reason) => {
                            imu_rejected = imu_rejected.saturating_add(1);
                            if imu_rejected <= 3 {
                                eprintln!("K3 Console observation rejected: {reason:?}");
                            }
                        }
                    }
                }
                Ok(Message::Ping(data)) => {
                    if socket.send(Message::Pong(data)).is_err() {
                        lost_ws = true;
                    }
                }
                Ok(Message::Close(_)) => lost_ws = true,
                Ok(_) => {}
                Err(WsError::Io(ref e))
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) => {}
                Err(_) => lost_ws = true,
            }
        }
        if lost_ws {
            ws_disconnects = ws_disconnects.saturating_add(1);
            if ws_disconnects <= 3 {
                eprintln!("K3 Console WS lost; reconnect scheduled (Pico retained)");
            }
            ws = None;
            ws_retry_after = Instant::now() + WS_RECONNECT_INTERVAL;
        }
        if k3.warn_if_no_forward(Instant::now(), imu_sent) {
            eprintln!(
                "K3 NO VERIFIED IMU SAMPLES after 4s: WS connection is not sensor evidence; check sole publisher and Console GET /api/v1/robots/paky-01/imu"
            );
        }
    }

    profile.transition(
        None,
        mux_profile::Counters {
            imu: imu_sent,
            system: sys_sent,
            received: ws_imu_received,
            connects: ws_connect_attempts,
            rejected: imu_rejected,
        },
    );
    k3.finish(imu_sent);
    // Closing DTR drops both Pico live sessions; no stale live data remain.
    println!(
        "PULSE MUX SUMMARY: IMU forwarded={} SYS forwarded={} rejected={} K3_visits={} K3_empty={} WS_imu_received={} WS_connect_failures={} WS_disconnects={} (source-only)",
        imu_sent, sys_sent, imu_rejected, k3.visits, k3.empty_visits,
        ws_imu_received, ws_connect_failures, ws_disconnects,
    );
    println!("No robot safety, CAN or motor state inferred.");
    if coordinated {
        println!(
            "PULSE PREFS SUMMARY: saved={} cancelled={} failed={} outstanding={} max_quiet_ms={}",
            prefs_saved,
            prefs_cancelled,
            prefs_failed,
            prefs.waiting(),
            max_quiet_ms,
        );
        if prefs_failed > 0 && !managed {
            return Err("preference commit failure reported by Pico".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn managed_page_recovery_is_independent_of_data_source() {
        let start = Instant::now();
        let mut lease = PageLease::default();
        assert!(!page_recovery_due(
            &lease,
            start,
            start + Duration::from_secs(9)
        ));
        assert!(page_recovery_due(
            &lease,
            start,
            start + Duration::from_secs(10)
        ));
        assert!(lease.observe(
            PageHint {
                sequence: 1,
                page: 0
            },
            start + Duration::from_secs(9)
        ));
        assert!(!page_recovery_due(
            &lease,
            start,
            start + Duration::from_secs(15)
        ));
        assert_eq!(lease.current(start + Duration::from_secs(15)), None);
        assert!(page_recovery_due(
            &lease,
            start,
            start + Duration::from_secs(19)
        ));
    }

    #[test]
    fn no_imu_forwarding_has_separate_k3_evidence_and_warns_only_once() {
        let t0 = Instant::now();
        let mut evidence = K3Evidence::default();
        evidence.transition(Some(3), Some(PAGE_IMU), t0, 0);
        assert_eq!(evidence.visits, 1);
        assert!(!evidence.warn_if_no_forward(t0 + Duration::from_millis(3_999), 0));
        assert!(evidence.warn_if_no_forward(t0 + Duration::from_secs(4), 0));
        assert!(!evidence.warn_if_no_forward(t0 + Duration::from_secs(5), 0));
        evidence.transition(Some(PAGE_IMU), Some(0), t0 + Duration::from_secs(6), 0);
        assert_eq!(evidence.empty_visits, 1);
    }

    #[test]
    fn genuine_k3_forwarding_does_not_claim_an_empty_visit() {
        let t0 = Instant::now();
        let mut evidence = K3Evidence::default();
        evidence.transition(Some(1), Some(PAGE_IMU), t0, 7);
        assert!(!evidence.warn_if_no_forward(t0 + Duration::from_secs(5), 8));
        evidence.transition(
            Some(PAGE_IMU),
            Some(PAGE_SYSTEM),
            t0 + Duration::from_secs(6),
            8,
        );
        assert_eq!((evidence.visits, evidence.empty_visits), (1, 0));
        evidence.transition(
            Some(PAGE_SYSTEM),
            Some(PAGE_IMU),
            t0 + Duration::from_secs(7),
            8,
        );
        evidence.finish(8);
        assert_eq!((evidence.visits, evidence.empty_visits), (2, 1));
    }

    #[test]
    fn page_hints_are_required_and_expire_without_new_pico_observation() {
        let t0 = Instant::now();
        let mut page = PageLease::default();
        assert_eq!(page.current(t0), None);
        assert!(page.observe(
            PageHint {
                sequence: 1,
                page: PAGE_IMU
            },
            t0
        ));
        assert_eq!(page.current(t0), Some(PAGE_IMU));
        assert_eq!(page.current(t0 + PAGE_HINT_TTL), Some(PAGE_IMU));
        assert_eq!(
            page.current(t0 + PAGE_HINT_TTL + Duration::from_millis(1)),
            None
        );
    }

    #[test]
    fn inactive_or_expired_pages_produce_no_host_or_imu_work() {
        for page in [None, Some(0), Some(1)] {
            assert!(!imu_needed(page));
            assert!(!system_needed(page));
        }
        assert!(imu_needed(Some(PAGE_IMU)));
        assert!(!system_needed(Some(PAGE_IMU)));
        assert!(!imu_needed(Some(PAGE_SYSTEM)));
        assert!(system_needed(Some(PAGE_SYSTEM)));
    }

    #[test]
    fn page_switch_only_changes_forwarding_policy() {
        let t0 = Instant::now();
        let mut page = PageLease::default();
        page.observe(
            PageHint {
                sequence: 10,
                page: PAGE_IMU,
            },
            t0,
        );
        assert_eq!(page.current(t0), Some(PAGE_IMU));
        page.observe(
            PageHint {
                sequence: 11,
                page: PAGE_SYSTEM,
            },
            t0 + Duration::from_millis(10),
        );
        assert_eq!(
            page.current(t0 + Duration::from_millis(10)),
            Some(PAGE_SYSTEM)
        );
        page.observe(
            PageHint {
                sequence: 12,
                page: 0,
            },
            t0 + Duration::from_millis(20),
        );
        assert_eq!(page.current(t0 + Duration::from_millis(20)), Some(0));
    }

    #[test]
    fn rejects_replayed_hint_wrong_page_or_zero_sequence() {
        let mut page = PageLease::default();
        let t0 = Instant::now();
        assert!(page.observe(
            PageHint {
                sequence: 5,
                page: 3
            },
            t0
        ));
        for bad in [
            PageHint {
                sequence: 5,
                page: 2,
            },
            PageHint {
                sequence: 4,
                page: 2,
            },
            PageHint {
                sequence: 0,
                page: 3,
            },
            PageHint {
                sequence: 6,
                page: 4,
            },
        ] {
            assert!(!page.observe(bad, t0));
        }
        assert_eq!(page.current(t0), Some(3));
    }

    #[test]
    fn page_seq_wrap_and_independent_rates() {
        let mut page = PageLease::default();
        let t0 = Instant::now();
        assert!(page.observe(
            PageHint {
                sequence: u32::MAX,
                page: 2
            },
            t0
        ));
        assert!(page.observe(
            PageHint {
                sequence: 1,
                page: 3
            },
            t0
        ));
        assert!(!due(
            Some(t0),
            SYS_MIN_TX_INTERVAL,
            t0 + Duration::from_millis(999)
        ));
        assert!(due(
            Some(t0),
            SYS_MIN_TX_INTERVAL,
            t0 + Duration::from_secs(1)
        ));
        assert!(due(
            Some(t0),
            IMU_MIN_TX_INTERVAL,
            t0 + Duration::from_millis(100)
        ));
    }

    #[test]
    fn pico_port_identity_never_matches_ch340_or_nested_paths() {
        assert!(valid_pico_path(
            "/dev/serial/by-id/usb-OpenRGD_RGD_Pulse_Pico_W_prototype-if00"
        ));
        for wrong in [
            "/dev/ttyACM0",
            "/dev/serial/by-path/pci-0000:00:14.0-usb-0:2.4:1.0-port0",
            "/dev/serial/by-id/usb-OpenRGD_RGD_Pulse_Pico_W_../../ttyUSB0-if00",
            "/dev/serial/by-id/usb-Other_JY901-if00",
        ] {
            assert!(!valid_pico_path(wrong));
        }
    }
}
