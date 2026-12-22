//! Android's animations are off while an agent holds a phone. The next screen is
//! then there at once, and no agent waits for one to slide in.
//!
//! What the phone had is written on the phone itself before anything changes, so
//! it comes back after a crash of Surface too.

use std::time::{Duration, Instant};

use crate::{lock, Phone, PROBE};

/// A phone that did not do it is asked again after this long.
const AGAIN: Duration = Duration::from_secs(5);

/// A record that is there is what the phone really had, so it is kept.
const STILL: &str = r#"r=$(settings get global surface_still); case "$r" in *,*,*) ;; null) settings put global surface_still "$(settings get global window_animation_scale),$(settings get global transition_animation_scale),$(settings get global animator_duration_scale)";; *) false;; esac && for k in window_animation_scale transition_animation_scale animator_duration_scale; do settings put global $k 0; done && echo still"#;

/// What somebody changed in the meantime stays as it is.
const MOVING: &str = r#"r=$(settings get global surface_still); case "$r" in *,*,*) for k in window_animation_scale transition_animation_scale animator_duration_scale; do v=${r%%,*}; r=${r#*,}; if [ "$(settings get global $k)" = 0 ]; then case "$v" in null|"") settings delete global $k;; *) settings put global $k "$v";; esac; fi; done; settings delete global surface_still;; null) ;; *) false;; esac && echo moving"#;

#[derive(Default)]
pub struct Still {
    /// None until this program has asked: an earlier one may have left it so.
    on: Option<bool>,
    tried: Option<Instant>,
}

impl Phone {
    /// Animations off while an agent holds the phone, and back after. What the
    /// phone does already costs nothing.
    pub(crate) fn match_claim(&self) {
        if self.sim.is_some() {
            return;
        }
        // Held throughout, so that the last to look at the claim is the last to
        // change the phone.
        let mut still = lock(&self.still);
        let held = lock(&self.state).claimed_by().is_some();
        if still.on == Some(held) || self.check_on().is_err() {
            return;
        }
        let (ask, word) = if held {
            (STILL, "still")
        } else {
            (MOVING, "moving")
        };
        let done = self
            .quick(&self.eyes, ask, PROBE, true)
            .is_ok_and(|out| out.contains(word));
        still.on = done.then_some(held);
        still.tried = Some(Instant::now());
    }

    /// A claim ran out, or the phone was just found.
    pub(crate) fn claim_changed(&self) -> bool {
        // Whoever holds it is changing the phone right now.
        let Ok(still) = self.still.try_lock() else {
            return false;
        };
        let waits = still.on.is_none() && still.tried.is_some_and(|at| at.elapsed() < AGAIN);
        self.sim.is_none()
            && !waits
            && still.on != Some(lock(&self.state).claimed_by().is_some())
            && self.check_on().is_ok()
    }
}
