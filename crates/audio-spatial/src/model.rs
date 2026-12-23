//! Canonical spatial model (master blueprint section 6, "Coordinate model").
//!
//! One internal convention, converted to library conventions only in the adapters below.
//!
//! * Right-handed Cartesian, metres: **+x right, +y up, -z forward** (listener looks down -z).
//! * Listener forward is -z, up is +y; the listener sits at the origin.
//! * Spherical: **azimuth in degrees, 0 = straight ahead, positive clockwise seen from above
//!   (towards the listener's right)**, range (-180, 180]; **elevation in degrees, 0 = horizontal,
//!   positive up**, range [-90, 90]; distance in metres.
//! * Speaker positions use the same spherical form; layouts are lists of (channel, position).
//!
//! Adapters: Steam Audio takes the same Cartesian axes (see `audio-hrtf::direction`); SOFA's
//! `SphericalContinuous` convention uses azimuth counter-clockwise from the front, 0..360, so it
//! needs `to_sofa_spherical` / `from_sofa_spherical`.

use audio_types::{ChannelLayout, SpeakerPosition};

/// Cartesian vector in the canonical frame (metres, or unit length for directions).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vec3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

/// A position relative to the listener, in the canonical spherical form.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spherical {
    pub azimuth_deg: f64,
    pub elevation_deg: f64,
    pub distance_m: f64,
}

/// Wrap an angle to (-180, 180].
pub fn wrap_deg(a: f64) -> f64 {
    let w = (a + 180.0).rem_euclid(360.0) - 180.0;
    if w == -180.0 {
        180.0
    } else {
        w
    }
}

impl Spherical {
    /// Build with normalised angles: azimuth wrapped, elevation clamped, distance non-negative.
    pub fn new(azimuth_deg: f64, elevation_deg: f64, distance_m: f64) -> Self {
        Self {
            azimuth_deg: wrap_deg(azimuth_deg),
            elevation_deg: elevation_deg.clamp(-90.0, 90.0),
            distance_m: distance_m.max(0.0),
        }
    }

    pub fn to_cartesian(self) -> Vec3 {
        let (az, el) = (
            self.azimuth_deg.to_radians(),
            self.elevation_deg.to_radians(),
        );
        let r = self.distance_m;
        Vec3 {
            x: r * az.sin() * el.cos(),
            y: r * el.sin(),
            z: -r * az.cos() * el.cos(),
        }
    }

    /// Azimuth is 0 at the pole and at the origin, where it is undefined.
    pub fn from_cartesian(v: Vec3) -> Self {
        let r = (v.x * v.x + v.y * v.y + v.z * v.z).sqrt();
        if r == 0.0 {
            return Self {
                azimuth_deg: 0.0,
                elevation_deg: 0.0,
                distance_m: 0.0,
            };
        }
        let el = (v.y / r).clamp(-1.0, 1.0).asin().to_degrees();
        let az = if v.x == 0.0 && v.z == 0.0 {
            0.0
        } else {
            v.x.atan2(-v.z).to_degrees()
        };
        Self::new(az, el, r)
    }

    /// SOFA `SphericalContinuous` (azimuth counter-clockwise, 0..360, elevation, metres).
    pub fn to_sofa_spherical(self) -> [f64; 3] {
        [
            (-self.azimuth_deg).rem_euclid(360.0),
            self.elevation_deg,
            self.distance_m,
        ]
    }

    pub fn from_sofa_spherical(p: [f64; 3]) -> Self {
        Self::new(-p[0], p[1], p[2])
    }

    /// Direction of this source as seen by a listener whose head is turned `yaw_deg` clockwise
    /// (positive = turned right): the source moves the opposite way in the head frame.
    pub fn relative_to_yaw(self, yaw_deg: f64) -> Self {
        Self::new(
            self.azimuth_deg - yaw_deg,
            self.elevation_deg,
            self.distance_m,
        )
    }
}

/// ITU-R BS.775 / BS.2051 style placement of a logical speaker, at a nominal radius.
/// `None` for the LFE, which has no direction.
pub fn speaker_direction(p: SpeakerPosition, layout: ChannelLayout) -> Option<Spherical> {
    use SpeakerPosition::*;
    let az = match p {
        Lfe => return None,
        FrontCenter => 0.0,
        FrontLeft => -30.0,
        FrontRight => 30.0,
        SideLeft => -90.0,
        FrontLeftOfCenter => -15.0,
        FrontRightOfCenter => 15.0,
        TopFrontLeft => -45.0,
        TopFrontRight => 45.0,
        TopBackLeft => -135.0,
        TopBackRight => 135.0,
        SideRight => 90.0,
        // Rear speakers sit at 110 degrees in 5.1 (they are the surrounds) and 150 in 7.1.
        BackLeft => {
            if matches!(
                layout,
                ChannelLayout::Surround71 | ChannelLayout::Surround714
            ) {
                -150.0
            } else {
                -110.0
            }
        }
        BackRight => {
            if matches!(
                layout,
                ChannelLayout::Surround71 | ChannelLayout::Surround714
            ) {
                150.0
            } else {
                110.0
            }
        }
    };
    // Mono is a centre source; a mono layout is not a stereo pair.
    let el = match p {
        TopFrontLeft | TopFrontRight | TopBackLeft | TopBackRight => TOP_ELEVATION_DEG,
        _ => 0.0,
    };
    Some(Spherical::new(az, el, NOMINAL_RADIUS_M))
}

pub const NOMINAL_RADIUS_M: f64 = 2.0;
/// How high the overhead speakers of a 7.1.4 layout sit (ITU-R BS.2051).
pub const TOP_ELEVATION_DEG: f64 = 45.0;

/// One channel of a speaker layout.
#[derive(Clone, Debug, PartialEq)]
pub struct LayoutChannel {
    pub name: String,
    /// `None` for the LFE (no direction).
    pub position: Option<Spherical>,
}

/// A speaker layout: named standard, or custom (blueprint 3.2 "custom layouts").
#[derive(Clone, Debug, PartialEq)]
pub struct SpeakerLayout {
    pub name: String,
    pub channels: Vec<LayoutChannel>,
}

impl SpeakerLayout {
    pub fn standard(layout: ChannelLayout) -> Self {
        let channels = layout
            .positions()
            .iter()
            .map(|&p| LayoutChannel {
                name: p.short_name().to_string(),
                position: speaker_direction(p, layout),
            })
            .collect();
        Self {
            name: layout.to_string(),
            channels,
        }
    }

    /// Validate a custom layout: at least one channel, unique names, finite positions, at most
    /// one LFE-style (directionless) channel per name rule is not imposed, distances above zero.
    pub fn validate(&self) -> Result<(), String> {
        if self.channels.is_empty() {
            return Err("layout has no channels".into());
        }
        for (i, c) in self.channels.iter().enumerate() {
            if c.name.trim().is_empty() {
                return Err(format!("channel {i} has no name"));
            }
            if self.channels[..i].iter().any(|o| o.name == c.name) {
                return Err(format!("duplicate channel name '{}'", c.name));
            }
            if let Some(p) = c.position {
                let finite = p.azimuth_deg.is_finite()
                    && p.elevation_deg.is_finite()
                    && p.distance_m.is_finite();
                if !finite {
                    return Err(format!("channel '{}' has a non-finite position", c.name));
                }
                if p.distance_m <= 0.0 {
                    return Err(format!(
                        "channel '{}' must be at a distance above zero",
                        c.name
                    ));
                }
                if !(-90.0..=90.0).contains(&p.elevation_deg) {
                    return Err(format!("channel '{}' elevation is outside -90..90", c.name));
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn axes_follow_the_documented_convention() {
        let front = Spherical::new(0.0, 0.0, 1.0).to_cartesian();
        assert!(near(front.x, 0.0) && near(front.y, 0.0) && near(front.z, -1.0));
        let right = Spherical::new(90.0, 0.0, 1.0).to_cartesian();
        assert!(near(right.x, 1.0) && near(right.z, 0.0));
        let up = Spherical::new(0.0, 90.0, 1.0).to_cartesian();
        assert!(near(up.y, 1.0));
        let back = Spherical::new(180.0, 0.0, 1.0).to_cartesian();
        assert!(near(back.z, 1.0));
    }

    #[test]
    fn cartesian_round_trip() {
        for az in [-179.0, -90.0, -30.0, 0.0, 45.0, 110.0, 180.0] {
            for el in [-60.0, 0.0, 35.0, 89.0] {
                let s = Spherical::new(az, el, 2.5);
                let r = Spherical::from_cartesian(s.to_cartesian());
                assert!(near(r.azimuth_deg, s.azimuth_deg), "az {az} el {el}: {r:?}");
                assert!(near(r.elevation_deg, s.elevation_deg));
                assert!(near(r.distance_m, 2.5));
            }
        }
    }

    #[test]
    fn matches_the_hrtf_crate_direction_formula() {
        // audio-hrtf: x = sin(az) cos(el), y = sin(el), z = -cos(az) cos(el).
        let (az, el) = (37.0_f64, 20.0_f64);
        let v = Spherical::new(az, el, 1.0).to_cartesian();
        let (a, e) = (az.to_radians(), el.to_radians());
        assert!(
            near(v.x, a.sin() * e.cos()) && near(v.y, e.sin()) && near(v.z, -a.cos() * e.cos())
        );
    }

    #[test]
    fn sofa_azimuth_is_counter_clockwise() {
        // 30 degrees to the right is 330 in SOFA; left 30 is 30.
        assert!(near(
            Spherical::new(30.0, 0.0, 1.0).to_sofa_spherical()[0],
            330.0
        ));
        assert!(near(
            Spherical::new(-30.0, 0.0, 1.0).to_sofa_spherical()[0],
            30.0
        ));
        let back = Spherical::from_sofa_spherical([330.0, 10.0, 1.4]);
        assert!(
            near(back.azimuth_deg, 30.0)
                && near(back.elevation_deg, 10.0)
                && near(back.distance_m, 1.4)
        );
    }

    #[test]
    fn wrap_and_clamp() {
        assert!(near(wrap_deg(190.0), -170.0));
        assert!(near(wrap_deg(-180.0), 180.0));
        assert!(near(wrap_deg(540.0), 180.0));
        let s = Spherical::new(10.0, 120.0, -3.0);
        assert!(near(s.elevation_deg, 90.0) && near(s.distance_m, 0.0));
    }

    #[test]
    fn head_turn_moves_sources_the_opposite_way() {
        // Turn the head 30 degrees right: a source dead ahead is now 30 degrees to the left.
        let s = Spherical::new(0.0, 0.0, 2.0).relative_to_yaw(30.0);
        assert!(near(s.azimuth_deg, -30.0));
    }

    #[test]
    fn standard_layouts_match_the_hrtf_crate_placement() {
        let l51 = SpeakerLayout::standard(ChannelLayout::Surround51);
        let az: Vec<Option<f64>> = l51
            .channels
            .iter()
            .map(|c| c.position.map(|p| p.azimuth_deg))
            .collect();
        assert_eq!(
            az,
            vec![
                Some(-30.0),
                Some(30.0),
                Some(0.0),
                None,
                Some(-110.0),
                Some(110.0)
            ]
        );
        let l71 = SpeakerLayout::standard(ChannelLayout::Surround71);
        let az: Vec<Option<f64>> = l71
            .channels
            .iter()
            .map(|c| c.position.map(|p| p.azimuth_deg))
            .collect();
        assert_eq!(
            az,
            vec![
                Some(-30.0),
                Some(30.0),
                Some(0.0),
                None,
                Some(-150.0),
                Some(150.0),
                Some(-90.0),
                Some(90.0)
            ]
        );
        assert!(l71.validate().is_ok());
    }

    #[test]
    fn custom_layout_validation_gives_useful_errors() {
        let mk = |name: &str, p: Option<Spherical>| LayoutChannel {
            name: name.into(),
            position: p,
        };
        let ok = Spherical::new(0.0, 0.0, 2.0);
        let empty = SpeakerLayout {
            name: "x".into(),
            channels: vec![],
        };
        assert!(empty.validate().unwrap_err().contains("no channels"));
        let dup = SpeakerLayout {
            name: "x".into(),
            channels: vec![mk("A", Some(ok)), mk("A", Some(ok))],
        };
        assert!(dup.validate().unwrap_err().contains("duplicate"));
        let zero = SpeakerLayout {
            name: "x".into(),
            channels: vec![mk("A", Some(Spherical::new(0.0, 0.0, 0.0)))],
        };
        assert!(zero.validate().unwrap_err().contains("above zero"));
        let nan = SpeakerLayout {
            name: "x".into(),
            channels: vec![mk(
                "A",
                Some(Spherical {
                    azimuth_deg: f64::NAN,
                    elevation_deg: 0.0,
                    distance_m: 1.0,
                }),
            )],
        };
        assert!(nan.validate().unwrap_err().contains("non-finite"));
    }
}
