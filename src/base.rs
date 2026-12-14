//! A mold base round the inserts, from numbers alone: the plates of a two-plate mold and where
//! its pins go. No host calls: tested natively.
//!
//! From the top: the top clamp plate; the A plate, a frame holding the cavity insert; the B
//! plate, a frame holding the core insert (the two frames meet at the parting level); the
//! support plate under the core insert; two spacer rails along u, with the ejector retainer
//! plate and the ejector plate between them, at rest on the bottom clamp plate. The clamp plates
//! stand out past the rest along v, for the press's clamps.
//!
//! All in the mold's frame (u, v across, w the pull).

use crate::plan::Bounds;

/// The base's sizes, in mm.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sizes {
    /// The A and B plates round the inserts, on every side.
    pub margin: f64,
    /// How far the clamp plates stand out along v, each side.
    pub overhang: f64,
    pub clamp: f64,
    pub support: f64,
    pub ejector: f64,
    pub retainer: f64,
    /// How far the ejector plates travel to push the parts off.
    pub stroke: f64,
    pub guide: f64,
    pub return_pin: f64,
    pub knockout: f64,
    /// The clearance hole of the screws holding the plates together (0: none).
    pub screw: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plate {
    pub name: &'static str,
    pub bounds: Bounds,
    /// The ejector plates (they move), else fixed.
    pub moves: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub plates: Vec<Plate>,
    /// The A and B plates' pocket for the inserts (u, v): the inserts' block.
    pub pocket: Bounds,
    /// The guide pins (through the A and B plates), one moved off the pattern so the halves go
    /// together one way only.
    pub guides: Vec<(f64, f64)>,
    /// The return pins (from the retainer plate up through the support and B plates).
    pub returns: Vec<(f64, f64)>,
    /// The screws, each with the places it may go, best first: from the top clamp plate into
    /// the A plate (in the A plate's frame, one a side), and up through the bottom clamp plate,
    /// a rail and the support plate into the B plate (two a rail).
    pub top_screws: Vec<Vec<(f64, f64)>>,
    pub bottom_screws: Vec<Vec<(f64, f64)>>,
    /// Heights: the parting level, the support plate (bottom, top), the retainer plate's
    /// bottom, the whole stack (bottom, top).
    pub level: f64,
    pub support: (f64, f64),
    pub retainer_bottom: f64,
    pub stack: (f64, f64),
}

impl Plan {
    pub fn plate(&self, name: &str) -> &Plate {
        self.plates.iter().find(|p| p.name == name).expect("a plate of the plan")
    }
}

/// The base round the inserts' block `blk`, whose halves meet at `level`.
pub fn plan(blk: &Bounds, level: f64, s: &Sizes) -> Result<Plan, String> {
    let m = s.margin;
    if m < s.guide + 8.0 {
        return Err(format!("the plates round the inserts must be at least {} mm wide for the guide pins", s.guide + 8.0));
    }
    let inner_v = blk.size(1) - 4.0;
    if inner_v < 2.0 * (s.return_pin + 8.0) {
        return Err("the inserts are too narrow for the return pins between the rails".into());
    }
    let b = |min: [f64; 3], max: [f64; 3]| Bounds { min, max };
    let (u0, u1, v0, v1) = (blk.min[0] - m, blk.max[0] + m, blk.min[1] - m, blk.max[1] + m);
    let (bot, top) = (blk.min[2], blk.max[2]);
    let support = (bot - s.support, bot);
    // At rest the ejector plates sit on the bottom clamp plate, the stroke below the support
    // plate (and 2 mm more, so they never bottom out on it).
    let rails = s.ejector + s.retainer + s.stroke + 2.0;
    let rail_bottom = support.0 - rails;
    let stack = (rail_bottom - s.clamp, top + s.clamp);
    let (e0, e1) = (u0 + 5.0, u1 - 5.0);
    let (f0, f1) = (v0 + m + 2.0, v1 - m - 2.0);
    let plates = vec![
        Plate { name: "Top clamp plate", bounds: b([u0, v0 - s.overhang, top], [u1, v1 + s.overhang, stack.1]), moves: false },
        Plate { name: "A plate", bounds: b([u0, v0, level], [u1, v1, top]), moves: false },
        Plate { name: "B plate", bounds: b([u0, v0, bot], [u1, v1, level]), moves: false },
        Plate { name: "Support plate", bounds: b([u0, v0, support.0], [u1, v1, support.1]), moves: false },
        Plate { name: "Spacer rail 1", bounds: b([u0, v0, rail_bottom], [u1, v0 + m, support.0]), moves: false },
        Plate { name: "Spacer rail 2", bounds: b([u0, v1 - m, rail_bottom], [u1, v1, support.0]), moves: false },
        Plate { name: "Ejector plate", bounds: b([e0, f0, rail_bottom], [e1, f1, rail_bottom + s.ejector]), moves: true },
        Plate { name: "Ejector retainer plate", bounds: b([e0, f0, rail_bottom + s.ejector], [e1, f1, rail_bottom + s.ejector + s.retainer]), moves: true },
        Plate { name: "Bottom clamp plate", bounds: b([u0, v0 - s.overhang, stack.0], [u1, v1 + s.overhang, rail_bottom]), moves: false },
    ];
    let g = m / 2.0;
    let guides = vec![(u0 + g, v0 + g), (u1 - g, v0 + g), (u1 - g, v1 - g), (u0 + g + 4.0, v1 - g)];
    let rv = s.return_pin / 2.0 + 6.0;
    let returns = vec![(blk.min[0] - g, f0 + rv), (blk.max[0] + g, f0 + rv), (blk.max[0] + g, f1 - rv), (blk.min[0] - g, f1 - rv)];
    // Top screws mid-side in the A plate's frame (clear of the guide pins in its corners),
    // or a quarter of the way either side; bottom screws in each rail a quarter of the way in
    // from each end of the inserts, or nearer the middle.
    let (mu, mv) = (blk.mid(0), blk.mid(1));
    let (hu, hv) = (blk.size(0) / 2.0, blk.size(1) / 2.0);
    let along = |m: f64, h: f64| [0.0, 0.5, -0.5, 0.25, -0.25, 0.75, -0.75].map(|t| m + t * h);
    let top_screws = if s.screw > 0.0 {
        vec![
            along(mu, hu).iter().map(|&u| (u, v0 + g)).collect(),
            along(mu, hu).iter().map(|&u| (u, v1 - g)).collect(),
            along(mv, hv).iter().map(|&v| (u0 + g, v)).collect(),
            along(mv, hv).iter().map(|&v| (u1 - g, v)).collect(),
        ]
    } else {
        Vec::new()
    };
    let bottom_screws = if s.screw > 0.0 {
        let spots = |side: f64| [-0.5f64, 0.5].map(|t| [0.0f64, -0.2, 0.2, 0.35, -0.35].iter().map(|d| (mu + (t + d * t.signum()) * hu, side)).collect::<Vec<_>>());
        let [a, b] = spots(v0 + g);
        let [c, d] = spots(v1 - g);
        vec![a, b, c, d]
    } else {
        Vec::new()
    };
    Ok(Plan {
        plates,
        pocket: *blk,
        guides,
        returns,
        top_screws,
        bottom_screws,
        level,
        support,
        retainer_bottom: rail_bottom + s.ejector,
        stack,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sizes() -> Sizes {
        Sizes { margin: 20.0, overhang: 20.0, clamp: 15.0, support: 20.0, ejector: 15.0, retainer: 12.0, stroke: 20.0, guide: 12.0, return_pin: 10.0, knockout: 25.0, screw: 6.6 }
    }

    #[test]
    fn the_plates_stack_without_gaps_and_the_frames_meet_at_the_level() {
        let blk = Bounds { min: [-40.0, -30.0, -15.0], max: [40.0, 30.0, 27.0] };
        let p = plan(&blk, 0.22, &sizes()).unwrap();
        let w = |n: &str| (p.plate(n).bounds.min[2], p.plate(n).bounds.max[2]);
        assert_eq!(w("A plate"), (0.22, 27.0));
        assert_eq!(w("B plate"), (-15.0, 0.22));
        assert_eq!(w("Top clamp plate"), (27.0, 42.0));
        assert_eq!(w("Support plate"), (-35.0, -15.0));
        // Rails: ejector + retainer + stroke + 2.
        assert_eq!(w("Spacer rail 1"), (-35.0 - 49.0, -35.0));
        assert_eq!(w("Bottom clamp plate"), (-99.0, -84.0));
        assert_eq!(p.stack, (-99.0, 42.0));
        // The ejector plates sit between the rails, and the return pins on the retainer.
        let r = &p.plate("Ejector retainer plate").bounds;
        assert!(r.min[1] >= p.plate("Spacer rail 1").bounds.max[1]);
        assert!(p.returns.iter().all(|&(u, v)| u > r.min[0] && u < r.max[0] && v > r.min[1] && v < r.max[1]));
        // Clamp plates stand out along v.
        assert_eq!(p.plate("Top clamp plate").bounds.size(1), 60.0 + 40.0 + 40.0);
        // One guide pin is off the pattern.
        assert_ne!(p.guides[3].0 - p.guides[0].0, 0.0);
        // Screws: four into the A plate, mid-side in its frame; four up through the rails.
        assert_eq!(p.top_screws.len(), 4);
        assert_eq!(p.top_screws[0][0], (0.0, -40.0));
        assert_eq!(p.bottom_screws.len(), 4);
        let rail = &p.plate("Spacer rail 1").bounds;
        assert!(p.bottom_screws[0].iter().all(|&(u, v)| v > rail.min[1] && v < rail.max[1] && u > rail.min[0] && u < rail.max[0]));
        // Clear of the guide pins.
        let near = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).hypot(a.1 - b.1) < 6.0 + 3.3 + 2.0;
        assert!(p.top_screws.iter().chain(&p.bottom_screws).all(|c| p.guides.iter().all(|&g| !near(c[0], g))));
    }

    #[test]
    fn too_thin_a_margin_for_the_guide_pins_is_refused() {
        let blk = Bounds { min: [-40.0, -30.0, -15.0], max: [40.0, 30.0, 27.0] };
        assert!(plan(&blk, 0.0, &Sizes { margin: 10.0, ..sizes() }).is_err());
    }
}
