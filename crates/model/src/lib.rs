//! Plain data types shared between the backend and the UI host.

/// One disk as reported by `smartctl --json --scan`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScannedDisk {
    pub device: String,
}

/// Everything CrabDisk shows about one disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Disk {
    pub device: String,
    pub model: Option<String>,
    pub serial: Option<String>,
    pub firmware: Option<String>,
    pub capacity_bytes: Option<u64>,
    pub protocol: Option<String>,
    /// ATA rotation rate: `0` means SSD, a positive number means RPM.
    pub rotation_rate: Option<u64>,
    pub power_on_hours: Option<u64>,
    pub power_cycles: Option<u64>,
    pub temperature_c: Option<i64>,
    /// `smart_status.passed`; `None` when the field is missing.
    pub smart_passed: Option<bool>,
    pub ata_attributes: Vec<AtaAttribute>,
    pub nvme: Option<NvmeHealth>,
}

/// One row of `ata_smart_attributes.table`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AtaAttribute {
    pub id: u32,
    pub name: String,
    pub value: Option<i64>,
    pub worst: Option<i64>,
    pub threshold: Option<i64>,
    pub raw: Option<u64>,
    pub raw_text: Option<String>,
    pub when_failed: Option<String>,
    pub prefailure: bool,
}

/// The parts of `nvme_smart_health_information_log` CrabDisk cares about,
/// plus every numeric field in the log for the table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NvmeHealth {
    pub critical_warning: Option<u64>,
    pub media_errors: Option<u64>,
    pub percentage_used: Option<u64>,
    pub fields: Vec<NvmeField>,
}

/// One numeric field from the NVMe health log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NvmeField {
    pub name: String,
    pub value: u64,
}
