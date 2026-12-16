//! Frame clock. One tick is `1 / hz` seconds. Navigation starts an 8-frame fade.

#[derive(Clone, Debug)]
struct Fade {
    from: f32,
    to: f32,
    elapsed: f32,
    duration: f32,
}

#[derive(Clone, Debug)]
pub struct Clock {
    pub hz: u32,
    pub frame: u64,
    pub opacity: f32,
    fade: Option<Fade>,
}

impl Clock {
    pub fn new(hz: u32) -> Self {
        let hz = hz.clamp(1, 120);
        Self {
            hz,
            frame: 0,
            opacity: 1.0,
            fade: None,
        }
    }

    pub fn animating(&self) -> bool {
        self.fade.is_some()
    }

    pub fn start_fade(&mut self) {
        let duration = 8.0 / self.hz as f32;
        self.opacity = 0.0;
        self.fade = Some(Fade {
            from: 0.0,
            to: 1.0,
            elapsed: 0.0,
            duration,
        });
    }

    /// Advance one frame. Returns whether pixels changed.
    pub fn tick(&mut self) -> bool {
        self.frame = self.frame.saturating_add(1);
        let Some(fade) = self.fade.as_mut() else {
            return false;
        };
        fade.elapsed += 1.0 / self.hz as f32;
        let t = (fade.elapsed / fade.duration).clamp(0.0, 1.0);
        self.opacity = fade.from + (fade.to - fade.from) * t;
        if fade.elapsed >= fade.duration {
            self.opacity = fade.to;
            self.fade = None;
        }
        true
    }

    pub fn settle(&mut self, max_frames: u32) {
        for _ in 0..max_frames {
            if !self.animating() {
                break;
            }
            self.tick();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fade_finishes_in_eight_frames() {
        let mut clock = Clock::new(60);
        clock.start_fade();
        assert!(clock.animating());
        assert!(clock.opacity < 0.01);
        for _ in 0..7 {
            clock.tick();
        }
        assert!(clock.animating());
        clock.tick();
        assert!(!clock.animating());
        assert!((clock.opacity - 1.0).abs() < 0.001);
    }
}
