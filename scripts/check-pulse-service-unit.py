"""Offline guard for the candidate rootless service template; no installation."""
from configparser import ConfigParser
from pathlib import Path

unit = Path(__file__).resolve().parents[1] / "deploy/systemd/openrgd-pulse-bridge.service"
config = ConfigParser(interpolation=None, strict=True)
with unit.open(encoding="utf-8") as stream:
    config.read_file(stream)

expected = {
    "Unit": {
        "Description": "OpenRGD Pulse Chronoscope observation-only bridge",
        "StartLimitIntervalSec": "60",
        "StartLimitBurst": "4",
    },
    "Service": {
        "Type": "notify",
        "NotifyAccess": "main",
        "ExecStart": "%h/.local/lib/openrgd/pulse/pulse-bridge mux-service /dev/serial/by-id/usb-OpenRGD_RGD_Pulse_Pico_W_prototype-if00",
        "Restart": "on-failure",
        "RestartSec": "5s",
        "WatchdogSec": "30s",
        "TimeoutStartSec": "20s",
        "TimeoutStopSec": "20s",
        "KillSignal": "SIGTERM",
        "KillMode": "control-group",
        "NoNewPrivileges": "true",
        "UMask": "0077",
        "StandardOutput": "journal",
        "StandardError": "journal",
    },
    "Install": {"WantedBy": "default.target"},
}
assert set(config.sections()) == set(expected), "unexpected unit section"
for section, values in expected.items():
    assert dict(config[section]) == {key.lower(): val for key, val in values.items()}, section
assert not config.defaults(), "unexpected default directives"
print("PASS candidate service template: fixed rootless ExecStart, watchdog, bounded restart; no install/start/enable")
