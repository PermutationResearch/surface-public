//! Second painter. It replays draw stamps the local process already produced.
//! It does not own a session, a filesystem, or the agent log.

use surface_core::{decode_stamps, rasterize_stamps};

use std::cell::RefCell;
use surface_core::tree::MAX_STAMP_BUFFER;

#[derive(Default)]
struct Buffers {
    input: Vec<u8>,
    output: Vec<u8>,
}

thread_local! {
    static BUFFERS: RefCell<Buffers> = const { RefCell::new(Buffers {
        input: Vec::new(),
        output: Vec::new(),
    }) };
}

/// Returns a writable buffer until the next alloc call on this thread.
#[no_mangle]
pub extern "C" fn alloc(len: usize) -> *mut u8 {
    BUFFERS.with_borrow_mut(|buffers| {
        let input = &mut buffers.input;
        input.clear();
        if len == 0 || len > MAX_STAMP_BUFFER {
            return std::ptr::null_mut();
        }
        input.resize(len, 0);
        input.as_mut_ptr()
    })
}

/// The returned little-endian (width, height, RGBA) buffer lives until the next
/// raster call on this thread. Invalid input yields an eight-byte zero header.
#[no_mangle]
pub extern "C" fn raster(ptr: *const u8, len: usize) -> *mut u8 {
    BUFFERS.with_borrow_mut(|buffers| {
        let Buffers { input, output } = buffers;
        output.clear();
        if ptr == input.as_ptr() && len == input.len() {
            if let Ok((width, height, stamps)) = decode_stamps(input) {
                let frame = rasterize_stamps(width, height, &stamps);
                output.extend_from_slice(&width.to_le_bytes());
                output.extend_from_slice(&height.to_le_bytes());
                output.extend_from_slice(&frame.pixels);
                return output.as_mut_ptr();
            }
        }
        output.extend_from_slice(&[0; 8]);
        output.as_mut_ptr()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use surface_core::{collect_stamps, encode_stamps, paint, Surface, PAPER};

    #[test]
    fn input_must_belong_to_the_active_allocation() {
        // An independently allocated but otherwise well-formed frame must not be read.
        let stamps = encode_stamps(1, 1, &[]);
        let out = raster(stamps.as_ptr(), stamps.len());
        // SAFETY: the ABI returns at least one u32 and no other call intervenes.
        assert_eq!(unsafe { std::ptr::read_unaligned(out.cast::<u32>()) }, 0);
    }

    #[test]
    fn raster_matches_native_rgba() {
        let mut surface = Surface::new(2., 2.);
        surface.nodes[0].style.background = Some(PAPER);
        let stamps = encode_stamps(2, 2, &collect_stamps(&surface, 0.5));
        let ptr = alloc(stamps.len());
        assert!(!ptr.is_null());
        // SAFETY: alloc returned a buffer for exactly this length.
        unsafe {
            std::ptr::copy_nonoverlapping(stamps.as_ptr(), ptr, stamps.len());
        }
        let out = raster(ptr, stamps.len());
        // SAFETY: inspect the 8-byte header first, before reading the declared 2x2 RGBA frame.
        assert_eq!(
            unsafe { std::slice::from_raw_parts(out, 8) },
            &[2, 0, 0, 0, 2, 0, 0, 0]
        );
        assert_eq!(
            unsafe { std::slice::from_raw_parts(out.add(8), 16) },
            paint(&surface, 0.5).pixels
        );
    }
}
