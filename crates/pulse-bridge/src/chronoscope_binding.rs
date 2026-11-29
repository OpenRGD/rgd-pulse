//! Explicit local operator configuration, not PERIPH authorization.
//! The existing Console stream is fixed to Paky-01, so reject other robots
//! rather than attaching the wrong observations to a configured display.

use pulse_protocol::usb_identity::valid_serial;
use serde::Deserialize;
use std::{
    error::Error,
    fs::{self, Metadata, OpenOptions},
    io::Read,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
};

pub(crate) const BY_ID_PREFIX: &str = "/dev/serial/by-id/usb-OpenRGD_RGD_Pulse_Pico_W_prototype_";
pub(crate) const BY_ID_SUFFIX: &str = "-if00";
const MAX_BINDING_BYTES: usize = 4096;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Binding {
    schema_version: String,
    pub robot_id: String,
    pub peripheral_id: String,
    transport: String,
    pub hardware_serial: String,
    actuation_enabled: bool,
}

fn logical_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 80
        && value.as_bytes()[0].is_ascii_lowercase()
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

pub(crate) fn serial_from_path(path: &str) -> Option<&str> {
    let serial = path
        .strip_prefix(BY_ID_PREFIX)?
        .strip_suffix(BY_ID_SUFFIX)?;
    valid_serial(serial).then_some(serial)
}

fn validate_file(meta: &Metadata) -> Result<(), Box<dyn Error>> {
    if !meta.is_file()
        || meta.uid() != unsafe { libc::geteuid() }
        || meta.mode() & 0o777 != 0o600
        || meta.len() > MAX_BINDING_BYTES as u64
    {
        return Err("binding must be an owned regular file, mode 0600, <=4096 bytes".into());
    }
    Ok(())
}

impl Binding {
    fn parse(bytes: &[u8]) -> Result<Self, Box<dyn Error>> {
        if bytes.len() > MAX_BINDING_BYTES {
            return Err("binding file too large".into());
        }
        let value: Self =
            serde_json::from_slice(bytes).map_err(|_| "invalid chronoscope binding JSON")?;
        if value.schema_version != "pulse.chronoscope-binding.v0.1-candidate"
            || value.robot_id != "paky-01"
            || !logical_id(&value.peripheral_id)
            || value.transport != "usb_serial"
            || !valid_serial(&value.hardware_serial)
            || value.actuation_enabled
        {
            return Err(
                "invalid binding: expected exact Paky-01 USB identity; non-actuating".into(),
            );
        }
        Ok(value)
    }

    pub(crate) fn load(path: &Path) -> Result<Self, Box<dyn Error>> {
        if !path.is_absolute() {
            return Err("absolute private binding path required".into());
        }
        // Reject devices, pipes and symlinks before open. Revalidate the
        // opened inode; this is a same-user configuration, not hostile root isolation.
        let before = fs::symlink_metadata(path)?;
        validate_file(&before)?;
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
            .open(path)?;
        let meta = file.metadata()?;
        validate_file(&meta)?;
        if meta.dev() != before.dev() || meta.ino() != before.ino() {
            return Err("binding file changed during open".into());
        }
        let mut bytes = Vec::new();
        file.take((MAX_BINDING_BYTES + 1) as u64)
            .read_to_end(&mut bytes)?;
        Self::parse(&bytes)
    }

    pub(crate) fn by_id(&self) -> String {
        format!("{BY_ID_PREFIX}{}{BY_ID_SUFFIX}", self.hardware_serial)
    }

    pub(crate) fn binding_ref(&self) -> String {
        format!(
            "usb:chronoscope:{}",
            self.hardware_serial.to_ascii_lowercase()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};

    const FIXTURE: &str = r#"{
        "schema_version":"pulse.chronoscope-binding.v0.1-candidate",
        "robot_id":"paky-01",
        "peripheral_id":"chronoscope-01",
        "transport":"usb_serial",
        "hardware_serial":"RGD-CS-0123456789abcdef",
        "actuation_enabled":false
    }"#;

    #[test]
    fn exact_serial_path_and_logical_identity_are_separate() {
        let value = Binding::parse(FIXTURE.as_bytes()).unwrap();
        assert_eq!(
            value.binding_ref(),
            "usb:chronoscope:rgd-cs-0123456789abcdef"
        );
        assert_eq!(
            serial_from_path(&value.by_id()),
            Some(value.hardware_serial.as_str())
        );
        assert_eq!(
            serial_from_path("/dev/serial/by-id/usb-OpenRGD_RGD_Pulse_Pico_W_prototype-if00"),
            None
        );
        assert_eq!(serial_from_path("/dev/ttyACM0"), None);
    }

    #[test]
    fn binding_rejects_wrong_robot_authority_unknown_field_and_invalid_uid() {
        for text in [
            FIXTURE.replace("paky-01", "paky-02"),
            FIXTURE.replace("false", "true"),
            FIXTURE.replace("usb_serial", "ethernet"),
            FIXTURE.replace("0123456789abcdef", "0000000000000000"),
            FIXTURE.replace("chronoscope-01", "../chronoscope"),
            FIXTURE.replace(
                "\"actuation_enabled\":false",
                "\"actuation_enabled\":false,\"source_verified\":true",
            ),
            FIXTURE.replace(
                "\"actuation_enabled\":false",
                "\"actuation_enabled\":false,\"actuation_enabled\":true",
            ),
        ] {
            assert!(Binding::parse(text.as_bytes()).is_err());
        }
        assert!(Binding::parse(&vec![0; MAX_BINDING_BYTES + 1]).is_err());
    }

    #[test]
    fn local_file_guard_refuses_symlinks_and_nonprivate_file() {
        let root =
            std::env::temp_dir().join(format!("pulse-binding-fixture-{}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
        let path = root.join("binding.json");
        fs::write(&path, FIXTURE).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(Binding::load(&path).is_err());
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        assert!(Binding::load(&path).is_ok());
        let link = root.join("link.json");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert!(Binding::load(&link).is_err());
        assert!(Binding::load(Path::new("/dev/null")).is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
