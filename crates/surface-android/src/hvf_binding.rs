//! Minimal Hypervisor.framework guest for the system-register trap.
//!
//! Creates a VM, maps memory, starts a vCPU, and dispatches exits
//! through `hvf::on_sysreg_exit`.

use std::os::raw::{c_int, c_void};
use std::ptr;

use crate::fingerprint::Fingerprint;
use crate::hvf::{on_sysreg_exit, HvfRegs};

// ---- Hypervisor.framework FFI (Apple Silicon subset) ----

pub type hv_return_t = i32;
pub const HV_SUCCESS: hv_return_t = 0;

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
pub const HV_REG_PC: u32 = 32;
pub const HV_MEMORY_READ: u32 = 1;
pub const HV_MEMORY_WRITE: u32 = 2;
pub const HV_MEMORY_EXEC: u32 = 4;

extern "C" {
    fn hv_vm_create(config: *const c_void) -> hv_return_t;
    fn hv_vm_destroy() -> hv_return_t;
    fn hv_vm_map(uva: *mut c_void, ipa: u64, size: usize, flags: u32) -> hv_return_t;
    fn hv_vcpu_create(
        vcpu: *mut hv_vcpu_t,
        exit: *mut *mut hv_vcpu_exit_t,
        config: *const c_void,
    ) -> hv_return_t;
    fn hv_vcpu_destroy(vcpu: hv_vcpu_t) -> hv_return_t;
    fn hv_vcpu_run(vcpu: hv_vcpu_t) -> hv_return_t;
    fn hv_vcpu_set_reg(vcpu: hv_vcpu_t, reg: u32, value: u64) -> hv_return_t;
    fn hv_vcpu_get_reg(vcpu: hv_vcpu_t, reg: u32, value: *mut u64) -> hv_return_t;
}

// ---- binding ----

pub struct HvfVcpu {
    pub vcpu: hv_vcpu_t,
    exit: *mut hv_vcpu_exit_t,
    mem: *mut u8,
    mem_size: usize,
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
            if hv_vcpu_get_reg(self.vcpu, HV_REG_PC, &mut pc) == HV_SUCCESS {
                let _ = hv_vcpu_set_reg(self.vcpu, HV_REG_PC, pc + 4);
            }
        }
    }
}

impl HvfVcpu {
    /// Create a VM, map `mem_size` bytes, and create one vCPU.
    /// `kernel` is copied to guest physical address 0.
    pub fn new(mem_size: usize, kernel: &[u8]) -> Result<Self, String> {
        unsafe {
            if hv_vm_create(ptr::null()) != HV_SUCCESS {
                return Err("hv_vm_create failed".into());
            }

            let mem = libc::malloc(mem_size) as *mut u8;
            if mem.is_null() {
                return Err("valloc failed".into());
            }
            if kernel.len() > mem_size {
                return Err("kernel larger than memory".into());
            }
            ptr::copy_nonoverlapping(kernel.as_ptr(), mem, kernel.len());

            if hv_vm_map(
                mem as *mut c_void,
                0,
                mem_size,
                HV_MEMORY_READ | HV_MEMORY_WRITE | HV_MEMORY_EXEC,
            ) != HV_SUCCESS
            {
                return Err("hv_vm_map failed".into());
            }

            let mut vcpu = hv_vcpu_t(0);
            let mut exit: *mut hv_vcpu_exit_t = ptr::null_mut();
            if hv_vcpu_create(&mut vcpu, &mut exit, ptr::null()) != HV_SUCCESS {
                return Err("hv_vcpu_create failed".into());
            }

            // Start at guest physical 0
            let _ = hv_vcpu_set_reg(vcpu, HV_REG_PC, 0);

            Ok(Self {
                vcpu,
                exit,
                mem,
                mem_size,
            })
        }
    }

    /// Run until the guest stops or an unhandled exit appears.
    pub fn run(&mut self, fp: &Fingerprint) -> Result<(), String> {
        loop {
            unsafe {
                if hv_vcpu_run(self.vcpu) != HV_SUCCESS {
                    return Err("hv_vcpu_run failed".into());
                }
                if self.exit.is_null() {
                    continue;
                }
                let exit = &*self.exit;
                if let Some((reg, dest)) = Self::sysreg_from_esr(exit.exception.syndrome) {
                    if on_sysreg_exit(reg, dest, fp, self) {
                        continue;
                    }
                }
                // Other exits (MMIO, IRQ, halt, …) are not handled yet.
                return Ok(());
            }
        }
    }

    fn sysreg_from_esr(esr: u64) -> Option<(u32, u32)> {
        let ec = (esr >> 26) & 0x3f;
        if ec != 0x18 {
            return None;
        }
        let reg = (esr & 0x3ffc1e) as u32;
        let dest = ((esr >> 5) & 0x1f) as u32;
        Some((reg, dest))
    }
}

impl Drop for HvfVcpu {
    fn drop(&mut self) {
        unsafe {
            let _ = hv_vcpu_destroy(self.vcpu);
            let _ = hv_vm_destroy();
            if !self.mem.is_null() {
                libc::free(self.mem as *mut c_void);
            }
        }
    }
}
