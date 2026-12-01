//! Session-local flash quiet windows. No I/O, remote setting or authority.
pub const DEVICE_GRANT_TIMEOUT_MS: u64 = 2_000;
pub const HOST_TIMEOUT_MS: u64 = 4_000;
pub const REQUEST_RETRY_MS: u64 = 5_000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Request {
    id: u32,
    since_ms: u64,
    granted: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DeviceAction {
    pub id: u32,
    pub commit: bool,
}

#[derive(Default)]
pub struct DeviceWindow {
    enabled: bool,
    faulted: bool,
    last_id: u32,
    request: Option<Request>,
    retry_at_ms: u64,
}

impl DeviceWindow {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Latch communication failure until a new CDC session.
    pub fn fault(&mut self) {
        self.enabled = false;
        self.faulted = true;
        self.request = None;
    }

    pub fn enable(&mut self) -> bool {
        if self.enabled || self.faulted {
            return false;
        }
        self.enabled = true;
        true
    }

    pub fn request(&mut self, now_ms: u64, locally_due: bool) -> Option<u32> {
        if !self.enabled || !locally_due || self.request.is_some() || now_ms < self.retry_at_ms {
            return None;
        }
        let id = self.last_id.checked_add(1)?;
        self.last_id = id;
        self.request = Some(Request {
            id,
            since_ms: now_ms,
            granted: false,
        });
        Some(id)
    }

    pub fn grant(&mut self, id: u32, now_ms: u64) -> bool {
        let Some(request) = self.request.as_mut() else {
            return false;
        };
        if !self.enabled
            || id != request.id
            || request.granted
            || now_ms < request.since_ms
            || now_ms - request.since_ms >= DEVICE_GRANT_TIMEOUT_MS
        {
            return false;
        }
        request.granted = true;
        true
    }

    /// Recheck local due policy after input handling. Consume a permit once.
    pub fn take_action(&mut self, now_ms: u64, locally_due: bool) -> Option<DeviceAction> {
        let request = self.request?;
        let elapsed = now_ms.checked_sub(request.since_ms);
        let fresh = elapsed.is_some_and(|age| age < DEVICE_GRANT_TIMEOUT_MS);
        if fresh && !request.granted && locally_due {
            return None;
        }
        self.request = None;
        self.retry_at_ms = now_ms.saturating_add(REQUEST_RETRY_MS);
        Some(DeviceAction {
            id: request.id,
            commit: self.enabled && fresh && request.granted && locally_due,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum HostPhase {
    Disabled,
    Negotiating(u64),
    Ready,
    Paused { id: u32, since_ms: u64 },
}

pub struct HostWindow {
    phase: HostPhase,
    last_id: u32,
}

impl HostWindow {
    pub fn new(coordinated: bool, now_ms: u64) -> Self {
        Self {
            phase: if coordinated {
                HostPhase::Negotiating(now_ms)
            } else {
                HostPhase::Disabled
            },
            last_id: 0,
        }
    }

    pub fn allows_telemetry(&self) -> bool {
        matches!(self.phase, HostPhase::Disabled | HostPhase::Ready)
    }

    pub fn waiting(&self) -> bool {
        !self.allows_telemetry()
    }

    pub fn timed_out(&self, now_ms: u64) -> bool {
        match self.phase {
            HostPhase::Negotiating(since_ms) | HostPhase::Paused { since_ms, .. } => now_ms
                .checked_sub(since_ms)
                .map_or(true, |age| age >= HOST_TIMEOUT_MS),
            _ => false,
        }
    }

    pub fn ready(&mut self, now_ms: u64) -> bool {
        if !matches!(self.phase, HostPhase::Negotiating(_)) || self.timed_out(now_ms) {
            return false;
        }
        self.phase = HostPhase::Ready;
        true
    }

    /// Enter PAUSED before sending a grant. No samples until matched Done.
    pub fn request(&mut self, id: u32, now_ms: u64) -> bool {
        if self.phase != HostPhase::Ready || id == 0 || id <= self.last_id {
            return false;
        }
        self.phase = HostPhase::Paused {
            id,
            since_ms: now_ms,
        };
        self.last_id = id;
        true
    }

    /// Host-observed quiet time, independent of the Pico's save duration.
    pub fn done(&mut self, id: u32, now_ms: u64) -> Option<u64> {
        let HostPhase::Paused {
            id: expected,
            since_ms,
        } = self.phase
        else {
            return None;
        };
        if id != expected || self.timed_out(now_ms) {
            return None;
        }
        let elapsed = now_ms.checked_sub(since_ms)?;
        self.phase = HostPhase::Ready;
        Some(elapsed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_clients_cannot_grant_active_saves() {
        let mut device = DeviceWindow::default();
        let host = HostWindow::new(false, 0);
        assert!(host.allows_telemetry());
        assert_eq!(device.request(3_000, true), None);
        assert!(!device.grant(1, 3_000));
        assert_eq!(device.take_action(3_000, true), None);
    }

    #[test]
    fn matched_window_pauses_both_streams_and_consumes_permit_once() {
        let mut device = DeviceWindow::default();
        let mut host = HostWindow::new(true, 0);
        assert!(!host.allows_telemetry());
        assert!(device.enable());
        assert!(host.ready(1));
        assert!(host.allows_telemetry());
        assert_eq!(device.request(2, false), None);
        let id = device.request(3_000, true).unwrap();
        assert_eq!(device.request(3_001, true), None);
        assert!(host.request(id, 3_001));
        assert!(!host.allows_telemetry());
        assert!(!device.grant(id + 1, 3_002));
        assert_eq!(host.done(id + 1, 3_002), None);
        assert!(device.grant(id, 3_002));
        assert!(!device.grant(id, 3_003));
        assert_eq!(
            device.take_action(3_003, true),
            Some(DeviceAction { id, commit: true })
        );
        assert_eq!(device.take_action(3_004, true), None);
        assert!(!host.allows_telemetry());
        assert_eq!(host.done(id, 3_403), Some(402));
        assert!(host.allows_telemetry());
        assert!(!host.request(id, 3_404));
        assert_eq!(device.request(8_002, true), None);
        assert_eq!(device.request(8_003, true), Some(id + 1));
    }

    #[test]
    fn expiry_and_local_choice_change_cancel_without_programming() {
        let mut device = DeviceWindow::default();
        device.enable();
        let id = device.request(10, true).unwrap();
        assert!(!device.grant(id, 10 + DEVICE_GRANT_TIMEOUT_MS));
        assert_eq!(
            device.take_action(10 + DEVICE_GRANT_TIMEOUT_MS, true),
            Some(DeviceAction { id, commit: false })
        );
        assert!(!device.grant(id, 2_011));
        let next = device.request(8_000, true).unwrap();
        assert!(device.grant(next, 8_001));
        assert_eq!(
            device.take_action(8_002, false),
            Some(DeviceAction {
                id: next,
                commit: false
            })
        );
        device.reset();
        assert_eq!(device.request(20_000, true), None);
        assert!(!device.grant(next, 20_001));
    }

    #[test]
    fn communication_fault_latches_until_new_session() {
        let mut device = DeviceWindow::default();
        assert!(device.enable());
        let id = device.request(3_000, true).unwrap();
        device.fault();
        assert!(!device.enable());
        assert!(!device.grant(id, 3_001));
        assert_eq!(device.request(20_000, true), None);
        device.reset();
        assert!(device.enable());
        assert_eq!(device.request(20_000, true), Some(1));
    }

    #[test]
    fn host_timeout_never_resumes_on_missing_or_late_completion() {
        let mut host = HostWindow::new(true, 0);
        assert!(host.timed_out(HOST_TIMEOUT_MS));
        assert!(!host.ready(HOST_TIMEOUT_MS));
        assert!(!host.allows_telemetry());
        let mut host = HostWindow::new(true, 0);
        assert!(host.ready(1));
        assert!(host.request(5, 2));
        assert!(!host.request(6, 3));
        assert_eq!(host.done(6, 3), None);
        assert!(host.timed_out(2 + HOST_TIMEOUT_MS));
        assert_eq!(host.done(5, 2 + HOST_TIMEOUT_MS), None);
        assert!(!host.allows_telemetry());
    }
}
