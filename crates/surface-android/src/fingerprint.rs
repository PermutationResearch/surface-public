//! Hide the usual Android Emulator / QEMU tells so an agent-driven phone
//! looks closer to a real device.
//!
//! Soft tells (strings, input devices) are fixed with adb after boot.
//! Hard tells (MIDR_EL1, CNTFRQ_EL0) need a patched emulator or HVF
//! system-register trap; this module only records what should be returned.

use std::time::Duration;

use crate::adb::Adb;

#[derive(Clone, Debug)]
pub struct Fingerprint {
    /// true = pretend to be a Qualcomm device (S23-class).
    /// false = leave Apple values alone (real iOS path).
    pub target_qualcomm: bool,
}

impl Fingerprint {
    pub fn new(target_qualcomm: bool) -> Self {
        Self { target_qualcomm }
    }

    /// Values an HVF / custom-emulator MRS trap should return.
    /// Call this from your system-register exit path when you have one.
    pub fn spoof_sysreg(&self, reg: u32) -> Option<u64> {
        // Encoding examples — adjust to whatever your HVF trap uses.
        const MIDR_EL1: u32 = 0xC000;
        const CNTFRQ_EL0: u32 = 0xE000;

        match reg {
            MIDR_EL1 if self.target_qualcomm => {
                // Implementer 0x51 (Qualcomm), architecture 0xF, part for SM8550-ish
                Some((0x51u64 << 24) | (0xF << 16) | (0x001 << 4))
            }
            CNTFRQ_EL0 if self.target_qualcomm => Some(19_200_000),
            _ => None,
        }
    }

    /// Run after the emulator has finished booting.
    /// Fixes the string and input-device tells that official Android Emulator
    /// still exposes by default.
    pub fn apply(&self, adb: &Adb, serial: &str) -> Result<(), String> {
        if !self.target_qualcomm {
            return Ok(());
        }

        // Device / product strings that leak "emulator"
        let props = [
            ("ro.product.model", "SM-S916B"),
            ("ro.product.device", "dm2q"),
            ("ro.product.name", "dm2qxxx"),
            ("ro.product.brand", "samsung"),
            ("ro.product.manufacturer", "samsung"),
            ("ro.boot.qemu.avd_name", ""),
            ("ro.kernel.qemu", "0"),
            ("ro.hardware", "qcom"),
            ("ro.board.platform", "kalama"),
        ];

        for (key, value) in props {
            let cmd = format!("setprop {key} {value}");
            let _ = adb.shell(serial, &cmd, Duration::from_secs(5));
        }

        // Wi-Fi / Bluetooth names
        let _ = adb.shell(
            serial,
            "settings put global device_name Galaxy-S23",
            Duration::from_secs(5),
        );

        // Drop the virtual mouse so only the touchscreen remains
        let _ = adb.shell(
            serial,
            "rm -f /dev/input/event*mouse* 2>/dev/null; \
             echo 0 > /sys/class/input/input*/mouse* 2>/dev/null || true",
            Duration::from_secs(5),
        );

        // Common QEMU MAC / serial leftovers
        let _ = adb.shell(
            serial,
            "settings put secure bluetooth_name Galaxy-S23",
            Duration::from_secs(5),
        );

        Ok(())
    }
}
