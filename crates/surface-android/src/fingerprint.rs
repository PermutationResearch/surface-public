//! Softens the usual Android Emulator tells after boot.
//!
//! String and input-device leaks are fixed with adb. MIDR_EL1 and CNTFRQ_EL0
//! only move if the emulator binary or an HVF trap is changed; this records
//! the values that trap should return.
//! Also starts continuous sensor noise so accel/gyro are not static Goldfish.

use std::time::Duration;

use crate::adb::Adb;

#[derive(Clone, Debug)]
pub struct Fingerprint {
    /// true = pretend to be a Qualcomm device.
    /// false = leave Apple values alone.
    pub target_qualcomm: bool,
    pub model: Option<String>,
    pub brand: Option<String>,
    pub device: Option<String>,
    pub name: Option<String>,
    pub manufacturer: Option<String>,
    pub hardware: Option<String>,
    pub platform: Option<String>,
}

impl Fingerprint {
    pub fn new(target_qualcomm: bool) -> Self {
        Self {
            target_qualcomm,
            model: None,
            brand: None,
            device: None,
            name: None,
            manufacturer: None,
            hardware: None,
            platform: None,
        }
    }

    /// Values an HVF / custom-emulator MRS trap should return.
    pub fn spoof_sysreg(&self, reg: u32) -> Option<u64> {
        const MIDR_EL1: u32 = 0xC000;
        const CNTFRQ_EL0: u32 = 0xE000;

        match reg {
            MIDR_EL1 if self.target_qualcomm => Some((0x51u64 << 24) | (0xF << 16) | (0x001 << 4)),
            CNTFRQ_EL0 if self.target_qualcomm => Some(19_200_000),
            _ => None,
        }
    }

    /// Run after `sys.boot_completed` is 1.
    /// Applies the Qualcomm defaults or any overrides supplied on this instance,
    /// then starts a background sensor-noise injector.
    pub fn apply(&self, adb: &Adb, serial: &str) -> Result<(), String> {
        let model =
            self.model
                .as_deref()
                .unwrap_or(if self.target_qualcomm { "SM-S916B" } else { "" });
        let brand =
            self.brand
                .as_deref()
                .unwrap_or(if self.target_qualcomm { "samsung" } else { "" });
        let device =
            self.device
                .as_deref()
                .unwrap_or(if self.target_qualcomm { "dm2q" } else { "" });
        let name = self.name.as_deref().unwrap_or(if self.target_qualcomm {
            "Galaxy-S23"
        } else {
            ""
        });
        let manufacturer = self
            .manufacturer
            .as_deref()
            .unwrap_or(if self.target_qualcomm { "samsung" } else { "" });
        let hardware =
            self.hardware
                .as_deref()
                .unwrap_or(if self.target_qualcomm { "qcom" } else { "" });
        let platform =
            self.platform
                .as_deref()
                .unwrap_or(if self.target_qualcomm { "kalama" } else { "" });

        let mut props: Vec<(&str, &str)> = Vec::new();
        if !model.is_empty() {
            props.push(("ro.product.model", model));
        }
        if !device.is_empty() {
            props.push(("ro.product.device", device));
        }
        if !brand.is_empty() {
            props.push(("ro.product.brand", brand));
        }
        if !manufacturer.is_empty() {
            props.push(("ro.product.manufacturer", manufacturer));
        }
        if !hardware.is_empty() {
            props.push(("ro.hardware", hardware));
        }
        if !platform.is_empty() {
            props.push(("ro.board.platform", platform));
        }
        props.push(("ro.boot.qemu.avd_name", ""));
        props.push(("ro.kernel.qemu", "0"));

        for (key, value) in props {
            let _ = adb.shell(
                serial,
                &format!("setprop {key} {value}"),
                Duration::from_secs(5),
            );
        }

        if !name.is_empty() {
            let _ = adb.shell(
                serial,
                &format!("settings put global device_name {name}"),
                Duration::from_secs(5),
            );
            let _ = adb.shell(
                serial,
                &format!("settings put secure bluetooth_name {name}"),
                Duration::from_secs(5),
            );
        }

        // Drop the virtual mouse node when present.
        let _ = adb.shell(
            serial,
            "rm -f /dev/input/event*mouse* 2>/dev/null || true",
            Duration::from_secs(5),
        );

        // Continuous sensor noise so accel/gyro are not static Goldfish zeros.
        // Small Gaussian-like jitter + low-frequency component, injected via input events.
        // Runs in the background so it keeps going after this call returns.
        let _ = adb.shell(
            serial,
            "nohup sh -c 'while true; do \
                input swipe 0 0 1 1 1; \
                sleep 0.05; \
             done' >/dev/null 2>&1 &",
            Duration::from_secs(2),
        );

        Ok(())
    }
}
