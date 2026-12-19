//! Runs `smartctl` and turns its JSON output into `model` types.

use std::fmt;
use std::process::{Command, Output};

use model::{AtaAttribute, Disk, NvmeField, NvmeHealth, ScannedDisk};
use serde::Deserialize;
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SmartctlError {
    NotInstalled,
    PkexecMissing,
    AuthorizationCancelled,
    PermissionDenied,
    Unsupported,
    ScanFailed(String),
    ReadFailed(String),
    InvalidOutput(String),
}

impl fmt::Display for SmartctlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotInstalled => {
                write!(f, "smartctl is not installed. Install smartmontools first.")
            }
            Self::PkexecMissing => {
                write!(
                    f,
                    "pkexec is not installed. Polkit is required to read disks."
                )
            }
            Self::AuthorizationCancelled => {
                write!(f, "Authorization cancelled or not granted.")
            }
            Self::PermissionDenied => write!(f, "Permission denied while reading SMART data."),
            Self::Unsupported => write!(f, "SMART is not supported on this disk."),
            Self::ScanFailed(msg) => write!(f, "Could not scan disks: {msg}"),
            Self::ReadFailed(msg) => write!(f, "Could not read SMART data: {msg}"),
            Self::InvalidOutput(msg) => write!(f, "Unexpected smartctl output: {msg}"),
        }
    }
}

impl std::error::Error for SmartctlError {}

/// Lists candidate disks with `smartctl --json --scan`.
pub fn scan() -> Result<Vec<ScannedDisk>, SmartctlError> {
    let output = Command::new("smartctl")
        .args(["--json", "--scan"])
        .output()
        .map_err(|err| {
            if err.kind() == std::io::ErrorKind::NotFound {
                SmartctlError::NotInstalled
            } else {
                SmartctlError::ScanFailed(err.to_string())
            }
        })?;
    parse_scan(&output)
}

/// Lists candidate disks through `pkexec`, so polkit asks for authorization
/// when the app starts.
pub fn scan_elevated() -> Result<Vec<ScannedDisk>, SmartctlError> {
    let output = Command::new("pkexec")
        .args(["smartctl", "--json", "--scan"])
        .output()
        .map_err(|err| {
            if err.kind() == std::io::ErrorKind::NotFound {
                SmartctlError::PkexecMissing
            } else {
                SmartctlError::ScanFailed(err.to_string())
            }
        })?;

    if matches!(output.status.code(), Some(126) | Some(127)) {
        return Err(SmartctlError::AuthorizationCancelled);
    }
    parse_scan(&output)
}

fn parse_scan(output: &Output) -> Result<Vec<ScannedDisk>, SmartctlError> {
    let value: Value = serde_json::from_slice(&output.stdout).map_err(|_| {
        SmartctlError::ScanFailed(command_error(output, "smartctl --scan produced no JSON"))
    })?;

    let exit_status = value
        .pointer("/smartctl/exit_status")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    if is_read_failure(exit_status) {
        let messages = json_messages(&value).join("; ");
        let detail = if messages.is_empty() {
            format!("smartctl exit status {exit_status}")
        } else {
            messages
        };
        return Err(SmartctlError::ScanFailed(detail));
    }

    let devices = value
        .get("devices")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let disks = devices
        .iter()
        .filter_map(|device| device.get("name").and_then(Value::as_str))
        .map(|name| ScannedDisk {
            device: name.to_string(),
        })
        .collect();
    Ok(disks)
}

/// Reads one disk with `smartctl --json -a <device>`, retrying through `pkexec`
/// when smartctl reports "Permission denied".
pub fn read_disk(device: &str) -> Result<Disk, SmartctlError> {
    if !device.starts_with("/dev/") {
        return Err(SmartctlError::ReadFailed(format!(
            "invalid device path: {device}"
        )));
    }

    let output = Command::new("smartctl")
        .args(["--json", "-a", device])
        .output()
        .map_err(|err| {
            if err.kind() == std::io::ErrorKind::NotFound {
                SmartctlError::NotInstalled
            } else {
                SmartctlError::ReadFailed(err.to_string())
            }
        })?;

    match parse_raw(&output.stdout) {
        Some(raw) => {
            if raw.has_permission_denied() {
                read_with_pkexec(device)
            } else {
                finish(raw)
            }
        }
        None => {
            let stderr = String::from_utf8_lossy(&output.stderr);
            if stderr.to_lowercase().contains("permission denied") {
                read_with_pkexec(device)
            } else {
                Err(SmartctlError::InvalidOutput(command_error(
                    &output,
                    "smartctl produced no JSON",
                )))
            }
        }
    }
}

fn read_with_pkexec(device: &str) -> Result<Disk, SmartctlError> {
    let output = Command::new("pkexec")
        .args(["smartctl", "--json", "-a", device])
        .output()
        .map_err(|err| {
            if err.kind() == std::io::ErrorKind::NotFound {
                SmartctlError::PkexecMissing
            } else {
                SmartctlError::ReadFailed(err.to_string())
            }
        })?;

    match parse_raw(&output.stdout) {
        Some(raw) => finish(raw),
        None => {
            if matches!(output.status.code(), Some(126) | Some(127)) {
                Err(SmartctlError::AuthorizationCancelled)
            } else {
                let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
                if stderr.to_lowercase().contains("permission denied") {
                    Err(SmartctlError::PermissionDenied)
                } else {
                    Err(SmartctlError::ReadFailed(command_error(
                        &output,
                        "pkexec produced no JSON",
                    )))
                }
            }
        }
    }
}

/// Only bits 0 and 1 of smartctl's exit status mean the read failed.
fn is_read_failure(exit_status: u64) -> bool {
    exit_status & 0b11 != 0
}

fn command_error(output: &Output, fallback: &str) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if stderr.is_empty() {
        match output.status.code() {
            Some(code) => format!("{fallback} (exit status {code})"),
            None => fallback.to_string(),
        }
    } else {
        stderr
    }
}

fn parse_raw(stdout: &[u8]) -> Option<RawOutput> {
    serde_json::from_slice(stdout).ok()
}

fn finish(raw: RawOutput) -> Result<Disk, SmartctlError> {
    if raw.has_permission_denied() {
        return Err(SmartctlError::PermissionDenied);
    }
    if raw.is_unsupported() {
        return Err(SmartctlError::Unsupported);
    }
    let exit_status = raw
        .smartctl
        .as_ref()
        .and_then(|s| s.exit_status)
        .unwrap_or(0);
    if is_read_failure(exit_status) {
        let messages = raw.messages().collect::<Vec<_>>().join("; ");
        let detail = if messages.is_empty() {
            format!("smartctl exit status {exit_status}")
        } else {
            messages
        };
        return Err(SmartctlError::ReadFailed(detail));
    }
    Ok(raw.into_disk())
}

/// Parses the JSON text of a disk read. Exposed for tests.
#[cfg(test)]
fn parse_disk_json(text: &str) -> Result<Disk, SmartctlError> {
    let raw: RawOutput =
        serde_json::from_str(text).map_err(|err| SmartctlError::InvalidOutput(err.to_string()))?;
    finish(raw)
}

fn json_messages(value: &Value) -> Vec<String> {
    value
        .pointer("/smartctl/messages")
        .and_then(Value::as_array)
        .map(|messages| {
            messages
                .iter()
                .filter_map(|m| m.get("string").and_then(Value::as_str))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

#[derive(Deserialize)]
struct RawOutput {
    smartctl: Option<RawSmartctl>,
    device: Option<RawDevice>,
    model_name: Option<String>,
    serial_number: Option<String>,
    firmware_version: Option<String>,
    user_capacity: Option<RawCapacity>,
    rotation_rate: Option<u64>,
    power_cycle_count: Option<u64>,
    power_on_time: Option<RawPowerOnTime>,
    temperature: Option<RawTemperature>,
    smart_status: Option<RawSmartStatus>,
    smart_support: Option<RawSmartSupport>,
    ata_smart_attributes: Option<RawAtaAttributes>,
    nvme_smart_health_information_log: Option<serde_json::Map<String, Value>>,
}

impl RawOutput {
    fn messages(&self) -> impl Iterator<Item = String> + '_ {
        self.smartctl
            .iter()
            .flat_map(|s| s.messages.iter().flatten())
            .map(|m| m.string.clone())
    }

    fn has_permission_denied(&self) -> bool {
        self.messages()
            .any(|msg| msg.to_lowercase().contains("permission denied"))
    }

    fn is_unsupported(&self) -> bool {
        let unavailable = self
            .smart_support
            .as_ref()
            .and_then(|s| s.available)
            .is_some_and(|available| !available);
        unavailable
            || self.messages().any(|msg| {
                let msg = msg.to_lowercase();
                msg.contains("smart support is: unavailable")
                    || msg.contains("lacks smart capability")
                    || msg.contains("smart not supported")
            })
    }

    fn into_disk(self) -> Disk {
        let nvme_log = self.nvme_smart_health_information_log.as_ref();
        let nvme_value = |key: &str| nvme_log.and_then(|log| log.get(key)).and_then(value_to_u64);

        let temperature_c = self
            .temperature
            .and_then(|t| t.current)
            .or_else(|| nvme_value("temperature").map(|t| t as i64));
        let power_on_hours = self
            .power_on_time
            .and_then(|p| p.hours)
            .or_else(|| nvme_value("power_on_hours"));
        let power_cycles = self
            .power_cycle_count
            .or_else(|| nvme_value("power_cycles"));

        let nvme = nvme_log.map(|log| NvmeHealth {
            critical_warning: nvme_value("critical_warning"),
            media_errors: nvme_value("media_errors"),
            percentage_used: nvme_value("percentage_used"),
            fields: log
                .iter()
                .filter_map(|(name, value)| {
                    value_to_u64(value).map(|value| NvmeField {
                        name: name.clone(),
                        value,
                    })
                })
                .collect(),
        });

        let ata_attributes = self
            .ata_smart_attributes
            .map(|attrs| {
                attrs
                    .table
                    .into_iter()
                    .filter_map(convert_attribute)
                    .collect()
            })
            .unwrap_or_default();

        Disk {
            device: self
                .device
                .as_ref()
                .map(|d| d.name.clone())
                .unwrap_or_default(),
            model: self.model_name,
            serial: self.serial_number,
            firmware: self.firmware_version,
            capacity_bytes: self.user_capacity.and_then(|c| c.bytes),
            protocol: self.device.and_then(|d| d.protocol),
            rotation_rate: self.rotation_rate,
            power_on_hours,
            power_cycles,
            temperature_c,
            smart_passed: self.smart_status.and_then(|s| s.passed),
            ata_attributes,
            nvme,
        }
    }
}

#[derive(Deserialize)]
struct RawSmartctl {
    exit_status: Option<u64>,
    #[serde(default)]
    messages: Option<Vec<RawMessage>>,
}

#[derive(Deserialize)]
struct RawMessage {
    string: String,
}

#[derive(Deserialize)]
struct RawDevice {
    name: String,
    protocol: Option<String>,
}

#[derive(Deserialize)]
struct RawCapacity {
    bytes: Option<u64>,
}

#[derive(Deserialize)]
struct RawPowerOnTime {
    hours: Option<u64>,
}

#[derive(Deserialize)]
struct RawTemperature {
    current: Option<i64>,
}

#[derive(Deserialize)]
struct RawSmartStatus {
    passed: Option<bool>,
}

#[derive(Deserialize)]
struct RawSmartSupport {
    available: Option<bool>,
}

#[derive(Deserialize)]
struct RawAtaAttributes {
    #[serde(default)]
    table: Vec<RawAtaAttribute>,
}

#[derive(Deserialize)]
struct RawAtaAttribute {
    id: Option<u32>,
    name: Option<String>,
    value: Option<i64>,
    worst: Option<i64>,
    thresh: Option<i64>,
    when_failed: Option<String>,
    flags: Option<RawFlags>,
    raw: Option<RawRaw>,
}

#[derive(Deserialize)]
struct RawFlags {
    prefailure: Option<bool>,
}

#[derive(Deserialize)]
struct RawRaw {
    value: Option<Value>,
    string: Option<String>,
}

fn convert_attribute(attr: RawAtaAttribute) -> Option<AtaAttribute> {
    let id = attr.id?;
    let raw = attr.raw;
    let raw_value = raw
        .as_ref()
        .and_then(|r| r.value.as_ref())
        .and_then(value_to_u64);
    let raw_text = raw.and_then(|r| r.string);
    Some(AtaAttribute {
        id,
        name: attr.name.unwrap_or_else(|| format!("Attribute {id}")),
        value: attr.value,
        worst: attr.worst,
        threshold: attr.thresh,
        raw: raw_value,
        raw_text,
        when_failed: attr.when_failed.filter(|s| !s.is_empty()),
        prefailure: attr.flags.and_then(|f| f.prefailure).unwrap_or(false),
    })
}

fn value_to_u64(value: &Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| value.as_str().and_then(|s| s.trim().parse().ok()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ATA_FIXTURE: &str = include_str!("../tests/fixtures/sample-ata.json");
    const NVME_FIXTURE: &str = include_str!("../tests/fixtures/sample-nvme.json");

    #[test]
    fn parses_ata_fixture_with_exit_bit_6() {
        let disk = parse_disk_json(ATA_FIXTURE).expect("ATA fixture should parse");

        assert_eq!(disk.device, "/dev/sda");
        assert_eq!(disk.model.as_deref(), Some("P3-2TB"));
        assert_eq!(disk.serial.as_deref(), Some("9C40918040082"));
        assert_eq!(disk.firmware.as_deref(), Some("X0104A0"));
        assert_eq!(disk.capacity_bytes, Some(2_048_408_248_320));
        assert_eq!(disk.protocol.as_deref(), Some("ATA"));
        assert_eq!(disk.rotation_rate, Some(0));
        assert_eq!(disk.power_on_hours, Some(7344));
        assert_eq!(disk.power_cycles, Some(104));
        assert_eq!(disk.temperature_c, Some(31));
        assert_eq!(disk.smart_passed, Some(true));
        assert!(disk.nvme.is_none());
        assert_eq!(disk.ata_attributes.len(), 30);

        let id5 = disk
            .ata_attributes
            .iter()
            .find(|a| a.id == 5)
            .expect("attribute 5");
        assert_eq!(id5.name, "Reallocated_Sector_Ct");
        assert_eq!(id5.value, Some(100));
        assert_eq!(id5.worst, Some(100));
        assert_eq!(id5.threshold, Some(50));
        assert_eq!(id5.raw, Some(0));
        assert_eq!(id5.raw_text.as_deref(), Some("0"));
        assert_eq!(id5.when_failed, None);
        assert!(!id5.prefailure);

        let id161 = disk
            .ata_attributes
            .iter()
            .find(|a| a.id == 161)
            .expect("attribute 161");
        assert!(id161.prefailure);
        assert_eq!(id161.raw, Some(100));
    }

    #[test]
    fn parses_nvme_fixture() {
        let disk = parse_disk_json(NVME_FIXTURE).expect("NVMe fixture should parse");

        assert_eq!(disk.device, "/dev/nvme0");
        assert_eq!(disk.model.as_deref(), Some("Samsung SSD 980 PRO 1TB"));
        assert_eq!(disk.serial.as_deref(), Some("S5GXNX0T123456"));
        assert_eq!(disk.firmware.as_deref(), Some("5B2QGXA7"));
        assert_eq!(disk.capacity_bytes, Some(1_000_204_886_016));
        assert_eq!(disk.protocol.as_deref(), Some("NVMe"));
        assert_eq!(disk.rotation_rate, None);
        assert_eq!(disk.power_on_hours, Some(5678));
        assert_eq!(disk.power_cycles, Some(321));
        assert_eq!(disk.temperature_c, Some(38));
        assert_eq!(disk.smart_passed, Some(true));
        assert!(disk.ata_attributes.is_empty());

        let nvme = disk.nvme.expect("nvme log");
        assert_eq!(nvme.critical_warning, Some(0));
        assert_eq!(nvme.media_errors, Some(0));
        assert_eq!(nvme.percentage_used, Some(3));
        assert_eq!(nvme.fields.len(), 17);
        assert_eq!(nvme.fields[0].name, "critical_warning");
        assert_eq!(nvme.fields[0].value, 0);
    }

    #[test]
    fn exit_status_read_failure_bits() {
        assert!(!is_read_failure(0));
        assert!(is_read_failure(1));
        assert!(is_read_failure(2));
        assert!(is_read_failure(3));
        assert!(!is_read_failure(4));
        assert!(!is_read_failure(8));
        assert!(!is_read_failure(64));
    }

    #[test]
    fn read_failure_bits_reject_json_with_bit_1() {
        let json = r#"{
            "smartctl": {
                "exit_status": 2,
                "messages": [{"string": "Smartctl open device: /dev/sda failed: Permission denied", "severity": "error"}]
            },
            "device": {"name": "/dev/sda"}
        }"#;
        let raw: RawOutput = serde_json::from_str(json).expect("raw");
        assert!(raw.has_permission_denied());
        assert_eq!(finish(raw), Err(SmartctlError::PermissionDenied));

        let json = r#"{
            "smartctl": {
                "exit_status": 2,
                "messages": [{"string": "Smartctl open device: /dev/sda failed: No such device", "severity": "error"}]
            },
            "device": {"name": "/dev/sda"}
        }"#;
        assert!(matches!(
            parse_disk_json(json),
            Err(SmartctlError::ReadFailed(_))
        ));
    }

    #[test]
    fn detects_permission_denied_in_messages() {
        let json = r#"{
            "smartctl": {
                "exit_status": 2,
                "messages": [{"string": "Smartctl open device: /dev/sda failed: Permission denied", "severity": "error"}]
            },
            "device": {"name": "/dev/sda"}
        }"#;
        let raw: RawOutput = serde_json::from_str(json).expect("raw");
        assert!(raw.has_permission_denied());
    }

    #[test]
    fn detects_unsupported_smart() {
        let json = r#"{
            "smartctl": {"exit_status": 0, "messages": []},
            "device": {"name": "/dev/sdb", "protocol": "ATA"},
            "smart_support": {"available": false, "enabled": false}
        }"#;
        assert_eq!(parse_disk_json(json), Err(SmartctlError::Unsupported));

        let json = r#"{
            "smartctl": {
                "exit_status": 0,
                "messages": [{"string": "SMART support is: Unavailable - device lacks SMART capability.", "severity": "information"}]
            },
            "device": {"name": "/dev/sdb", "protocol": "ATA"}
        }"#;
        assert_eq!(parse_disk_json(json), Err(SmartctlError::Unsupported));
    }

    #[test]
    fn missing_fields_stay_none() {
        let json = r#"{
            "smartctl": {"exit_status": 0},
            "device": {"name": "/dev/sdb", "protocol": "ATA"}
        }"#;
        let disk = parse_disk_json(json).expect("minimal disk");
        assert_eq!(disk.device, "/dev/sdb");
        assert_eq!(disk.model, None);
        assert_eq!(disk.smart_passed, None);
        assert_eq!(disk.temperature_c, None);
        assert_eq!(disk.power_on_hours, None);
        assert_eq!(disk.power_cycles, None);
        assert_eq!(disk.capacity_bytes, None);
        assert_eq!(disk.rotation_rate, None);
        assert!(disk.ata_attributes.is_empty());
        assert!(disk.nvme.is_none());
    }

    #[test]
    fn empty_when_failed_becomes_none() {
        let json = r#"{
            "smartctl": {"exit_status": 0},
            "device": {"name": "/dev/sda", "protocol": "ATA"},
            "ata_smart_attributes": {
                "table": [{
                    "id": 1,
                    "name": "Raw_Read_Error_Rate",
                    "value": 100,
                    "worst": 100,
                    "thresh": 50,
                    "when_failed": "",
                    "flags": {"prefailure": false},
                    "raw": {"value": 0, "string": "0"}
                }]
            }
        }"#;
        let disk = parse_disk_json(json).expect("disk");
        assert_eq!(disk.ata_attributes.len(), 1);
        assert_eq!(disk.ata_attributes[0].when_failed, None);
    }
}
