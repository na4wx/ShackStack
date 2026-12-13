//! The computer's battery, as the operating system reports it: `pmset` on
//! macOS and `/sys/class/power_supply` on Linux. Elsewhere it is unavailable.

/// Percent charge, and whether the computer is running from the battery.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Battery {
    pub percent: Option<u8>,
    pub on_battery: Option<bool>,
}

/// Reads `pmset -g batt`. `None` when there is no battery.
pub fn parse_pmset(text: &str) -> Option<Battery> {
    let line = text.lines().find(|l| l.contains("InternalBattery"))?;
    let percent = line.split('%').next()?.rsplit(|c: char| !c.is_ascii_digit()).next()?.parse().ok();
    let on_battery = if text.contains("'Battery Power'") {
        Some(true)
    } else {
        text.contains("'AC Power'").then_some(false)
    };
    Some(Battery { percent: percent.filter(|p| *p <= 100), on_battery })
}

/// The `capacity` and `status` files of a Linux battery.
pub fn parse_sysfs(capacity: &str, status: &str) -> Battery {
    Battery {
        percent: capacity.trim().parse().ok().filter(|p| *p <= 100),
        on_battery: match status.trim() {
            "Discharging" => Some(true),
            "Charging" | "Full" | "Not charging" => Some(false),
            _ => None,
        },
    }
}

#[cfg(target_os = "macos")]
pub fn read() -> Option<Battery> {
    let out = std::process::Command::new("/usr/bin/pmset").args(["-g", "batt"]).output().ok()?;
    parse_pmset(&String::from_utf8_lossy(&out.stdout))
}

#[cfg(target_os = "linux")]
pub fn read() -> Option<Battery> {
    let supplies = std::fs::read_dir("/sys/class/power_supply").ok()?;
    supplies.flatten().find_map(|entry| {
        let file = |name: &str| std::fs::read_to_string(entry.path().join(name)).unwrap_or_default();
        // Peripherals report "Device" scope; only the system's battery counts.
        (file("type").trim() == "Battery" && file("scope").trim() != "Device")
            .then(|| parse_sysfs(&file("capacity"), &file("status")))
    })
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn read() -> Option<Battery> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_the_system_says_and_nothing_else() {
        let mac = "Now drawing from 'Battery Power'\n -InternalBattery-0 (id=1)\t18%; discharging; 1:02 remaining\n";
        assert_eq!(parse_pmset(mac), Some(Battery { percent: Some(18), on_battery: Some(true) }));
        assert_eq!(parse_pmset("Now drawing from 'AC Power'\n"), None);
        assert_eq!(parse_sysfs("101\n", "Unknown\n"), Battery { percent: None, on_battery: None });
        assert_eq!(parse_sysfs("55\n", "Full\n"), Battery { percent: Some(55), on_battery: Some(false) });
    }
}
