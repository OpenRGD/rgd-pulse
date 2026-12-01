//! Opt-in Linux host service supervisor. No publisher/Console lifecycle,
//! no sensor serial, no runtime command API, no hardware discovery grants.

use crate::{
    chronoscope_binding::{serial_from_path, Binding},
    mux_live, system_host,
};
use serialport::{SerialPort, TTYPort};
use std::{
    env,
    error::Error,
    fs::{self, File, OpenOptions},
    io,
    os::{
        fd::AsRawFd,
        linux::net::SocketAddrExt,
        unix::{
            ffi::OsStrExt,
            fs::{FileTypeExt, MetadataExt, OpenOptionsExt},
            net::{SocketAddr, UnixDatagram},
        },
    },
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

const MAX_BACKOFF: u64 = 30;
const STABLE_SESSION: Duration = Duration::from_secs(30);
const SERIAL_TIMEOUT: Duration = Duration::from_millis(50);
static STOP: AtomicBool = AtomicBool::new(false);

extern "C" fn request_stop(_: libc::c_int) {
    STOP.store(true, Ordering::Relaxed);
}

pub(crate) fn stopping() -> bool {
    STOP.load(Ordering::Relaxed)
}

fn install_stop_handlers() -> io::Result<()> {
    // Only the managed command changes signal handling. The signal handler
    // touches one lock-free atomic; no allocation, printing or serial I/O.
    for signal in [libc::SIGTERM, libc::SIGINT] {
        let mut action: libc::sigaction = unsafe { std::mem::zeroed() };
        action.sa_sigaction = request_stop as *const () as usize;
        if unsafe { libc::sigemptyset(&mut action.sa_mask) } != 0
            || unsafe { libc::sigaction(signal, &action, std::ptr::null_mut()) } != 0
        {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

// Same-user cooperative lock held across missing-device/reconnect windows.
// Never unlink this file: another process might already hold its inode.
// TTYPort exclusivity separately protects the open physical CDC.
fn runtime_root() -> Result<PathBuf, Box<dyn Error>> {
    let root = PathBuf::from(env::var_os("XDG_RUNTIME_DIR").ok_or("XDG_RUNTIME_DIR missing")?);
    validate_runtime_root(&root, unsafe { libc::geteuid() })?;
    Ok(root)
}

fn validate_runtime_root(root: &Path, uid: u32) -> Result<(), Box<dyn Error>> {
    let meta = fs::symlink_metadata(root)?;
    if !root.is_absolute() || !meta.is_dir() || meta.uid() != uid || meta.mode() & 0o777 != 0o700 {
        return Err("XDG_RUNTIME_DIR must be an owned private directory".into());
    }
    Ok(())
}

fn service_lock() -> Result<File, Box<dyn Error>> {
    let root = runtime_root()?;
    lock_in(&root, unsafe { libc::geteuid() })
}

fn lock_in(root: &Path, uid: u32) -> Result<File, Box<dyn Error>> {
    validate_runtime_root(root, uid)?;
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(root.join("openrgd-pulse-bridge.lock"))?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.uid() != uid || meta.mode() & 0o777 != 0o600 {
        return Err("invalid managed bridge lock file".into());
    }
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Err("another managed Pulse Bridge owns the runtime lock".into());
    }
    Ok(file)
}

fn tty_name(path: &Path) -> Option<&str> {
    let name = path.file_name()?.to_str()?;
    let suffix = name.strip_prefix("ttyACM")?;
    if path.parent()? != Path::new("/dev")
        || suffix.is_empty()
        || !suffix.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    Some(name)
}

fn attr_matches(path: &Path, name: &str, expected: &str) -> bool {
    fs::read_to_string(path.join(name))
        .map(|value| value.trim() == expected)
        .unwrap_or(false)
}

fn usb_device(tty: &Path) -> io::Result<PathBuf> {
    let path = fs::canonicalize(tty.join("device"))?;
    path.ancestors()
        .find(|p| p.join("idVendor").is_file() && p.join("idProduct").is_file())
        .map(Path::to_owned)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "USB ancestor missing"))
}

fn prototype_ids(path: &Path) -> bool {
    attr_matches(path, "idVendor", "c0de") && attr_matches(path, "idProduct", "cafe")
}

fn prototype_descriptors(path: &Path) -> bool {
    prototype_ids(path)
        && attr_matches(path, "manufacturer", "OpenRGD")
        && attr_matches(path, "product", "RGD Pulse Pico W prototype")
}

/// Distinct identified Chronoscopes may coexist. Exactly one matching
/// serial on this VID/PID must exist and belong to the expected tty.
/// A legacy serial-less or different device never substitutes for it.
fn unique_prototype(sys_tty: &Path, expected: &str, serial: &str) -> Result<(), Box<dyn Error>> {
    let mut count = 0;
    let mut expected_matches = false;
    for entry in fs::read_dir(sys_tty)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if tty_name(&Path::new("/dev").join(name)).is_none() {
            continue;
        }
        let usb = usb_device(&entry.path())?;
        if prototype_ids(&usb) && attr_matches(&usb, "serial", serial) {
            count += 1;
            expected_matches |= name == expected && prototype_descriptors(&usb);
        }
    }
    if count != 1 || !expected_matches {
        return Err("Pico USB binding missing, mismatched or ambiguous".into());
    }
    Ok(())
}

fn resolve_pico(path: &str) -> Result<(PathBuf, u64), Box<dyn Error>> {
    let serial = serial_from_path(path).ok_or("exact identified Chronoscope by-id required")?;
    if !fs::symlink_metadata(path)?.file_type().is_symlink() {
        return Err("exact OpenRGD Pico CDC by-id symlink required".into());
    }
    let resolved = fs::canonicalize(path)?;
    let name = tty_name(&resolved).ok_or("Pico by-id must resolve to a ttyACM character device")?;
    let meta = fs::metadata(&resolved)?;
    if !meta.file_type().is_char_device() {
        return Err("Pico CDC is not a character device".into());
    }
    unique_prototype(Path::new("/sys/class/tty"), name, serial)?;
    Ok((resolved, meta.rdev()))
}

fn open_pico(path: &str) -> Result<TTYPort, Box<dyn Error>> {
    let (resolved, rdev) = resolve_pico(path)?;
    let mut port = serialport::new(resolved.to_str().ok_or("invalid tty path")?, 115_200)
        .timeout(SERIAL_TIMEOUT)
        .open_native()?;
    // serialport opens with exclusivity on Unix; make the requirement
    // explicit as well. Never kill or steal a different owner.
    port.set_exclusive(true)?;
    let actual = fs::metadata(format!("/proc/self/fd/{}", port.as_raw_fd()))?;
    let (again, again_rdev) = resolve_pico(path)?;
    if !actual.file_type().is_char_device()
        || actual.rdev() != rdev
        || again != resolved
        || again_rdev != rdev
    {
        return Err("Pico binding changed during open; no protocol frames sent".into());
    }
    Ok(port)
}

/// systemd notification socket may be a pathname or a Linux abstract name.
/// No external daemon, network listener, token or arbitrary shell action.
fn notify_at(path: &std::ffi::OsStr, text: &str) -> io::Result<()> {
    let raw = path.as_bytes();
    let addr = if raw.first() == Some(&b'@') {
        SocketAddr::from_abstract_name(&raw[1..])?
    } else {
        SocketAddr::from_pathname(Path::new(path))?
    };
    let socket = UnixDatagram::unbound()?;
    socket.set_write_timeout(Some(Duration::from_millis(100)))?;
    socket.send_to_addr(text.as_bytes(), &addr)?;
    Ok(())
}

fn notify(text: &str) -> io::Result<()> {
    if let Some(path) = env::var_os("NOTIFY_SOCKET") {
        notify_at(&path, text)?;
    }
    Ok(())
}

pub(crate) fn report(status: &str) -> io::Result<()> {
    notify(&format!("STATUS={status}\nWATCHDOG=1"))
}

struct Backoff {
    next: u64,
}

impl Backoff {
    fn new() -> Self {
        Self { next: 1 }
    }

    fn after_failure(&mut self, stable: bool) -> Duration {
        if stable {
            self.next = 1;
        }
        let delay = self.next;
        self.next = (self.next * 2).min(MAX_BACKOFF);
        Duration::from_secs(delay)
    }
}

fn wait_retry(delay: Duration) -> io::Result<()> {
    let end = Instant::now() + delay;
    let mut last_report = Instant::now();
    while !stopping() && Instant::now() < end {
        if last_report.elapsed() >= Duration::from_secs(5) {
            report("Waiting to retry Pico CDC; no telemetry authority")?;
            last_report = Instant::now();
        }
        thread::sleep(
            Duration::from_millis(100).min(end.saturating_duration_since(Instant::now())),
        );
    }
    Ok(())
}

fn validate_host(path: &str) -> Result<(), Box<dyn Error>> {
    if unsafe { libc::geteuid() } == 0 {
        return Err("managed Pulse Bridge must run as an unprivileged host user".into());
    }
    if serial_from_path(path).is_none() {
        return Err("identified Chronoscope by-id required; no legacy or guessed device".into());
    }
    // Reject known containers and validate host accounting before a USB open.
    let _ = system_host::host_snapshot(1)?;
    runtime_root()?;
    Ok(())
}

/// Host-side readiness probe. Does not open any device or create a lock,
/// and does not claim the port is free or a firmware handshake succeeded.
pub fn identity_check(path: &str) -> Result<(), Box<dyn Error>> {
    validate_host(path)?;
    let (resolved, _) = resolve_pico(path)?;
    println!("PULSE IDENTITY CHECK: descriptor match only; no enrollment");
    println!("PICO_CDC={}", resolved.display());
    println!("HARDWARE_SERIAL={}", serial_from_path(path).unwrap());
    println!("USB_ID=c0de:cafe descriptors=matched unique_matching_serial=1");
    println!("PASS local identity only; no authentication or lifecycle authorization");
    Ok(())
}

pub fn preflight(binding_file: &str) -> Result<(), Box<dyn Error>> {
    let binding = Binding::load(Path::new(binding_file))?;
    let path = binding.by_id();
    identity_check(&path)?;
    println!(
        "ROBOT_ID={} PERIPHERAL_ID={}",
        binding.robot_id, binding.peripheral_id
    );
    println!("BINDING_REF={}", binding.binding_ref());
    println!(
        "PASS configured local binding; verify CDC ownership and permissions before service start"
    );
    Ok(())
}

/// Finite operator bench using the exact same private binding and CDC
/// ownership policy as the future service, with no systemd install/notify.
pub fn prefs_bench(binding_file: &str, seconds: u64) -> Result<(), Box<dyn Error>> {
    if !(1..=600).contains(&seconds) {
        return Err("duration must be 1..600 seconds".into());
    }
    let binding = Binding::load(Path::new(binding_file))?;
    let path = binding.by_id();
    validate_host(&path)?;
    let _lock = service_lock()?;
    install_stop_handlers()?;
    let mut port = open_pico(&path)?;
    let result = mux_live::run_session(&mut port, Some(seconds), false, true);
    if let Err(error) = port.write_data_terminal_ready(false) {
        eprintln!("PULSE PREFS BENCH: DTR close unavailable: {error}");
    }
    drop(port);
    result
}

pub fn run(binding_file: &str) -> Result<(), Box<dyn Error>> {
    // Load once at explicit process start. No automatic enrollment, runtime
    // config edits, fallback to another device or remote rebind action.
    let binding = Binding::load(Path::new(binding_file))?;
    let path = binding.by_id();
    validate_host(&path)?;
    let _lock = service_lock()?;
    install_stop_handlers()?;
    // READY means the supervisor is running, not that a Pico or robot is ready.
    notify("READY=1\nSTATUS=Supervisor started; waiting for verified Pico\nWATCHDOG=1")?;
    println!("PULSE SERVICE START: observation-only; publisher lifecycle independent");

    let mut backoff = Backoff::new();
    while !stopping() {
        report("Checking exact Pico USB binding")?;
        let (result, connected_for) = match open_pico(&path) {
            Ok(mut port) => {
                let started = Instant::now();
                let outcome = report("Pico opened; negotiating PULSE protocols")
                    .map_err(|e| -> Box<dyn Error> { Box::new(e) })
                    .and_then(|_| mux_live::run_session(&mut port, None, false, true));
                // Always close the physical session before retry, including
                // error/TERM paths. DTR deassertion clears Pico samples.
                if let Err(error) = port.write_data_terminal_ready(false) {
                    eprintln!("PULSE SERVICE: DTR close unavailable: {error}");
                }
                drop(port);
                (outcome, started.elapsed())
            }
            Err(error) => (Err(error), Duration::ZERO),
        };
        if stopping() {
            break;
        }
        let delay = backoff.after_failure(connected_for >= STABLE_SESSION);
        if let Err(error) = result {
            eprintln!(
                "PULSE SERVICE: session unavailable: {error}; retry in {}s",
                delay.as_secs()
            );
        } else {
            eprintln!(
                "PULSE SERVICE: session ended; retry in {}s",
                delay.as_secs()
            );
        }
        report(&format!(
            "Pico session unavailable; retry in {}s",
            delay.as_secs()
        ))?;
        wait_retry(delay)?;
    }
    // No restart on deliberate stop; lock drops only after the port closed.
    notify("STOPPING=1\nSTATUS=Stopped; Pico session closed")?;
    println!("PULSE SERVICE STOP: no publisher or robot lifecycle actions");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconnect_backoff_is_bounded_and_resets_after_stable_session() {
        let mut b = Backoff::new();
        for secs in [1, 2, 4, 8, 16, 30, 30] {
            assert_eq!(b.after_failure(false), Duration::from_secs(secs));
        }
        assert_eq!(b.after_failure(true), Duration::from_secs(1));
        assert_eq!(b.after_failure(false), Duration::from_secs(2));
    }

    #[test]
    fn managed_identity_never_accepts_wit_or_nested_device_names() {
        assert_eq!(tty_name(Path::new("/dev/ttyACM0")), Some("ttyACM0"));
        for path in [
            "/dev/ttyUSB0",
            "/dev/ttyACM",
            "/dev/ttyACM0-extra",
            "/tmp/ttyACM0",
            "/dev/sub/ttyACM0",
        ] {
            assert_eq!(tty_name(Path::new(path)), None);
        }
    }

    #[test]
    fn distinct_serials_coexist_but_duplicate_or_wrong_identity_fails() {
        let root = env::temp_dir().join(format!("pulse-managed-fixture-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let ttys = root.join("tty");
        fs::create_dir(&ttys).unwrap();
        let selected = "RGD-CS-0123456789abcdef";
        let other = "RGD-CS-1123456789abcdef";
        for n in [0, 1] {
            let usb = root.join(format!("usb{n}"));
            fs::create_dir(&usb).unwrap();
            fs::write(usb.join("idVendor"), "c0de\n").unwrap();
            fs::write(usb.join("idProduct"), "cafe\n").unwrap();
            fs::write(usb.join("manufacturer"), "OpenRGD\n").unwrap();
            fs::write(usb.join("product"), "RGD Pulse Pico W prototype\n").unwrap();
            fs::write(usb.join("serial"), if n == 0 { selected } else { other }).unwrap();
            let tty = ttys.join(format!("ttyACM{n}"));
            fs::create_dir(&tty).unwrap();
            std::os::unix::fs::symlink(&usb, tty.join("device")).unwrap();
            if n == 0 {
                assert!(unique_prototype(&ttys, "ttyACM0", selected).is_ok());
                assert!(unique_prototype(&ttys, "ttyACM1", selected).is_err());
            }
        }
        assert!(unique_prototype(&ttys, "ttyACM0", selected).is_ok());
        assert!(unique_prototype(&ttys, "ttyACM1", other).is_ok());
        assert!(unique_prototype(&ttys, "ttyACM1", selected).is_err());
        // Same VID/PID and serial on two devices must fail, not select first.
        fs::write(root.join("usb1/serial"), selected).unwrap();
        assert!(unique_prototype(&ttys, "ttyACM0", selected).is_err());
        fs::remove_file(root.join("usb1/serial")).unwrap();
        assert!(unique_prototype(&ttys, "ttyACM0", selected).is_ok());
        assert!(unique_prototype(&ttys, "ttyACM1", other).is_err());
        fs::write(root.join("usb0/product"), "not Chronoscope").unwrap();
        assert!(unique_prototype(&ttys, "ttyACM0", selected).is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn managed_lock_rejects_second_owner_and_releases_on_drop() {
        use std::os::unix::fs::DirBuilderExt;

        let root = env::temp_dir().join(format!("pulse-lock-fixture-{}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
        let uid = unsafe { libc::geteuid() };
        let first = lock_in(&root, uid).unwrap();
        assert!(lock_in(&root, uid).is_err());
        drop(first);
        let next = lock_in(&root, uid).unwrap();
        drop(next);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn notify_supports_systemd_abstract_socket() {
        let name = format!("pulse-notify-fixture-{}", std::process::id());
        let addr = SocketAddr::from_abstract_name(name.as_bytes()).unwrap();
        let server = UnixDatagram::bind_addr(&addr).unwrap();
        server
            .set_read_timeout(Some(Duration::from_secs(1)))
            .unwrap();
        let path = format!("@{name}");
        notify_at(path.as_ref(), "WATCHDOG=1").unwrap();
        let mut buf = [0u8; 64];
        let n = server.recv(&mut buf).unwrap();
        assert_eq!(&buf[..n], b"WATCHDOG=1");
    }
}
