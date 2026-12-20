//! Thin wrapper around Hypervisor.framework for the system-register trap.
//!
//! Only the pieces needed by `hvf::HvfRegs` are filled in.
//! Creating the VM, mapping memory, and the full run loop are still separate.

use std::os::raw::{c_int, c_void};

use crate::hvf::HvfRegs;

// ---- Hypervisor.framework FFI (subset) ----

#[repr(C)]
#[derive(Copy, Clone)]
pub struct hv_vcpu_t(pub u64);

#[repr(C)]
pub struct hv_vcpu_exit_t {
    pub reason: u32,
    pub exception: hv_vcpu_exit_exception_t,
}

#[repr(C)]
pub struct hv_vcpu_exit_exception_t {
    pub syndrome: u64,
    pub virtual_address: u64,
    pub physical_address: u64,
}

pub const HV_REG_X0: u32 = 0;
pub const HV_REG_PC: u32 = 32; // adjust if your headers differ

extern "C" {
    fn hv_vcpu_set_reg(vcpu: hv_vcpu_t, reg: u32, value: u64) -> c_int;
    fn hv_vcpu_get_reg(vcpu: hv_vcpu_t, reg: u32, value: *mut u64) -> c_int;
    fn hv_vcpu_run(vcpu: hv_vcpu_t) -> c_int;
    fn hv_vcpu_get_exit(vcpu: hv_vcpu_t, exit: *mut *mut hv_vcpu_exit_t);
}

// ---- binding ----

pub struct HvfVcpu {
    pub vcpu: hv_vcpu_t,
}

impl HvfRegs for HvfVcpu {
    fn set_reg(&mut self, index: u32, value: u64) {
        unsafe {
            let _ = hv_vcpu_set_reg(self.vcpu, HV_REG_X0 + index, value);
        }
    }

    fn advance_pc(&mut self) {
        unsafe {
            let mut pc: u64 = 0;
            if hv_vcpu_get_reg(self.vcpu, HV_REG_PC, &mut pc) == 0 {
                let _ = hv_vcpu_set_reg(self.vcpu, HV_REG_PC, pc + 4);
            }
        }
    }
}

impl HvfVcpu {
    /// Extract the system-register number and destination from an ESR.
    /// Matches the layout used by QEMU’s HVF and Hypervisor.framework.
    pub fn sysreg_from_esr(esr: u64) -> Option<(u32, u32)> {
        let ec = (esr >> 26) & 0x3f;
        if ec != 0x18 {
            // not a system-register trap
            return None;
        }
        let reg = (esr & 0x3ffc1e) as u32; // SYSREG_MASK
        let dest = ((esr >> 5) & 0x1f) as u32;
        Some((reg, dest))
    }

    /// One step of the exit loop. Call this from your VCPU run loop.
    pub fn handle_exit(&mut self, fp: &crate::fingerprint::Fingerprint) -> bool {
        unsafe {
            let mut exit_ptr: *mut hv_vcpu_exit_t = std::ptr::null_mut();
            hv_vcpu_get_exit(self.vcpu, &mut exit_ptr);
            if exit_ptr.is_null() {
                return false;
            }
            let exit = &*exit_ptr;
            if let Some((reg, dest)) = Self::sysreg_from_esr(exit.exception.syndrome) {
                return crate::hvf::on_sysreg_exit(reg, dest, fp, self);
            }
        }
        false
    }
}
