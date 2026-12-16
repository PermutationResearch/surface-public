//! Retained heap per session. This file holds one test so the counting
//! allocator sees no other test's allocations.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::Arc;

use surface_runtime::{condo_app, condo_script, Session};

struct Counting;
static LIVE: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        LIVE.fetch_add(layout.size(), Relaxed);
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size(), Relaxed);
        System.dealloc(ptr, layout)
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

#[test]
fn a_finished_session_of_a_shared_app_keeps_under_24_kb() {
    const SESSIONS: usize = 200;
    let app = Arc::new(condo_app());
    let script = condo_script();
    let before = LIVE.load(Relaxed);
    let sessions: Vec<Session> = (0..SESSIONS)
        .map(|_| {
            let mut session = Session::open(app.clone(), "phone").unwrap();
            assert!(session.run_script(&script).ok);
            session
        })
        .collect();
    let each = (LIVE.load(Relaxed) - before) / SESSIONS;
    eprintln!("each session retains {each} bytes");
    assert!(each < 24 * 1024, "each session retains {each} bytes");
    drop(sessions);
}
