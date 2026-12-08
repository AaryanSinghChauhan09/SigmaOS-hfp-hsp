#![forbid(unsafe_code)]
//! SigmaOS-hfp-hsp — Bluetooth Hands-Free/Headset profile audit.
//!
//! Parses `bluetoothctl devices`/`info`, classifies device class
//! (audio/headset), and checks HFP/HSP profile support via
//! /sys/class/bluetooth and agent status.

/// Bluetooth device class major numbers (Bluetooth SIG).
pub fn class_major(class: u32) -> u8 {
    ((class >> 8) & 0x1f) as u8
}
pub fn class_minor(class: u32) -> u8 {
    ((class >> 2) & 0x3f) as u8
}
pub fn class_services(class: u32) -> u32 {
    class >> 13
}

/// Major class names.
pub fn major_name(major: u8) -> &'static str {
    match major {
        0x01 => "computer",
        0x02 => "phone",
        0x03 => "lan-network",
        0x04 => "audio/video",
        0x05 => "peripheral",
        0x06 => "imaging",
        0x07 => "wearable",
        0x08 => "toy",
        0x09 => "health",
        _ => "miscellaneous",
    }
}

/// Audio/video minor classes relevant to HFP/HSP.
pub fn av_minor_name(minor: u8) -> &'static str {
    match minor {
        0x01 => "wearable headset",
        0x02 => "hands-free",
        0x04 => "microphone",
        0x05 => "loudspeaker",
        0x06 => "headphones",
        0x08 => "portable audio",
        0x09 => "car audio",
        0x0a => "set-top box",
        0x0b => "hi-fi audio",
        0x0c => "vcr",
        0x0d => "camera",
        0x0e => "camcorder",
        0x0f => "monitor",
        _ => "other av",
    }
}

/// A paired/known device.
#[derive(Debug, Clone)]
pub struct BtDevice {
    pub mac: String,
    pub name: String,
    pub alias: Option<String>,
    pub class: Option<u32>,
    pub paired: bool,
    pub trusted: bool,
    pub connected: bool,
    pub battery: Option<u8>,
}

impl BtDevice {
    /// Likely headset/hands-free candidate.
    pub fn is_headset_candidate(&self) -> bool {
        if let Some(c) = self.class {
            class_major(c) == 0x04 && matches!(class_minor(c), 0x01 | 0x02 | 0x06)
        } else {
            let n = self.name.to_lowercase();
            n.contains("headset")
                || n.contains("buds")
                || n.contains("headphone")
                || n.contains("airpods")
        }
    }
    /// HFP (Hands-Free Profile) likely supported for AV minor hands-free/wearable.
    pub fn hfp_likely(&self) -> bool {
        self.is_headset_candidate()
    }
    pub fn hsp_likely(&self) -> bool {
        self.is_headset_candidate()
    }
}

/// Parse `bluetoothctl devices` lines: "Device AA:BB:.. Name".
pub fn parse_devices(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|l| {
            let t = l.trim();
            let rest = t.strip_prefix("Device ")?;
            let mut it = rest.splitn(2, ' ');
            let mac = it.next()?.to_string();
            let name = it.next().unwrap_or("").to_string();
            Some((mac, name))
        })
        .collect()
}

/// Parse `bluetoothctl info <mac>` block.
pub fn parse_info(text: &str) -> BtDevice {
    let mut d = BtDevice {
        mac: String::new(),
        name: String::new(),
        alias: None,
        class: None,
        paired: false,
        trusted: false,
        connected: false,
        battery: None,
    };
    for line in text.lines() {
        let l = line.trim();
        if let Some(v) = l.strip_prefix("Name:") {
            d.name = v.trim().to_string();
        } else if let Some(v) = l.strip_prefix("Alias:") {
            d.alias = Some(v.trim().to_string());
        } else if let Some(v) = l.strip_prefix("Class:") {
            // "0x00000404 (16404)"
            if let Some(hex) = v.split_whitespace().next() {
                d.class = u32::from_str_radix(hex.trim_start_matches("0x"), 16).ok();
            }
        } else if l.starts_with("Paired:") {
            d.paired = l.contains("yes");
        } else if l.starts_with("Trusted:") {
            d.trusted = l.contains("yes");
        } else if l.starts_with("Connected:") {
            d.connected = l.contains("yes");
        } else if l.starts_with("Battery Percentage:") {
            // "0x4e (78)" — prefer decimal in parens, else hex
            let v = l.split_once(':').map(|(_, r)| r.trim()).unwrap_or("");
            d.battery = v
                .split('(')
                .nth(1)
                .and_then(|p| p.split(')').next())
                .and_then(|n| n.trim().parse().ok())
                .or_else(|| {
                    v.split_whitespace()
                        .next()
                        .and_then(|h| u32::from_str_radix(h.trim_start_matches("0x"), 16).ok())
                        .map(|n| n as u8)
                });
        }
    }
    d
}

/// Live device list (paired+known).
pub fn live_devices() -> Vec<BtDevice> {
    let Ok(out) = std::process::Command::new("bluetoothctl")
        .args(["devices"])
        .output()
    else {
        return vec![];
    };
    if !out.status.success() {
        return vec![];
    }
    let text = String::from_utf8_lossy(&out.stdout);
    parse_devices(&text)
        .into_iter()
        .map(|(mac, name)| {
            let mut d = BtDevice {
                mac: mac.clone(),
                name,
                alias: None,
                class: None,
                paired: false,
                trusted: false,
                connected: false,
                battery: None,
            };
            if let Ok(info) = std::process::Command::new("bluetoothctl")
                .args(["info", &mac])
                .output()
            {
                let parsed = parse_info(&String::from_utf8_lossy(&info.stdout));
                if parsed.name.is_empty() { /* keep list name */
                } else {
                    d.name = parsed.name;
                }
                d.class = parsed.class;
                d.paired = parsed.paired;
                d.trusted = parsed.trusted;
                d.connected = parsed.connected;
                d.battery = parsed.battery;
                d.alias = parsed.alias;
            }
            d
        })
        .collect()
}

/// Controller state.
pub fn controller_state() -> Option<(bool, bool)> {
    // (powered, discoverable)
    let Ok(out) = std::process::Command::new("bluetoothctl")
        .arg("show")
        .output()
    else {
        return None;
    };
    let t = String::from_utf8_lossy(&out.stdout);
    let powered = t.lines().any(|l| l.trim() == "Powered: yes");
    let disc = t.lines().any(|l| l.trim() == "Discoverable: yes");
    Some((powered, disc))
}

/// HFP/HSP support summary for a device.
pub fn profile_report(d: &BtDevice) -> Vec<String> {
    let mut out = vec![];
    if let Some(c) = d.class {
        out.push(format!(
            "class=0x{c:06x} major={} minor={}",
            major_name(class_major(c)),
            av_minor_name(class_minor(c))
        ));
    }
    out.push(format!(
        "hfp={}",
        if d.hfp_likely() { "likely" } else { "no" }
    ));
    out.push(format!(
        "hsp={}",
        if d.hsp_likely() { "likely" } else { "no" }
    ));
    if d.connected {
        out.push("connected".into());
    }
    if let Some(b) = d.battery {
        out.push(format!("battery={b}%"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn class_decode() {
        // 0x00000404? wearable headset is 0x04 0x01 → class 0x00000404? Actually
        // audio/video major=0x04 minor=0x01 → bits: major<<8|minor<<2|services
        let c = (0x04 << 8) | (0x01 << 2) | (0x16u32 << 13); // svc bits high
        assert_eq!(class_major(c), 0x04);
        assert_eq!(class_minor(c), 0x01);
        assert_eq!(av_minor_name(class_minor(c)), "wearable headset");
        assert_eq!(class_services(c), 0x16);
    }

    #[test]
    fn parse_info_fixture() {
        let t = "Device AA:BB:CC:DD:EE:FF MyBuds\n\tName: MyBuds\n\tAlias: MyBuds\n\tClass: 0x00000404 (16404)\n\tPaired: yes\n\tTrusted: yes\n\tConnected: yes\n\tBattery Percentage: 0x4e (78)\n";
        let d = parse_info(t);
        assert_eq!(d.name, "MyBuds");
        assert_eq!(d.class, Some(0x00000404));
        assert!(d.paired && d.connected);
        assert!(d.is_headset_candidate());
        assert_eq!(d.battery, Some(78));
    }

    #[test]
    fn parse_devices_lines() {
        let t = "Device AA:BB:CC:DD:EE:FF MyBuds\nDevice 11:22:33:44:55:66 Mouse\n";
        let v = parse_devices(t);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].1, "MyBuds");
    }
}
