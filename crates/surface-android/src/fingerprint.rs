//! Softens the usual Android Emulator tells after boot.
//!
//! String and input-device leaks are fixed with adb. MIDR_EL1 and CNTFRQ_EL0
//! only move if the emulator binary or an HVF trap is changed; this records
//! the values that trap should return.

use std::time::Duration;

use crate::adb::Adb;

#[derive(Clone, Debug)]
pub struct Fingerprint {
    /// true = pretend to be a Qualcomm device.
    /// false = leave Apple values alone.
    pub target_qualcomm: bool,
}

impl Fingerprint {
    pub fn new(target_qualcomm: bool) -> Self {
        Self { target_qualcomm }
    }

    /// Values an HVF / custom-emulator MRS trap should return.
    pub fn spoof_sysreg(&self, reg: u32) -> Option<u64> {
        const MIDR_EL1: u32 = 0xC000;
        const CNTFRQ_EL0: u32 = 0xE000;

        match reg {
            MIDR_EL1 if self.target_qualcomm => {
                Some((0x51u64 << 24) | (0xF << 16) | (0x001 << 4))
            }
            CNTFRQ_EL0 if self.target_qualcomm => Some(19_200_000),
            _ => None,
        }
    }

    /// Run after `sys.boot_completed` is 1.
    pub fn apply(&self, adb: &Adb, serial: &str) -> Result<(), String> {
        if !self.target_qualcomm {
            return Ok(());
        }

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
            let _ = adb.shell(
                serial,
                &format!("setprop {key} {value}"),
                Duration::from_secs(5),
            );
        }

        let _ = adb.shell(
            serial,
            "settings put global device_name Galaxy-S23",
            Duration::from_secs(5),
        );
        let _ = adb.shell(
            serial,
            "settings put secure bluetooth_name Galaxy-S23",
            Duration::from_secs(5),
        );

        // Drop the virtual mouse node when present.
        let _ = adb.shell(
            serial,
            "rm -f /dev/input/event*mouse* 2>/dev/null || true",
            Duration::from_secs(5),
        );

        Ok(())
    }
}
