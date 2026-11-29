//! Local USB descriptor identity profile, not a wire protocol or credential.
//! Identifies a supported RP2040 board's external SPI flash, not the robot.
//! No allocation, random generation, flash writes or authority promotion.

pub const SERIAL_PREFIX: &str = "RGD-CS-";
pub const SERIAL_LEN: usize = 23;
pub const UID_LEN: usize = 8;

pub const fn supports_flash_uid(jedec_id: u32) -> bool {
    // Winbond W25Q16JV 64-bit UID (4Bh); see 0.3.1 HAL and datasheet.
    // Do not assume that all 2MiB flash chips support this instruction.
    matches!(jedec_id, 0xef4015 | 0xef7015)
}

fn nonuniform(uid: &[u8; UID_LEN]) -> bool {
    uid.iter().any(|b| *b != uid[0])
}

/// Two independent matching reads are required; reject uniform values
/// (including zero, erased FF and common EE sentinel) and unknown chips.
pub fn serial_from_reads(
    jedec_id: u32,
    first: [u8; UID_LEN],
    second: [u8; UID_LEN],
) -> Option<[u8; SERIAL_LEN]> {
    if !supports_flash_uid(jedec_id) || first != second || !nonuniform(&first) {
        return None;
    }
    let mut serial = [0; SERIAL_LEN];
    serial[..SERIAL_PREFIX.len()].copy_from_slice(SERIAL_PREFIX.as_bytes());
    let hex = b"0123456789abcdef";
    for (i, byte) in first.into_iter().enumerate() {
        serial[SERIAL_PREFIX.len() + 2 * i] = hex[(byte >> 4) as usize];
        serial[SERIAL_PREFIX.len() + 2 * i + 1] = hex[(byte & 15) as usize];
    }
    Some(serial)
}

fn nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        _ => None,
    }
}

pub fn valid_serial(serial: &str) -> bool {
    let Some(hex) = serial.strip_prefix(SERIAL_PREFIX) else {
        return false;
    };
    if hex.len() != 2 * UID_LEN {
        return false;
    }
    let mut uid = [0; UID_LEN];
    for (i, pair) in hex.as_bytes().chunks_exact(2).enumerate() {
        let (Some(hi), Some(lo)) = (nibble(pair[0]), nibble(pair[1])) else {
            return false;
        };
        uid[i] = hi * 16 + lo;
    }
    nonuniform(&uid)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deterministic_serial_for_known_supported_chip() {
        let uid = [0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef];
        for chip in [0xef4015, 0xef7015] {
            let serial = serial_from_reads(chip, uid, uid).unwrap();
            assert_eq!(&serial, b"RGD-CS-0123456789abcdef");
            assert!(valid_serial(core::str::from_utf8(&serial).unwrap()));
        }
        let other = [0x02, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef];
        assert_ne!(
            serial_from_reads(0xef7015, uid, uid),
            serial_from_reads(0xef7015, other, other)
        );
    }

    #[test]
    fn missing_or_untrusted_uid_cannot_become_serial() {
        let uid = [1, 2, 3, 4, 5, 6, 7, 8];
        assert_eq!(serial_from_reads(0xba6015, uid, uid), None);
        assert_eq!(serial_from_reads(0xef7016, uid, uid), None);
        assert_eq!(serial_from_reads(0xef7015, uid, [1; 8]), None);
        for uniform in [0, 0xff, 0xee, 0x55] {
            assert_eq!(
                serial_from_reads(0xef7015, [uniform; 8], [uniform; 8]),
                None
            );
        }
        for invalid in [
            "RGD-CS-0000000000000000",
            "RGD-CS-ffffffffffffffff",
            "RGD-CS-eeeeeeeeeeeeeeee",
            "RGD-CS-aaaaaaaaaaaaaaaa",
            "RGD-CS-0123456789ABCDEF",
            "RGD-CS-0123456789abcde",
            "RGD-CS-0123456789abcdef0",
            "RGD-CS-0123456789abcde/",
            "prototype",
        ] {
            assert!(!valid_serial(invalid));
        }
    }
}
