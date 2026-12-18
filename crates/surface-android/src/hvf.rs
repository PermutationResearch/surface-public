//! HVF system-register trap for the hard emulator tells.
//!
//! Only used when Surface runs a custom HVF guest. The soft tells
//! (product strings, mouse device) are already handled by
//! `fingerprint::Fingerprint::apply` on the official Android Emulator path.
//!
//! This module traps MRS reads of MIDR_EL1 and CNTFRQ_EL0 and returns
//! the values from `Fingerprint::spoof_sysreg`.

use crate::fingerprint::Fingerprint;

/// Register encodings that the HVF exit reports for these system registers.
/// Adjust the constants if your HVF binding uses different encodings.
const MIDR_EL1: u32 = 0xC000;
const CNTFRQ_EL0: u32 = 0xE000;

/// Handle a system-register trap.
///
/// Returns `Some(value)` when the register should be spoofed.
/// The caller writes that value into the destination register and
/// advances the guest PC past the trapped MRS.
pub fn handle_sysreg(reg: u32, fp: &Fingerprint) -> Option<u64> {
    match reg {
        MIDR_EL1 | CNTFRQ_EL0 => fp.spoof_sysreg(reg),
        _ => None,
    }
}

/// Example integration point for an HVF VCPU exit loop.
///
/// Replace the body of the match arm with the real calls from your
/// Hypervisor.framework binding (or whatever HVF crate you use).
pub fn on_sysreg_exit(
    reg: u32,
    dest_reg: u32,
    fp: &Fingerprint,
    // vcpu: &mut YourHvfVcpu,
) -> bool {
    if let Some(value) = handle_sysreg(reg, fp) {
        // vcpu.set_reg(dest_reg, value);
        // vcpu.advance_pc();
        let _ = (value, dest_reg); // silence unused until the real binding is wired
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spoofs_midr_and_timer_for_qualcomm() {
        let fp = Fingerprint::new(true);
        assert!(handle_sysreg(MIDR_EL1, &fp).is_some());
        assert_eq!(handle_sysreg(CNTFRQ_EL0, &fp), Some(19_200_000));
    }

    #[test]
    fn leaves_other_registers_alone() {
        let fp = Fingerprint::new(true);
        assert_eq!(handle_sysreg(0xDEAD, &fp), None);
    }

    #[test]
    fn apple_path_does_not_spoof() {
        let fp = Fingerprint::new(false);
        assert_eq!(handle_sysreg(MIDR_EL1, &fp), None);
        assert_eq!(handle_sysreg(CNTFRQ_EL0, &fp), None);
    }
}
