// crates/surface-android/src/hvf_binding.rs
// Minimal Hypervisor.framework bindings for trapping MRS reads of MIDR_EL1 / CNTFRQ_EL0.
// Only compiled on aarch64-apple-darwin.

#![cfg(all(target_os = "macos", target_arch = "aarch64"))]
#![allow(non_camel_case_types, dead_code)]

use std::os::raw::{c_int, c_void};

// Hypervisor.framework return codes
pub type HvReturn = i32;
pub const HV_SUCCESS: HvReturn = 0;
pub const HV_ERROR: HvReturn = 1;

// Opaque handles
pub type HvVcpu = u64;
pub type HvVm = u64;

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

// System register encodings we care about
pub const MIDR_EL1: u32 = 0xC000;
pub const CNTFRQ_EL0: u32 = 0xE000;

/// Minimal guest memory region for a single-VCPU trap test.
pub struct HvfVcpu {
    pub vcpu: HvVcpu,
    mem: *mut u8,
    mem_size: usize,
}

impl HvfVcpu {
    pub fn new(mem_size: usize) -> Result<Self, String> {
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
            })
        }
    }

    /// Run until an exit, then return the exit reason register if available.
    pub fn run_until_exit(&self) -> Result<u64, String> {
        unsafe {
            if hv_vcpu_run(self.vcpu) != HV_SUCCESS {
                return Err("hv_vcpu_run failed".into());
            }
            let mut esr = 0u64;
            // HV_REG_ESR_EL1 is typically 0x5C00 on Apple's headers; adjust if needed
            hv_vcpu_get_reg(self.vcpu, 0x5C00, &mut esr);
            Ok(esr)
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
