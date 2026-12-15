//! A single allowance is spent by all visible planes together. A cached
//! projection costs no render budget and cannot reserve the next update.
use crate::ecs::{ReflectionQuality, ReflectionSettings};

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Limits {
    pub reach: f32,
    pub range: f32,
    pub max_hz: Option<f32>,
    idle_hz: f32,
    pub slots: usize,
    pub edge: u32,
    pub passes: u32,
    pub pixels: u32,
    pub triangles: u32,
    pub draws: u32,
}

impl Limits {
    pub fn new(options: ReflectionSettings) -> Option<Self> {
        use ReflectionQuality::*;
        let (reach, range, idle_hz, slots, edge, passes, pixels, triangles, draws) =
            match options.quality {
                Off => return None,
                Low => (2.4, 9., 3., 2, 128, 1, 16_384, 24_000, 128),
                Balanced => (3., 13., 6., 3, 256, 1, 65_536, 64_000, 320),
                High => (4., 18., 8., 4, 384, 2, 196_608, 140_000, 640),
            };
        let limits = Self {
            reach: options.max_distance.unwrap_or(reach).min(12.),
            range: options.scene_distance.unwrap_or(range).min(64.),
            idle_hz,
            max_hz: options.max_hz.map(|hz| hz.min(120.)),
            slots,
            edge,
            passes: options.max_passes.unwrap_or(passes).min(slots as u32),
            pixels: options.max_pixels.unwrap_or(pixels).min(4 * 384 * 384),
            triangles: options.max_triangles.unwrap_or(triangles).min(1_000_000),
            draws: options.max_draws.unwrap_or(draws).min(4096),
        };
        (limits.reach > 0.
            && limits.range > 0.
            && limits.max_hz.is_none_or(|hz| hz > 0.)
            && limits.passes > 0
            && limits.pixels >= 32 * 32
            && limits.triangles > 0
            && limits.draws > 0)
            .then_some(limits)
    }

    /// Quantize both coverage and aspect to keep allocations stable. Passes
    /// that cannot fit a 32x32 target reuse their last image instead.
    pub fn size(self, coverage: f32, aspect: f32, available: u32) -> Option<[u32; 2]> {
        let scale = if coverage < 0.015 {
            4
        } else if coverage < 0.12 {
            2
        } else {
            1
        };
        let primary = (self.edge / scale).max(64);
        let short = if !(0.58..1.72).contains(&aspect) {
            primary / 2
        } else {
            primary
        };
        let mut size = if aspect >= 1. {
            [primary, short]
        } else {
            [short, primary]
        };
        while size[0] * size[1] > available.min(self.pixels) {
            if size == [32, 32] {
                return None;
            }
            size = size.map(|n| (n / 2).max(32));
        }
        Some(size)
    }

    /// Camera motion changes parallax even at a fraction of a texel. Keep
    /// all presets frame-synchronous while the image changes. Only a
    /// caller-supplied rate limit can reduce cadence during motion.
    pub fn urgency(self, age: f64, coverage: f32, moving: bool) -> f64 {
        let importance = (coverage / 0.20).sqrt().clamp(0.25, 1.);
        let idle = age * f64::from((self.idle_hz * importance).max(1.));
        let demand = if moving { 1. + idle } else { idle };
        self.max_hz
            .map_or(demand, |hz| demand.min(age * f64::from(hz)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn movement_never_quantizes_to_an_implicit_refresh_rate() {
        for quality in [
            ReflectionQuality::Low,
            ReflectionQuality::Balanced,
            ReflectionQuality::High,
        ] {
            let l = Limits::new(ReflectionSettings {
                quality,
                ..Default::default()
            })
            .expect("on");
            for hz in [30., 60., 90., 120., 144., 240.] {
                for coverage in [0.002, 0.05, 0.7] {
                    assert!(l.urgency(1. / hz, coverage, true) >= 1.);
                    assert!(l.urgency(1. / hz, coverage, false) < 1.);
                }
            }
            let limited = Limits::new(ReflectionSettings {
                quality,
                max_hz: Some(20.),
                ..Default::default()
            })
            .expect("capped");
            assert!(limited.urgency(0.04, 0.9, true) < 1.);
            assert!(limited.urgency(0.05, 0.9, true) >= 1.);
        }
    }
    #[test]
    fn zero_limits_disable_even_an_explicit_preset() {
        let settings = ReflectionSettings {
            quality: ReflectionQuality::High,
            ..Default::default()
        };
        for s in [
            ReflectionSettings {
                quality: ReflectionQuality::Off,
                ..settings
            },
            ReflectionSettings {
                max_distance: Some(0.),
                ..settings
            },
            ReflectionSettings {
                max_hz: Some(0.),
                ..settings
            },
            ReflectionSettings {
                scene_distance: Some(-1.),
                ..settings
            },
            ReflectionSettings {
                max_pixels: Some(1023),
                ..settings
            },
            ReflectionSettings {
                max_triangles: Some(0),
                ..settings
            },
            ReflectionSettings {
                max_draws: Some(0),
                ..settings
            },
            ReflectionSettings {
                max_passes: Some(0),
                ..settings
            },
        ] {
            assert!(Limits::new(s).is_none());
        }
    }
    #[test]
    fn coverage_motion_and_remaining_pixels_bound_cost() {
        let settings = ReflectionSettings {
            max_passes: Some(u32::MAX),
            ..Default::default()
        };
        let l = Limits::new(settings).expect("enabled");
        assert_eq!(l.passes as usize, l.slots);
        assert!(l.urgency(0.1, 0.8, true) > l.urgency(0.1, 0.02, true));
        assert!(l.urgency(0.1, 0.8, true) > l.urgency(0.1, 0.8, false));
        assert_eq!(l.size(0.9, 1., 65536), Some([256, 256]));
        assert_eq!(l.size(0.009, 0.3, 65536), Some([32, 64]));
        for available in [0, 20, 1023, 1024, 1527, 16384, 35000, u32::MAX] {
            for aspect in [0.1, 1., 2., 6.] {
                match l.size(0.8, aspect, available) {
                    None => assert!(available < 1024),
                    Some([w, h]) => assert!(w * h <= available.min(l.pixels)),
                }
            }
        }
    }
}
