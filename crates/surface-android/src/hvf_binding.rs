// crates/surface-android/src/hvf_binding.rs
// Minimal Hypervisor.framework bindings + exit loop that traps
// MRS reads of MIDR_EL1 / CNTFRQ_EL0.
// Only compiled on aarch64-apple-darwin.

#![cfg(all(target_os = "macos", target_arch = "aarch64"))]
#![allow(non_camel_case_types, dead_code)]

use std::os::raw::c_void;

use crate::fingerprint::Fingerprint;
use crate::hvf::{on_sysreg_exit, HvfRegs};

// Hypervisor.framework return codes
pub type HvReturn = i32;
pub const HV_SUCCESS: HvReturn = 0;

// Opaque handles
pub type HvVcpu = u64;

extern "C" {
    pub fn hv_vm_create(config: *mut c_void) -> HvReturn;
    pub fn hv_vm_destroy() -> HvReturn;
    pub fn hv_vcpu_create(vcpu: *mut HvVcpu, config: *mut c_void, flags: u64) -> HvReturn;
    pub fn hv_vcpu_destroy(vcpu: HvVcpu) -> HvReturn;
    pub fn hv_vcpu_run(vcpu: HvVcpu) -> HvReturn;
    pub fn hv_vcpu_get_reg(vcpu: HvVcpu, reg: u32, value: *mut u64) -> HvReturn;
    pub fn hv_vcpu_set_reg(vcpu: HvVcpu, reg: u32, value: u64) -> HvReturn;
    pub fn hv_vm_map(addr: *mut c_void, ipa: u64, size: usize, flags: u64) -> HvReturn;
}

// Apple HV_REG_* values (from Hypervisor.framework headers)
const HV_REG_X0: u32 = 0;
const HV_REG_PC: u32 = 0x5C01; // approximate; verify against headers if needed
const HV_REG_ESR_EL1: u32 = 0x5C00;

/// Minimal guest memory region + VCPU that can trap sysreg reads.
pub struct HvfVcpu {
    pub vcpu: HvVcpu,
    mem: *mut u8,
    mem_size: usize,
    fp: Fingerprint,
}

impl HvfRegs for HvfVcpu {
    fn set_reg(&mut self, index: u32, value: u64) {
        unsafe {
            let _ = hv_vcpu_set_reg(self.vcpu, HV_REG_X0 + index, value);
        }
    }

    fn advance_pc(&mut self) {
        unsafe {
            let mut pc = 0u64;
            let _ = hv_vcpu_get_reg(self.vcpu, HV_REG_PC, &mut pc);
            let _ = hv_vcpu_set_reg(self.vcpu, HV_REG_PC, pc.wrapping_add(4));
        }
    }
}

impl HvfVcpu {
    pub fn new(mem_size: usize, fp: Fingerprint) -> Result<Self, String> {
        unsafe {
            if hv_vm_create(std::ptr::null_mut()) != HV_SUCCESS {
                return Err("hv_vm_create failed".into());
            }
            let mem = libc::malloc(mem_size) as *mut u8;
            if mem.is_null() {
                return Err("malloc failed".into());
            }
            std::ptr::write_bytes(mem, 0, mem_size);
            if hv_vm_map(mem as *mut c_void, 0x4000_0000, mem_size, 0x7) != HV_SUCCESS {
                libc::free(mem as *mut c_void);
                return Err("hv_vm_map failed".into());
            }
            let mut vcpu = 0u64;
            if hv_vcpu_create(&mut vcpu, std::ptr::null_mut(), 0) != HV_SUCCESS {
                libc::free(mem as *mut c_void);
                return Err("hv_vcpu_create failed".into());
            }
            Ok(Self {
                vcpu,
                mem,
                mem_size,
                fp,
            })
        }
    }

    /// Run the VCPU. On a system-register exit that we spoof,
    /// write the value and advance the PC, then continue.
    /// Returns the last ESR that was not handled.
    pub fn run(&mut self) -> Result<u64, String> {
        loop {
            unsafe {
                if hv_vcpu_run(self.vcpu) != HV_SUCCESS {
                    return Err("hv_vcpu_run failed".into());
                }
                let mut esr = 0u64;
                hv_vcpu_get_reg(self.vcpu, HV_REG_ESR_EL1, &mut esr);

                // EC == 0x18 is MSR/MRS trap (AArch64)
                let ec = (esr >> 26) & 0x3f;
                if ec == 0x18 {
                    let reg = (esr & 0x1fffe0) as u32; // ISS sysreg field, rough mask
                    let rt = (esr & 0x1f) as u32; // destination register
                    let fp = self.fp.clone(); // clone so the mutable borrow of self is free
                    if on_sysreg_exit(reg, rt, &fp, self) {
                        continue; // handled, run again
                    }
                }
                return Ok(esr); // unhandled exit
            }
        }
    }
}

impl Drop for HvfVcpu {
    fn drop(&mut self) {
        unsafe {
            hv_vcpu_destroy(self.vcpu);
            if !self.mem.is_null() {
                libc::free(self.mem as *mut c_void);
            }
            hv_vm_destroy();
        }
    }
}
