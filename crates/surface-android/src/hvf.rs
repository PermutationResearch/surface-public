//! HVF system-register trap for the hard emulator tells.
//!
//! Soft tells (product strings, mouse) are already applied by
//! `fingerprint::Fingerprint::apply` on the official emulator path.
//!
//! This module is the decision side of an HVF MRS trap. The actual
//! Hypervisor.framework exit loop, register write-back, and PC advance
//! still have to be supplied by the caller.

use crate::fingerprint::Fingerprint;

/// AArch64 system-register encodings as they appear in the ESR
/// (Exception Syndrome Register) on an HVF exit.
///
/// MIDR_EL1  : op0=3, op1=0, CRn=0, CRm=0, op2=0
/// CNTFRQ_EL0: op0=3, op1=3, CRn=14, CRm=0, op2=0
///
/// The constants below are the masked ESR form used by Hypervisor.framework
/// and QEMU’s HVF code (`syndrome & SYSREG_MASK`).
const MIDR_EL1: u32 = 0xC000;
const CNTFRQ_EL0: u32 = 0xE000;

/// Decide whether a trapped system register should be spoofed.
///
/// Returns `Some(value)` when the guest should see the spoofed value.
/// The caller is responsible for writing it into the destination register
/// and advancing the guest PC past the MRS.
pub fn handle_sysreg(reg: u32, fp: &Fingerprint) -> Option<u64> {
    match reg {
        MIDR_EL1 | CNTFRQ_EL0 => fp.spoof_sysreg(reg),
        _ => None,
    }
}

/// Minimal interface the real HVF VCPU exit loop must implement.
///
/// Wire this once you have a Hypervisor.framework (or equivalent) binding.
pub trait HvfRegs {
    /// Write `value` into general-purpose register `index` (0–30).
    fn set_reg(&mut self, index: u32, value: u64);

    /// Advance the guest PC by 4 (past the trapped MRS).
    fn advance_pc(&mut self);
}

/// Handle one system-register exit.
///
/// Returns `true` when the exit was fully handled (value written + PC advanced).
/// Returns `false` when the register is not one we spoof; the caller should
/// fall through to normal HVF handling.
pub fn on_sysreg_exit<R: HvfRegs>(
    reg: u32,
    dest: u32,
    fp: &Fingerprint,
    regs: &mut R,
) -> bool {
    if let Some(value) = handle_sysreg(reg, fp) {
        regs.set_reg(dest, value);
        regs.advance_pc();
        true
    } else {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FakeRegs {
        written: Option<(u32, u64)>,
        advanced: bool,
    }

    impl HvfRegs for FakeRegs {
        fn set_reg(&mut self, index: u32, value: u64) {
            self.written = Some((index, value));
        }
        fn advance_pc(&mut self) {
            self.advanced = true;
        }
    }

    #[test]
    fn spoofs_midr_and_timer() {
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

    #[test]
    fn on_sysreg_exit_writes_and_advances() {
        let fp = Fingerprint::new(true);
        let mut regs = FakeRegs {
            written: None,
            advanced: false,
        };
        assert!(on_sysreg_exit(CNTFRQ_EL0, 0, &fp, &mut regs));
        assert_eq!(regs.written, Some((0, 19_200_000)));
        assert!(regs.advanced);
    }

    #[test]
    fn on_sysreg_exit_ignores_unknown() {
        let fp = Fingerprint::new(true);
        let mut regs = FakeRegs {
            written: None,
            advanced: false,
        };
        assert!(!on_sysreg_exit(0xDEAD, 0, &fp, &mut regs));
        assert!(regs.written.is_none());
        assert!(!regs.advanced);
    }
}
