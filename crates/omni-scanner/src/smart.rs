//! Reading and interpreting SMART data.
//!
//! `smartctl` is the standard way to ask a drive about itself on Linux, and the
//! only portable one. It is an OS utility, not a cloud dependency: when it is
//! missing the scanner says so and reports `Unknown` health.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::process::Command;

/// One SMART attribute row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Attribute {
    pub id: u64,
    pub name: String,
    /// Normalised value (100 = new, falling as the drive wears).
    pub value: u64,
    pub worst: u64,
    pub threshold: u64,
    pub raw: u64,
    /// The drive itself says this attribute has crossed its threshold.
    pub failing: bool,
}

/// Everything worth knowing about one drive.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SmartInfo {
    pub model: Option<String>,
    pub serial: Option<String>,
    pub firmware: Option<String>,
    /// "ata", "nvme", "scsi"…
    pub protocol: Option<String>,
    pub capacity: u64,
    pub temperature_c: Option<i64>,
    /// Highest recorded temperature, for a drive that reports it.
    pub max_temperature_c: Option<i64>,
    pub power_on_hours: Option<u64>,
    /// The drive's own overall verdict, when it gives one.
    pub passed: Option<bool>,
    pub reallocated: Option<u64>,
    pub pending: Option<u64>,
    pub uncorrectable: Option<u64>,
    pub crc_errors: Option<u64>,
    /// NVMe wear: percentage of design life consumed.
    pub wear_level: Option<u64>,
    /// NVMe percentage used, mirroring wear_level for ATA.
    pub percentage_used: Option<u64>,
    pub attributes: Vec<Attribute>,
    /// True when a real reply was parsed. False means SMART is unavailable.
    pub available: bool,
}

impl SmartInfo {
    /// A drive whose raw counters show trouble, whatever the overall verdict says.
    pub fn counters_bad(&self) -> bool {
        self.reallocated.unwrap_or(0) > 0
            || self.pending.unwrap_or(0) > 0
            || self.uncorrectable.unwrap_or(0) > 0
    }

    /// Attribute 187/199 style CRC errors suggest a cable or backplane problem
    /// rather than the drive dying — a useful distinction to report.
    pub fn cable_suspect(&self) -> bool {
        self.crc_errors.unwrap_or(0) > 0 && self.reallocated.unwrap_or(0) == 0
    }

    pub fn failing_attributes(&self) -> Vec<&Attribute> {
        self.attributes.iter().filter(|a| a.failing).collect()
    }
}

/// Parse the JSON that `smartctl -j -a` emits.
///
/// Handles both the ATA shape (`ata_smart_attributes.table`) and the NVMe shape
/// (`nvme_smart_health_information_log`), because the two are different documents.
pub fn parse_smart_json(txt: &str) -> SmartInfo {
    let v: serde_json::Value = match serde_json::from_str(txt) {
        Ok(v) => v,
        Err(_) => return SmartInfo::default(),
    };
    let mut s = SmartInfo {
        available: true,
        model: v["model_name"].as_str().map(|x| x.to_string()),
        serial: v["serial_number"].as_str().map(|x| x.to_string()),
        firmware: v["firmware_version"].as_str().map(|x| x.to_string()),
        protocol: v["device"]["protocol"].as_str().map(|x| x.to_string()),
        capacity: v["user_capacity"]["bytes"].as_u64().unwrap_or(0),
        temperature_c: v["temperature"]["current"].as_i64(),
        passed: v["smart_status"]["passed"].as_bool(),
        ..Default::default()
    };

    // ATA attributes.
    if let Some(rows) = v["ata_smart_attributes"]["table"].as_array() {
        for row in rows {
            let id = row["id"].as_u64().unwrap_or(0);
            let name = row["name"].as_str().unwrap_or("").to_string();
            // `raw.value` is 0 for many attributes whose real number lives in
            // `raw.string` ("5678h+00m"), so the string is the better source
            // whenever the number is zero.
            let numeric = row["raw"]["value"].as_u64().unwrap_or(0);
            // "5678h+00m" and "3 (05 00 00)" both start with the number.
            let from_string = row["raw"]["string"].as_str().and_then(|s| {
                let digits: String = s.trim_start().chars().take_while(|c| c.is_ascii_digit()).collect();
                digits.parse::<u64>().ok()
            });
            let raw = if numeric > 0 {
                numeric
            } else {
                from_string.unwrap_or(numeric)
            };
            let failing = row["when_failed"].as_str().map(|w| !w.is_empty()).unwrap_or(false);
            let attr = Attribute {
                id,
                name: name.clone(),
                value: row["value"].as_u64().unwrap_or(0),
                worst: row["worst"].as_u64().unwrap_or(0),
                threshold: row["thresh"].as_u64().unwrap_or(0),
                raw,
                failing,
            };
            // Map the well-known ids to first-class fields.
            match id {
                5 => s.reallocated = Some(raw),
                9 => s.power_on_hours = Some(raw),
                0 if name.contains("power_on") => s.power_on_hours = Some(raw),
                194 => {
                    if s.temperature_c.is_none() {
                        s.temperature_c = Some(raw as i64);
                    }
                }
                197 => s.pending = Some(raw),
                198 => s.uncorrectable = Some(raw),
                199 => s.crc_errors = Some(raw),
                _ => {}
            }
            s.attributes.push(attr);
        }
    }

    // NVMe health log.
    if let Some(n) = v["nvme_smart_health_information_log"].as_object() {
        s.protocol = Some("nvme".into());
        if s.temperature_c.is_none() {
            s.temperature_c = n.get("temperature").and_then(|x| x.as_i64());
        }
        s.max_temperature_c = n.get("temperature_sensors").and_then(|t| {
            t.as_array()
                .and_then(|a| a.iter().filter_map(|x| x.as_i64()).max())
        });
        s.power_on_hours = s
            .power_on_hours
            .or_else(|| n.get("power_on_hours").and_then(|x| x.as_u64()));
        s.percentage_used = n.get("percentage_used").and_then(|x| x.as_u64());
        s.wear_level = s.percentage_used;
        s.uncorrectable = n
            .get("media_errors")
            .and_then(|x| x.as_u64())
            .or(s.uncorrectable);
        s.crc_errors = n
            .get("num_err_log_entries")
            .and_then(|x| x.as_u64())
            .or(s.crc_errors);
    }

    s
}

/// Where `smartctl` lives, if it does.
pub fn smartctl_bin() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("OMNIDRIVE_SMARTCTL") {
        let p = PathBuf::from(p);
        if p.is_file() {
            return Some(p);
        }
    }
    for dir in ["/usr/sbin", "/sbin", "/usr/bin", "/bin", "/usr/local/sbin", "/opt/homebrew/sbin"] {
        let p = PathBuf::from(dir).join("smartctl");
        if p.is_file() {
            return Some(p);
        }
    }
    which("smartctl")
}

fn which(bin: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|d| d.join(bin))
        .find(|p| p.is_file())
}

pub fn smartctl_available() -> bool {
    smartctl_bin().is_some()
}

/// Read SMART for a device. Returns `SmartInfo::default()` (available = false)
/// when smartctl is missing or the drive does not answer.
pub fn read_smart(device: &str) -> SmartInfo {
    let Some(bin) = smartctl_bin() else {
        return SmartInfo::default();
    };
    match Command::new(bin).args(["-j", "-a", device]).output() {
        Ok(out) => {
            let text = String::from_utf8_lossy(&out.stdout);
            if text.trim().is_empty() {
                SmartInfo::default()
            } else {
                parse_smart_json(&text)
            }
        }
        Err(_) => SmartInfo::default(),
    }
}

/// List candidate devices, for a UI that offers "check this disk".
pub fn list_devices() -> Vec<String> {
    let mut out = Vec::new();
    // Linux: /dev/sd*, /dev/nvme*n1, /dev/vd*
    for dir in ["/dev"] {
        let Ok(rd) = std::fs::read_dir(dir) else { continue };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            let looks_like_disk = (name.starts_with("sd") && name.len() == 3 && !name.ends_with('a') == false
                || (name.starts_with("sd") && name.len() == 3))
                || (name.starts_with("nvme") && name.ends_with("n1"))
                || (name.starts_with("vd") && name.len() == 3)
                || (name.starts_with("hd") && name.len() == 3);
            if looks_like_disk {
                out.push(format!("/dev/{name}"));
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const ATA: &str = r#"{
      "device": {"protocol": "ATA"},
      "model_name": "Samsung SSD 990 PRO 2TB",
      "serial_number": "S7KHNJ0W123456",
      "firmware_version": "4B2QJXD7",
      "user_capacity": {"bytes": 2000398934016},
      "smart_status": {"passed": true},
      "temperature": {"current": 41},
      "ata_smart_attributes": {"table": [
        {"id": 5, "name": "Reallocated_Sector_Ct", "value": 100, "worst": 100, "thresh": 10, "raw": {"value": 0}},
        {"id": 9, "name": "Power_On_Hours", "value": 99, "worst": 99, "thresh": 0, "raw": {"value": 1234, "string": "1234h+00m"}},
        {"id": 194, "name": "Temperature_Celsius", "value": 59, "worst": 41, "thresh": 0, "raw": {"value": 41}},
        {"id": 197, "name": "Current_Pending_Sector", "value": 100, "worst": 100, "thresh": 0, "raw": {"value": 0}},
        {"id": 198, "name": "Offline_Uncorrectable", "value": 100, "worst": 100, "thresh": 0, "raw": {"value": 0}},
        {"id": 199, "name": "UDMA_CRC_Error_Count", "value": 200, "worst": 200, "thresh": 0, "raw": {"value": 3}}
      ]}
    }"#;

    const NVME: &str = r#"{
      "device": {"protocol": "NVMe"},
      "model_name": "WD_BLACK SN850X",
      "serial_number": "SN123",
      "user_capacity": {"bytes": 1000204886016},
      "smart_status": {"passed": true},
      "nvme_smart_health_information_log": {
        "temperature": 38,
        "temperature_sensors": [38, 42],
        "power_on_hours": 900,
        "percentage_used": 4,
        "media_errors": 0,
        "num_err_log_entries": 12
      }
    }"#;

    const FAILING: &str = r#"{
      "model_name": "Old HDD",
      "smart_status": {"passed": false},
      "temperature": {"current": 55},
      "ata_smart_attributes": {"table": [
        {"id": 5, "name": "Reallocated_Sector_Ct", "value": 12, "worst": 12, "thresh": 10,
         "raw": {"value": 248}, "when_failed": "now"},
        {"id": 197, "name": "Current_Pending_Sector", "value": 90, "worst": 90, "thresh": 0, "raw": {"value": 16}}
      ]}
    }"#;

    #[test]
    fn parses_an_ata_drive() {
        let s = parse_smart_json(ATA);
        assert!(s.available);
        assert_eq!(s.model.as_deref(), Some("Samsung SSD 990 PRO 2TB"));
        assert_eq!(s.serial.as_deref(), Some("S7KHNJ0W123456"));
        assert_eq!(s.temperature_c, Some(41));
        assert_eq!(s.power_on_hours, Some(1234));
        assert_eq!(s.passed, Some(true));
        assert_eq!(s.reallocated, Some(0));
        assert_eq!(s.pending, Some(0));
        assert_eq!(s.crc_errors, Some(3));
        assert_eq!(s.attributes.len(), 6);
        assert!(!s.counters_bad());
        assert!(s.cable_suspect(), "CRC errors alone suggest a cable");
    }

    #[test]
    fn parses_an_nvme_drive() {
        let s = parse_smart_json(NVME);
        assert!(s.available);
        assert_eq!(s.protocol.as_deref(), Some("nvme"));
        assert_eq!(s.temperature_c, Some(38));
        assert_eq!(s.max_temperature_c, Some(42));
        assert_eq!(s.power_on_hours, Some(900));
        assert_eq!(s.wear_level, Some(4));
        assert_eq!(s.uncorrectable, Some(0));
    }

    #[test]
    fn a_failing_drive_is_recognised() {
        let s = parse_smart_json(FAILING);
        assert_eq!(s.passed, Some(false));
        assert_eq!(s.reallocated, Some(248));
        assert_eq!(s.pending, Some(16));
        assert!(s.counters_bad());
        assert_eq!(s.failing_attributes().len(), 1);
        assert_eq!(s.failing_attributes()[0].name, "Reallocated_Sector_Ct");
    }

    #[test]
    fn garbage_input_means_unavailable_not_healthy() {
        let s = parse_smart_json("not json");
        assert!(!s.available);
        assert_eq!(s.passed, None, "must not claim the disk is fine");
    }

    #[test]
    fn a_drive_without_nvme_or_ata_blocks_still_parses() {
        let s = parse_smart_json(r#"{"model_name":"X"}"#);
        assert!(s.available);
        assert_eq!(s.model.as_deref(), Some("X"));
        assert!(s.attributes.is_empty());
    }

    #[test]
    fn raw_string_values_are_parsed() {
        let json = r#"{"ata_smart_attributes":{"table":[
            {"id":9,"name":"Power_On_Hours","value":99,"worst":99,"thresh":0,"raw":{"value":0,"string":"5678h+00m"}}
        ]}}"#;
        let s = parse_smart_json(json);
        assert_eq!(s.power_on_hours, Some(5678));
    }

    #[test]
    fn cable_suspect_needs_no_reallocations() {
        let mut s = SmartInfo {
            crc_errors: Some(5),
            reallocated: Some(0),
            ..Default::default()
        };
        assert!(s.cable_suspect());
        s.reallocated = Some(2);
        assert!(!s.cable_suspect(), "reallocations point at the drive, not the cable");
    }

    #[test]
    fn availability_is_answered_not_assumed() {
        // Either outcome is fine; the point is that it never panics.
        let _ = smartctl_available();
        let info = read_smart("/dev/definitely-not-a-device");
        if !smartctl_available() {
            assert!(!info.available);
        }
    }

    #[test]
    fn device_listing_never_panics() {
        let _ = list_devices();
    }
}
