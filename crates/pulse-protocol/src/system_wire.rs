//! PULSE/SYS-1: independent, observation-only host health channel.
//! Magic "SY" prevents confusion with PULSE/1 "RP" and PULSE/IMU-1 "IM".
//! Fixed 18-byte, CRC16-CCITT-FALSE LE frame; never a motor/CAN command.
//!
//! 0..2 magic SY; 2 version=1; 3 kind (1 Probe / 2 ProbeAck /
//! 3 Sample / 4 SubscribePage / 5 PageHint / 6 PrefsEnable / 7 PrefsReady /
//! 8 PrefsRequest / 9 PrefsGrant / 10 PrefsDone)
//! 4 flags (Sample: 0x01 Linux host measurement; PageHint: 0x02);
//! 5 reserved=0; PageHint: seq LE at 6..10, K-page 0..3 at byte 10,
//! remaining 11..15 zero. SubscribePage is all-zero payload.
//! 6..10 sequence u32 LE; 10..14 Linux host uptime seconds u32 LE
//! 14 physical host RAM used percent (0..100, MemTotal-MemAvailable)
//! 15 Console API health: 0 unavailable/unverified, 1 validated /healthz
//! 16..18 CRC16-CCITT-FALSE LE over first 16 bytes.
//! Optional preferences coordination: Enable/Ready all zero; Request/Grant
//! flag 0x04, nonzero id at 6..10, remaining zero. Done flags 0x10 saved,
//! 0x11 cancelled, 0x12 failed; id at 6..10, journal sequence at 10..14,
//! measured save ms u16 at 14..16. No host choice or flash command.
//! Console health NEVER means the robot, CAN, motors or power are ready.

use crate::crc16_ccitt_false;

pub const FRAME_LEN: usize = 18;
pub const VERSION: u8 = 1;
const MAGIC: [u8; 2] = *b"SY";
const FLAG_OBSERVED_LINUX_HOST: u8 = 0x01;
const FLAG_UI_PAGE: u8 = 0x02;
const FLAG_PREFS_WINDOW: u8 = 0x04;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Snapshot {
    pub sequence: u32,
    pub host_uptime_s: u32,
    pub ram_used_percent: u8,
    pub console_health_ok: bool,
}

/// Local Pico UI page announcement. No sensitive or robot-control data.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PageHint {
    pub sequence: u32,
    /// 0 SOMATIC; 1 CHRONONS; 2 IMU; 3 SYSTEM.
    pub page: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PrefsOutcome {
    Saved,
    Cancelled,
    Failed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PrefsCompletion {
    pub request_id: u32,
    pub outcome: PrefsOutcome,
    pub sequence: u32,
    pub elapsed_ms: u16,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Frame {
    Probe,
    ProbeAck,
    Snapshot(Snapshot),
    /// Host asks Pico for current-page reports, never a navigation command.
    SubscribePage,
    /// Pico reports local current page to avoid forwarding invisible telemetry.
    PageHint(PageHint),
    PrefsEnable,
    PrefsReady,
    /// Device requests one locally due journal commit.
    PrefsRequest(u32),
    /// Host confirms telemetry pause, never sets preferences.
    PrefsGrant(u32),
    PrefsDone(PrefsCompletion),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Length,
    Magic,
    Version,
    Kind,
    Flags,
    Reserved,
    Checksum,
    InvalidSample,
}

pub fn encode(frame: Frame) -> [u8; FRAME_LEN] {
    let mut out = [0u8; FRAME_LEN];
    out[0..2].copy_from_slice(&MAGIC);
    out[2] = VERSION;
    match frame {
        Frame::Probe => out[3] = 1,
        Frame::ProbeAck => out[3] = 2,
        Frame::SubscribePage => out[3] = 4,
        Frame::PrefsEnable => out[3] = 6,
        Frame::PrefsReady => out[3] = 7,
        Frame::PrefsRequest(id) | Frame::PrefsGrant(id) => {
            out[3] = if matches!(frame, Frame::PrefsRequest(_)) {
                8
            } else {
                9
            };
            out[4] = FLAG_PREFS_WINDOW;
            out[6..10].copy_from_slice(&id.to_le_bytes());
        }
        Frame::PrefsDone(done) => {
            out[3] = 10;
            out[4] = match done.outcome {
                PrefsOutcome::Saved => 0x10,
                PrefsOutcome::Cancelled => 0x11,
                PrefsOutcome::Failed => 0x12,
            };
            out[6..10].copy_from_slice(&done.request_id.to_le_bytes());
            out[10..14].copy_from_slice(&done.sequence.to_le_bytes());
            out[14..16].copy_from_slice(&done.elapsed_ms.to_le_bytes());
        }
        Frame::PageHint(hint) => {
            out[3] = 5;
            out[4] = FLAG_UI_PAGE;
            out[6..10].copy_from_slice(&hint.sequence.to_le_bytes());
            out[10] = hint.page;
        }
        Frame::Snapshot(sample) => {
            out[3] = 3;
            out[4] = FLAG_OBSERVED_LINUX_HOST;
            out[6..10].copy_from_slice(&sample.sequence.to_le_bytes());
            out[10..14].copy_from_slice(&sample.host_uptime_s.to_le_bytes());
            out[14] = sample.ram_used_percent;
            out[15] = u8::from(sample.console_health_ok);
        }
    };
    let crc = crc16_ccitt_false(&out[..16]);
    out[16..18].copy_from_slice(&crc.to_le_bytes());
    out
}

pub fn decode(raw: &[u8]) -> Result<Frame, Error> {
    if raw.len() != FRAME_LEN {
        return Err(Error::Length);
    }
    if raw[..2] != MAGIC {
        return Err(Error::Magic);
    }
    if raw[2] != VERSION {
        return Err(Error::Version);
    }
    if raw[5] != 0 {
        return Err(Error::Reserved);
    }
    if u16::from_le_bytes([raw[16], raw[17]]) != crc16_ccitt_false(&raw[..16]) {
        return Err(Error::Checksum);
    }
    match raw[3] {
        1 | 2 | 4 | 6 | 7 => {
            if raw[4..16].iter().any(|b| *b != 0) {
                return Err(Error::Flags);
            }
            Ok(match raw[3] {
                1 => Frame::Probe,
                2 => Frame::ProbeAck,
                4 => Frame::SubscribePage,
                6 => Frame::PrefsEnable,
                _ => Frame::PrefsReady,
            })
        }
        8 | 9 => {
            if raw[4] != FLAG_PREFS_WINDOW || raw[10..16].iter().any(|b| *b != 0) {
                return Err(Error::Flags);
            }
            let id = u32::from_le_bytes([raw[6], raw[7], raw[8], raw[9]]);
            if id == 0 {
                return Err(Error::InvalidSample);
            }
            Ok(if raw[3] == 8 {
                Frame::PrefsRequest(id)
            } else {
                Frame::PrefsGrant(id)
            })
        }
        10 => {
            let outcome = match raw[4] {
                0x10 => PrefsOutcome::Saved,
                0x11 => PrefsOutcome::Cancelled,
                0x12 => PrefsOutcome::Failed,
                _ => return Err(Error::Flags),
            };
            let request_id = u32::from_le_bytes([raw[6], raw[7], raw[8], raw[9]]);
            let elapsed_ms = u16::from_le_bytes([raw[14], raw[15]]);
            if request_id == 0 || (outcome == PrefsOutcome::Cancelled && elapsed_ms != 0) {
                return Err(Error::InvalidSample);
            }
            Ok(Frame::PrefsDone(PrefsCompletion {
                request_id,
                outcome,
                sequence: u32::from_le_bytes([raw[10], raw[11], raw[12], raw[13]]),
                elapsed_ms,
            }))
        }
        5 => {
            if raw[4] != FLAG_UI_PAGE || raw[11..16].iter().any(|b| *b != 0) {
                return Err(Error::Flags);
            }
            let seq = u32::from_le_bytes([raw[6], raw[7], raw[8], raw[9]]);
            if seq == 0 || raw[10] > 3 {
                return Err(Error::InvalidSample);
            }
            Ok(Frame::PageHint(PageHint {
                sequence: seq,
                page: raw[10],
            }))
        }
        3 => {
            if raw[4] != FLAG_OBSERVED_LINUX_HOST {
                return Err(Error::Flags);
            }
            let seq = u32::from_le_bytes([raw[6], raw[7], raw[8], raw[9]]);
            if seq == 0 || raw[14] > 100 || raw[15] > 1 {
                return Err(Error::InvalidSample);
            }
            Ok(Frame::Snapshot(Snapshot {
                sequence: seq,
                host_uptime_s: u32::from_le_bytes([raw[10], raw[11], raw[12], raw[13]]),
                ram_used_percent: raw[14],
                console_health_ok: raw[15] == 1,
            }))
        }
        _ => Err(Error::Kind),
    }
}

/// Streaming decoder handles fragmented packets, corruption and mixed
/// PULSE/1 + PULSE/IMU-1 frames. The decoder is allocation-free.
pub struct Decoder {
    buffer: [u8; FRAME_LEN],
    len: usize,
}

impl Default for Decoder {
    fn default() -> Self {
        Self::new()
    }
}

impl Decoder {
    pub const fn new() -> Self {
        Self {
            buffer: [0; FRAME_LEN],
            len: 0,
        }
    }

    pub fn reset(&mut self) {
        self.len = 0;
    }

    pub fn push(&mut self, byte: u8) -> Option<Result<Frame, Error>> {
        if self.len == 0 {
            if byte == MAGIC[0] {
                self.buffer[0] = byte;
                self.len = 1;
            }
            return None;
        }
        if self.len == 1 && byte != MAGIC[1] {
            if byte != MAGIC[0] {
                self.len = 0;
            }
            return None;
        }
        self.buffer[self.len] = byte;
        self.len += 1;
        if self.len != FRAME_LEN {
            return None;
        }
        let result = decode(&self.buffer);
        if result.is_ok() {
            self.len = 0;
        } else {
            let mut offset = None;
            for index in 1..(FRAME_LEN - 1) {
                if self.buffer[index..index + 2] == MAGIC {
                    offset = Some(index);
                    break;
                }
            }
            if let Some(index) = offset {
                self.buffer.copy_within(index..FRAME_LEN, 0);
                self.len = FRAME_LEN - index;
            } else if self.buffer[FRAME_LEN - 1] == MAGIC[0] {
                self.buffer[0] = MAGIC[0];
                self.len = 1;
            } else {
                self.len = 0;
            }
        }
        Some(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Snapshot {
        Snapshot {
            sequence: 42,
            host_uptime_s: 432_100,
            ram_used_percent: 38,
            console_health_ok: true,
        }
    }

    #[test]
    fn probe_and_snapshot_roundtrip() {
        for packet in [
            Frame::Probe,
            Frame::ProbeAck,
            Frame::Snapshot(sample()),
            Frame::SubscribePage,
            Frame::PageHint(PageHint {
                sequence: 5,
                page: 2,
            }),
        ] {
            let raw = encode(packet);
            assert_eq!(raw.len(), 18);
            assert_eq!(&raw[..2], b"SY");
            assert_eq!(decode(&raw), Ok(packet));
        }
    }

    #[test]
    fn crc_rejects_corruption_and_stream_recovers() {
        let mut bad = encode(Frame::Snapshot(sample()));
        bad[14] ^= 0x7f;
        assert_eq!(decode(&bad), Err(Error::Checksum));
        let mut dec = Decoder::new();
        let mut errors = 0;
        let mut good = 0;
        for b in bad.into_iter().chain(encode(Frame::Snapshot(sample()))) {
            if let Some(result) = dec.push(b) {
                if result.is_err() {
                    errors += 1;
                }
                if result == Ok(Frame::Snapshot(sample())) {
                    good += 1;
                }
            }
        }
        assert_eq!((errors, good), (1, 1));
    }

    #[test]
    fn fail_closed_on_bad_provenance_and_values() {
        let mut raw = encode(Frame::Snapshot(sample()));
        raw[4] = 0;
        let checksum = crc16_ccitt_false(&raw[..16]);
        raw[16..18].copy_from_slice(&checksum.to_le_bytes());
        assert_eq!(decode(&raw), Err(Error::Flags));

        raw = encode(Frame::Snapshot(sample()));
        raw[14] = 101;
        let checksum = crc16_ccitt_false(&raw[..16]);
        raw[16..18].copy_from_slice(&checksum.to_le_bytes());
        assert_eq!(decode(&raw), Err(Error::InvalidSample));

        raw = encode(Frame::Snapshot(sample()));
        raw[15] = 2;
        let checksum = crc16_ccitt_false(&raw[..16]);
        raw[16..18].copy_from_slice(&checksum.to_le_bytes());
        assert_eq!(decode(&raw), Err(Error::InvalidSample));
    }

    #[test]
    fn older_protocol_frames_are_ignored() {
        let mut sys = Decoder::new();
        let old = crate::encode(crate::Frame {
            kind: crate::Kind::DemoTicks,
            sequence: 1,
            uptime_ms: 10,
            value: 20,
        });
        let imu = crate::imu_wire::encode(crate::imu_wire::Frame::Probe);
        for b in old.into_iter().chain(imu) {
            assert!(sys.push(b).is_none());
        }
        assert_eq!(encode(Frame::Probe)[..2], [b'S', b'Y']);
    }

    #[test]
    fn subscribe_carries_no_implicit_navigation() {
        let hint = Frame::PageHint(PageHint {
            sequence: 1,
            page: 3,
        });
        assert_eq!(decode(&encode(hint)), Ok(hint));
        let mut bad = encode(Frame::SubscribePage);
        bad[6] = 1;
        let crc = crc16_ccitt_false(&bad[..16]);
        bad[16..18].copy_from_slice(&crc.to_le_bytes());
        assert_eq!(decode(&bad), Err(Error::Flags));
    }

    #[test]
    fn page_hint_is_bounded_and_requires_verified_flags() {
        let mut raw = encode(Frame::PageHint(PageHint {
            sequence: 4,
            page: 1,
        }));
        raw[10] = 4;
        let crc = crc16_ccitt_false(&raw[..16]);
        raw[16..18].copy_from_slice(&crc.to_le_bytes());
        assert_eq!(decode(&raw), Err(Error::InvalidSample));

        raw = encode(Frame::PageHint(PageHint {
            sequence: 4,
            page: 1,
        }));
        raw[4] = 0;
        let crc = crc16_ccitt_false(&raw[..16]);
        raw[16..18].copy_from_slice(&crc.to_le_bytes());
        assert_eq!(decode(&raw), Err(Error::Flags));

        raw = encode(Frame::PageHint(PageHint {
            sequence: 4,
            page: 1,
        }));
        raw[6..10].fill(0);
        let crc = crc16_ccitt_false(&raw[..16]);
        raw[16..18].copy_from_slice(&crc.to_le_bytes());
        assert_eq!(decode(&raw), Err(Error::InvalidSample));
    }

    #[test]
    fn optional_prefs_frames_roundtrip_and_reject_invalid_fields() {
        for frame in [
            Frame::PrefsEnable,
            Frame::PrefsReady,
            Frame::PrefsRequest(17),
            Frame::PrefsGrant(17),
            Frame::PrefsDone(PrefsCompletion {
                request_id: 17,
                outcome: PrefsOutcome::Saved,
                sequence: 0, // journal sequence can wrap
                elapsed_ms: 400,
            }),
            Frame::PrefsDone(PrefsCompletion {
                request_id: 17,
                outcome: PrefsOutcome::Cancelled,
                sequence: 16,
                elapsed_ms: 0,
            }),
            Frame::PrefsDone(PrefsCompletion {
                request_id: 17,
                outcome: PrefsOutcome::Failed,
                sequence: 16,
                elapsed_ms: 12,
            }),
        ] {
            let raw = encode(frame);
            assert_eq!(decode(&raw), Ok(frame));
            let mut corrupted = raw;
            corrupted[6] ^= 1;
            assert_eq!(decode(&corrupted), Err(Error::Checksum));
        }
        for frame in [Frame::PrefsRequest(0), Frame::PrefsGrant(0)] {
            assert_eq!(decode(&encode(frame)), Err(Error::InvalidSample));
        }
        assert_eq!(
            decode(&encode(Frame::PrefsDone(PrefsCompletion {
                request_id: 1,
                outcome: PrefsOutcome::Cancelled,
                sequence: 16,
                elapsed_ms: 1,
            }))),
            Err(Error::InvalidSample)
        );
        let mut bad = encode(Frame::PrefsGrant(1));
        bad[10] = 1;
        let crc = crc16_ccitt_false(&bad[..16]);
        bad[16..18].copy_from_slice(&crc.to_le_bytes());
        assert_eq!(decode(&bad), Err(Error::Flags));
    }

    #[test]
    fn streaming_fragmented_frame_and_noise() {
        let mut d = Decoder::new();
        for b in [0, b'R', b'I', b'S', 0xff] {
            assert!(d.push(b).is_none());
        }
        let mut got = None;
        for b in encode(Frame::Snapshot(sample())) {
            if let Some(v) = d.push(b) {
                got = Some(v);
            }
        }
        assert_eq!(got, Some(Ok(Frame::Snapshot(sample()))));
    }
}
