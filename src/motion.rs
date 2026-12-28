//! Pure popup timing and geometry. All distances below are in physical pixels.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    Smooth,
    Spring,
    Glide,
    Fade,
    Off,
}

impl Effect {
    pub const ALL: [(Self, &'static str); 5] = [
        (Self::Smooth, "Smooth"),
        (Self::Spring, "Spring"),
        (Self::Glide, "Glide"),
        (Self::Fade, "Fade"),
        (Self::Off, "Off"),
    ];
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Motion {
    pub effect: Effect,
    pub open_ms: u32,
    pub close_ms: u32,
    pub strength: u32,
}
impl Default for Motion {
    fn default() -> Self {
        Self {
            effect: Effect::Smooth,
            open_ms: 280,
            close_ms: 160,
            strength: 65,
        }
    }
}

pub struct Transition {
    pub ms: u32,
    pub pivot: (f32, f32),
    pub scale: (f32, f32),
    pub spring: bool,
}

impl Motion {
    pub fn valid(self) -> bool {
        (80..=700).contains(&self.open_ms)
            && (60..=500).contains(&self.close_ms)
            && (0..=100).contains(&self.strength)
    }

    pub fn transition(
        self,
        size: (f32, f32),
        origin: (f32, f32),
        closing: bool,
        enabled: bool,
    ) -> Option<Transition> {
        if !enabled || self.effect == Effect::Off || !self.valid() {
            return None;
        }
        let (w, h) = size;
        // A bounded pivot keeps the entire scaled visual inside its HWND, even
        // when the work area pushes a popup away from its desktop card.
        let pivot = (
            (0.5 * w + origin.0).clamp(0., w),
            (0.5 * h + origin.1).clamp(0., h),
        );
        let amount = self.strength as f32 / 100. * if closing { 0.7 } else { 1. };
        let (x, y) = match self.effect {
            Effect::Smooth => (0.32, 0.32),
            Effect::Spring => (0.48, 0.48),
            Effect::Glide => (0.055, 0.19),
            _ => (0., 0.),
        };
        Some(Transition {
            ms: if closing { self.close_ms } else { self.open_ms },
            pivot: if self.effect == Effect::Glide {
                (w * 0.5, h)
            } else {
                pivot
            },
            scale: (1. - amount * x, 1. - amount * y),
            spring: self.effect == Effect::Spring && !closing && self.strength > 0,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn effects_respect_reduced_motion_and_screen_edges() {
        for (effect, _) in Effect::ALL {
            let m = Motion {
                effect,
                ..Default::default()
            };
            assert!(m.transition((320., 240.), (0., 0.), false, false).is_none());
            for close in [false, true] {
                let plan = m.transition((320., 240.), (-500., 999.), close, true);
                if effect == Effect::Off {
                    assert!(plan.is_none());
                    continue;
                }
                let t = plan.unwrap();
                assert_eq!(t.ms, if close { 160 } else { 280 });
                assert_eq!(t.spring, effect == Effect::Spring && !close);
                assert!((0.0..=320.).contains(&t.pivot.0) && (0.0..=240.).contains(&t.pivot.1));
                assert_eq!(t.scale == (1., 1.), effect == Effect::Fade);
                assert!(t.scale.0 > 0. && t.scale.0 <= 1. && t.scale.1 > 0. && t.scale.1 <= 1.);
            }
        }
    }
    #[test]
    fn invalid_or_zero_strength_never_creates_invalid_transforms() {
        let mut m = Motion {
            strength: 0,
            ..Default::default()
        };
        assert_eq!(
            m.transition((400., 300.), (0., 0.), false, true)
                .unwrap()
                .scale,
            (1., 1.)
        );
        m.open_ms = u32::MAX;
        assert!(!m.valid());
    }
}
