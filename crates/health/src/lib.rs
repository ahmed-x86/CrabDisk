//! Pure health assessment: `model::Disk` in, status + ready-to-show reason out.

use std::fmt;

use model::Disk;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Good,
    Caution,
    Bad,
    Unknown,
}

/// Why a disk got its status. The app turns this into text in the user's
/// language; `Display` gives the English text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reason {
    NoSmartStatus,
    SmartFailed,
    NvmeCriticalWarning(u64),
    AttrAtThreshold {
        name: String,
        id: u32,
        value: i64,
        threshold: i64,
    },
    AttrWhenFailed {
        name: String,
        id: u32,
        when_failed: String,
    },
    AttrRaw {
        name: String,
        id: u32,
        raw: u64,
    },
    NvmeMediaErrors(u64),
    NvmePercentageUsed(u64),
    AllPassed,
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoSmartStatus => write!(f, "SMART status is not reported by this disk."),
            Self::SmartFailed => {
                write!(f, "SMART overall-health self-assessment test failed.")
            }
            Self::NvmeCriticalWarning(warning) => {
                write!(f, "NVMe critical warning is set ({warning}).")
            }
            Self::AttrAtThreshold {
                name,
                id,
                value,
                threshold,
            } => write!(
                f,
                "Attribute {name} (ID {id}) is at or below its threshold ({value} <= {threshold})."
            ),
            Self::AttrWhenFailed {
                name,
                id,
                when_failed,
            } => write!(f, "Attribute {name} (ID {id}) reports: {when_failed}."),
            Self::AttrRaw { name, id, raw } => {
                write!(f, "Attribute {name} (ID {id}) raw value is {raw}.")
            }
            Self::NvmeMediaErrors(errors) => {
                write!(f, "NVMe media errors reported: {errors}.")
            }
            Self::NvmePercentageUsed(used) => {
                write!(f, "NVMe percentage used is {used}%.")
            }
            Self::AllPassed => write!(f, "All SMART checks passed."),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Assessment {
    pub status: Status,
    pub reason: Reason,
}

/// Assesses disk health. Rules are checked in order; the first match wins.
pub fn assess(disk: &Disk) -> Assessment {
    let Some(passed) = disk.smart_passed else {
        return result(Status::Unknown, Reason::NoSmartStatus);
    };

    if !passed {
        return result(Status::Bad, Reason::SmartFailed);
    }

    if let Some(nvme) = &disk.nvme {
        if let Some(warning) = nvme.critical_warning.filter(|w| *w != 0) {
            return result(Status::Bad, Reason::NvmeCriticalWarning(warning));
        }
    }

    if let Some(attr) = disk.ata_attributes.iter().find(|attr| {
        attr.prefailure
            && matches!(
                (attr.threshold, attr.value),
                (Some(threshold), Some(value)) if threshold > 0 && value <= threshold
            )
    }) {
        return result(
            Status::Bad,
            Reason::AttrAtThreshold {
                name: attr.name.clone(),
                id: attr.id,
                value: attr.value.unwrap_or_default(),
                threshold: attr.threshold.unwrap_or_default(),
            },
        );
    }

    if let Some(attr) = disk
        .ata_attributes
        .iter()
        .find(|attr| attr.when_failed.as_deref().is_some_and(|s| !s.is_empty()))
    {
        let when_failed = attr.when_failed.as_deref().unwrap_or_default().trim();
        return result(
            Status::Caution,
            Reason::AttrWhenFailed {
                name: attr.name.clone(),
                id: attr.id,
                when_failed: when_failed.to_string(),
            },
        );
    }

    if let Some(attr) = disk
        .ata_attributes
        .iter()
        .find(|attr| is_watched_ata_id(attr.id) && attr.raw.is_some_and(|raw| raw > 0))
    {
        return result(
            Status::Caution,
            Reason::AttrRaw {
                name: attr.name.clone(),
                id: attr.id,
                raw: attr.raw.unwrap_or_default(),
            },
        );
    }

    if let Some(nvme) = &disk.nvme {
        if let Some(errors) = nvme.media_errors.filter(|e| *e > 0) {
            return result(Status::Caution, Reason::NvmeMediaErrors(errors));
        }
        if let Some(used) = nvme.percentage_used.filter(|p| *p >= 90) {
            return result(Status::Caution, Reason::NvmePercentageUsed(used));
        }
    }

    result(Status::Good, Reason::AllPassed)
}

fn is_watched_ata_id(id: u32) -> bool {
    matches!(id, 5 | 196 | 197 | 198)
}

fn result(status: Status, reason: Reason) -> Assessment {
    Assessment { status, reason }
}

#[cfg(test)]
mod tests {
    use super::*;
    use model::{AtaAttribute, NvmeField, NvmeHealth};

    fn base_disk() -> Disk {
        Disk {
            device: "/dev/sda".to_string(),
            model: None,
            serial: None,
            firmware: None,
            capacity_bytes: None,
            protocol: None,
            rotation_rate: None,
            power_on_hours: None,
            power_cycles: None,
            temperature_c: None,
            smart_passed: Some(true),
            ata_attributes: Vec::new(),
            nvme: None,
        }
    }

    fn attr(
        id: u32,
        name: &str,
        value: Option<i64>,
        threshold: Option<i64>,
        raw: Option<u64>,
        when_failed: Option<&str>,
        prefailure: bool,
    ) -> AtaAttribute {
        AtaAttribute {
            id,
            name: name.to_string(),
            value,
            worst: value,
            threshold,
            raw,
            raw_text: raw.map(|r| r.to_string()),
            when_failed: when_failed.map(str::to_string),
            prefailure,
        }
    }

    fn nvme(
        critical_warning: Option<u64>,
        media_errors: Option<u64>,
        used: Option<u64>,
    ) -> NvmeHealth {
        NvmeHealth {
            critical_warning,
            media_errors,
            percentage_used: used,
            fields: Vec::<NvmeField>::new(),
        }
    }

    #[test]
    fn unknown_when_smart_status_missing() {
        let disk = base_disk();
        let disk = Disk {
            smart_passed: None,
            ..disk
        };
        let assessment = assess(&disk);
        assert_eq!(assessment.status, Status::Unknown);
    }

    #[test]
    fn unknown_wins_over_other_findings() {
        let mut disk = base_disk();
        disk.smart_passed = None;
        disk.ata_attributes = vec![attr(
            5,
            "Reallocated_Sector_Ct",
            Some(100),
            Some(50),
            Some(1),
            Some("FAILING_NOW"),
            true,
        )];
        disk.nvme = Some(nvme(Some(1), Some(1), Some(95)));
        assert_eq!(assess(&disk).status, Status::Unknown);
    }

    #[test]
    fn bad_when_smart_status_failed() {
        let mut disk = base_disk();
        disk.smart_passed = Some(false);
        let assessment = assess(&disk);
        assert_eq!(assessment.status, Status::Bad);
        assert!(assessment.reason.to_string().contains("failed"));
    }

    #[test]
    fn bad_when_nvme_critical_warning_set() {
        let mut disk = base_disk();
        disk.nvme = Some(nvme(Some(2), Some(0), Some(1)));
        let assessment = assess(&disk);
        assert_eq!(assessment.status, Status::Bad);
        assert!(assessment.reason.to_string().contains("critical warning"));
    }

    #[test]
    fn zero_critical_warning_is_fine() {
        let mut disk = base_disk();
        disk.nvme = Some(nvme(Some(0), Some(0), Some(1)));
        assert_eq!(assess(&disk).status, Status::Good);
    }

    #[test]
    fn bad_when_prefailure_value_at_threshold() {
        let mut disk = base_disk();
        disk.ata_attributes = vec![attr(
            161,
            "Unknown_Attribute",
            Some(50),
            Some(50),
            Some(0),
            None,
            true,
        )];
        let assessment = assess(&disk);
        assert_eq!(assessment.status, Status::Bad);
        assert!(assessment.reason.to_string().contains("threshold"));
    }

    #[test]
    fn bad_when_prefailure_value_below_threshold() {
        let mut disk = base_disk();
        disk.ata_attributes = vec![attr(
            5,
            "Reallocated_Sector_Ct",
            Some(10),
            Some(50),
            Some(0),
            None,
            true,
        )];
        assert_eq!(assess(&disk).status, Status::Bad);
    }

    #[test]
    fn prefailure_above_threshold_is_good() {
        let mut disk = base_disk();
        disk.ata_attributes = vec![attr(
            161,
            "Unknown_Attribute",
            Some(100),
            Some(50),
            Some(0),
            None,
            true,
        )];
        assert_eq!(assess(&disk).status, Status::Good);
    }

    #[test]
    fn prefailure_with_zero_threshold_is_ignored() {
        let mut disk = base_disk();
        disk.ata_attributes = vec![attr(
            5,
            "Reallocated_Sector_Ct",
            Some(0),
            Some(0),
            Some(0),
            None,
            true,
        )];
        assert_eq!(assess(&disk).status, Status::Good);
    }

    #[test]
    fn non_prefailure_at_threshold_is_not_bad() {
        let mut disk = base_disk();
        disk.ata_attributes = vec![attr(
            5,
            "Reallocated_Sector_Ct",
            Some(10),
            Some(50),
            Some(0),
            None,
            false,
        )];
        assert_eq!(assess(&disk).status, Status::Good);
    }

    #[test]
    fn caution_when_when_failed_is_non_empty() {
        let mut disk = base_disk();
        disk.ata_attributes = vec![attr(
            5,
            "Reallocated_Sector_Ct",
            Some(100),
            Some(50),
            Some(0),
            Some("In_the_past"),
            false,
        )];
        let assessment = assess(&disk);
        assert_eq!(assessment.status, Status::Caution);
        assert!(assessment.reason.to_string().contains("In_the_past"));
    }

    #[test]
    fn empty_when_failed_is_ignored() {
        let mut disk = base_disk();
        disk.ata_attributes = vec![attr(
            5,
            "Reallocated_Sector_Ct",
            Some(100),
            Some(50),
            Some(0),
            Some(""),
            false,
        )];
        assert_eq!(assess(&disk).status, Status::Good);
    }

    #[test]
    fn caution_for_watched_ata_ids_with_raw_above_zero() {
        for id in [5, 196, 197, 198] {
            let mut disk = base_disk();
            disk.ata_attributes = vec![attr(
                id,
                "Watched",
                Some(100),
                Some(50),
                Some(1),
                None,
                false,
            )];
            let assessment = assess(&disk);
            assert_eq!(assessment.status, Status::Caution, "id {id}");
            assert!(assessment.reason.to_string().contains(&format!("ID {id}")));
        }
    }

    #[test]
    fn zero_raw_for_watched_ids_is_good() {
        let mut disk = base_disk();
        for id in [5, 196, 197, 198] {
            disk.ata_attributes.push(attr(
                id,
                "Watched",
                Some(100),
                Some(50),
                Some(0),
                None,
                false,
            ));
        }
        assert_eq!(assess(&disk).status, Status::Good);
    }

    #[test]
    fn large_raw_value_for_other_ids_is_good() {
        let mut disk = base_disk();
        disk.ata_attributes = vec![
            attr(
                181,
                "Program_Fail_Cnt_Total",
                Some(100),
                Some(50),
                Some(999_999),
                None,
                false,
            ),
            attr(
                199,
                "UDMA_CRC_Error_Count",
                Some(100),
                Some(50),
                Some(131),
                None,
                false,
            ),
        ];
        assert_eq!(assess(&disk).status, Status::Good);
    }

    #[test]
    fn caution_for_nvme_media_errors() {
        let mut disk = base_disk();
        disk.nvme = Some(nvme(Some(0), Some(3), Some(1)));
        let assessment = assess(&disk);
        assert_eq!(assessment.status, Status::Caution);
        assert!(assessment.reason.to_string().contains("media errors"));
    }

    #[test]
    fn caution_for_percentage_used_at_90() {
        let mut disk = base_disk();
        disk.nvme = Some(nvme(Some(0), Some(0), Some(90)));
        let assessment = assess(&disk);
        assert_eq!(assessment.status, Status::Caution);
        assert!(assessment.reason.to_string().contains("90%"));
    }

    #[test]
    fn percentage_used_below_90_is_good() {
        let mut disk = base_disk();
        disk.nvme = Some(nvme(Some(0), Some(0), Some(89)));
        assert_eq!(assess(&disk).status, Status::Good);
    }

    #[test]
    fn missing_nvme_fields_do_not_trigger() {
        let mut disk = base_disk();
        disk.nvme = Some(nvme(None, None, None));
        assert_eq!(assess(&disk).status, Status::Good);
    }

    #[test]
    fn bad_wins_over_caution() {
        let mut disk = base_disk();
        disk.ata_attributes = vec![attr(
            5,
            "Reallocated_Sector_Ct",
            Some(100),
            Some(50),
            Some(0),
            Some("FAILING_NOW"),
            false,
        )];
        disk.nvme = Some(nvme(Some(0), Some(5), Some(95)));
        assert_eq!(assess(&disk).status, Status::Caution);

        disk.ata_attributes[0].prefailure = true;
        disk.ata_attributes[0].value = Some(50);
        disk.ata_attributes[0].threshold = Some(50);
        assert_eq!(assess(&disk).status, Status::Bad);
        assert!(assess(&disk).reason.to_string().contains("threshold"));
    }

    #[test]
    fn when_failed_wins_over_raw_value() {
        let mut disk = base_disk();
        disk.ata_attributes = vec![attr(
            5,
            "Reallocated_Sector_Ct",
            Some(100),
            Some(50),
            Some(4),
            Some("FAILING_NOW"),
            false,
        )];
        let assessment = assess(&disk);
        assert_eq!(assessment.status, Status::Caution);
        assert!(assessment.reason.to_string().contains("FAILING_NOW"));
    }

    #[test]
    fn good_when_nothing_matches() {
        let disk = base_disk();
        let assessment = assess(&disk);
        assert_eq!(assessment.status, Status::Good);
        assert_eq!(assessment.reason, Reason::AllPassed);
    }
}
