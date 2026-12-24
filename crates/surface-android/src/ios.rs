//! Shared controls for iOS targets. Surface uses display pixels throughout.
use crate::{layers::Layers, simulator::Simulator};
use serde_json::Value;
use std::path::Path;
use std::sync::{Arc, Mutex};

/// The launcher sends one JSON sample per line. Reading the firmware disk
/// directly in discovery or an HTTP request can block both for minutes.
pub(crate) fn setup_progress() -> Arc<Mutex<Value>> {
    let state = Arc::new(Mutex::new(Value::Null));
    if std::env::var("SURFACE_IOS_PROGRESS_STDIN").as_deref() == Ok("1") {
        let latest = Arc::clone(&state);
        std::thread::spawn(move || {
            for line in std::io::stdin().lines().map_while(Result::ok) {
                *crate::lock(&latest) = serde_json::from_str(&line).unwrap_or_default();
            }
            *crate::lock(&latest) = Value::Null;
        });
    }
    state
}

pub(crate) trait IosDevice: Send + Sync {
    fn model(&self) -> &'static str;
    fn version(&self) -> &str;
    fn size(&self) -> Result<(f32, f32, f32), String>;
    fn layers(&self) -> Result<Layers, String>;
    fn front(&self) -> Result<String, String>;
    fn screenshot(&self) -> Result<Vec<u8>, String>;
    fn tap(&self, at: (f32, f32)) -> Result<(), String>;
    fn press(&self, at: (f32, f32), ms: u64) -> Result<(), String>;
    fn swipe(&self, from: (f32, f32), to: (f32, f32), ms: u64) -> Result<(), String>;
    fn type_text(&self, text: &str) -> Result<(), String>;
    fn clear(&self) -> Result<(), String>;
    fn delete(&self, count: usize) -> Result<(), String>;
    fn home(&self) -> Result<(), String>;
    fn back(&self) -> Result<(), String>;
    fn launch(&self, app: &str) -> Result<(), String>;
    fn open_url(&self, url: &str) -> Result<(), String>;
    /// Turn its screen on and leave the lock screen. An error when only a person can.
    fn unlock(&self) -> Result<(), String> {
        Ok(())
    }
    fn install(&self, _ipa: &Path) -> Result<(), String> {
        Err(VM_ONLY.into())
    }
    /// Put a picture or a video in its Photos.
    fn add_media(&self, _file: &Path) -> Result<(), String> {
        Err("an iPhone VM takes no pictures or videos from here".into())
    }
    fn crashes(&self) -> Result<Value, String> {
        Err(VM_ONLY.into())
    }
    fn crash(&self, _name: &str) -> Result<Value, String> {
        Err(VM_ONLY.into())
    }
    fn system_log(&self, _seconds: f64, _process: &str) -> Result<Value, String> {
        Err(VM_ONLY.into())
    }
}

/// Apps made for iPhones do not run in Apple's simulator.
const VM_ONLY: &str = "this needs an iPhone VM, not the iOS Simulator";

impl IosDevice for Simulator {
    fn model(&self) -> &'static str {
        "iOS Simulator"
    }
    fn version(&self) -> &str {
        &self.ios
    }
    fn size(&self) -> Result<(f32, f32, f32), String> {
        self.size()
    }
    fn layers(&self) -> Result<Layers, String> {
        Layers::parse(&self.tree()?)
    }
    fn add_media(&self, file: &Path) -> Result<(), String> {
        self.add_media(file)
    }
    fn front(&self) -> Result<String, String> {
        self.front()
    }
    fn screenshot(&self) -> Result<Vec<u8>, String> {
        self.screenshot()
    }
    fn tap(&self, at: (f32, f32)) -> Result<(), String> {
        self.tap(at)
    }
    fn press(&self, at: (f32, f32), ms: u64) -> Result<(), String> {
        self.press(at, ms)
    }
    fn swipe(&self, from: (f32, f32), to: (f32, f32), ms: u64) -> Result<(), String> {
        self.swipe(from, to, ms)
    }
    fn type_text(&self, text: &str) -> Result<(), String> {
        self.type_text(text)
    }
    fn clear(&self) -> Result<(), String> {
        self.clear()
    }
    fn delete(&self, count: usize) -> Result<(), String> {
        self.delete(count)
    }
    fn home(&self) -> Result<(), String> {
        self.home()
    }
    fn back(&self) -> Result<(), String> {
        self.back()
    }
    fn launch(&self, app: &str) -> Result<(), String> {
        self.launch(app)
    }
    fn open_url(&self, url: &str) -> Result<(), String> {
        self.open_url(url)
    }
}
