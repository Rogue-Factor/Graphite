//! A road's surface widths are relative to the inspector width. A junction may
//! have a different width on each incident segment, even at the same anchor.
use kurbo::{Arc, BezPath, Circle, ParamCurve, PathSeg, Point, Shape};
use std::collections::BTreeMap;
use std::f64::consts::TAU;
use std::fmt::Write;
use vector_types::vector::{PointId, SegmentId};

#[derive(Default, Clone, Debug)]
pub struct RoadProfile {
	pub crossings: Vec<Crossing>,
	widths: BTreeMap<u64, (u64, [f64; 2])>,
	levels: BTreeMap<u64, i32>,
	bevels: BTreeMap<u64, f64>,
	corners: BTreeMap<(u64, u64, u64), f64>,
}

impl RoadProfile {
	// Keep the IDs as decimal integers, including across JSON/JS round trips.
	pub fn decode(value: &str) -> Self {
		let mut profile = Self::default();
		for row in value.lines() {
			if let Some(value) = row.strip_prefix("cross ") {
				if let Some(c) = Crossing::parse(value) {
					profile.crossings.push(c);
				}
				continue;
			}
			if let Some(rest) = row.strip_prefix("corner ") {
				let mut parts = rest.split_whitespace();
				if let (Some(p), Some(a), Some(b), Some(r)) = (parts.next(), parts.next(), parts.next(), parts.next())
					&& let (Ok(p), Ok(a), Ok(b), Ok(r)) = (p.parse(), a.parse(), b.parse(), r.parse::<f64>())
					&& r.is_finite()
					&& r >= 0.
				{
					profile.corners.insert((p, a, b), r);
				}
				continue;
			}
			if let Some(rest) = row.strip_prefix("bevel ")
				&& let Some((id, value)) = rest.split_once(' ')
				&& let (Ok(id), Ok(value)) = (id.parse(), value.parse::<f64>())
				&& value.is_finite()
				&& value > 0.
			{
				profile.bevels.insert(id, value);
				continue;
			}
			let mut parts = row.split_whitespace();
			if let Some(rest) = row.strip_prefix("level ")
				&& let Some((id, value)) = rest.split_once(' ')
				&& let (Ok(id), Ok(value)) = (id.parse(), value.parse())
			{
				profile.levels.insert(id, value);
				continue;
			}
			let mut next = || parts.next().unwrap_or("");
			if let (Ok(segment), Ok(start), Ok(a), Ok(b)) = (next().parse(), next().parse(), next().parse::<f64>(), next().parse::<f64>())
				&& a.is_finite()
				&& b.is_finite()
				&& a > 0.
				&& b > 0.
			{
				profile.widths.insert(segment, (start, [a, b]));
			}
		}
		profile
	}

	pub fn encode(&self) -> String {
		let mut text = String::new();
		for c in &self.crossings {
			let _ = writeln!(
				text,
				"cross {} {} {} {} {} {} {} {}|{}|{}",
				c.key,
				c.segment,
				c.peer,
				c.t,
				c.level,
				c.border,
				c.surface,
				c.order,
				c.mask.to_svg(),
				c.fill.to_svg()
			);
		}
		for (id, (start, [a, b])) in &self.widths {
			let _ = writeln!(text, "{id} {start} {a} {b}");
		}
		for (id, level) in &self.levels {
			let _ = writeln!(text, "level {id} {level}");
		}
		for (id, value) in &self.bevels {
			let _ = writeln!(text, "bevel {id} {value}");
		}
		for ((p, a, b), r) in &self.corners {
			let _ = writeln!(text, "corner {p} {a} {b} {r}");
		}
		text
	}

	pub fn bevel(&self, anchor: PointId) -> f64 {
		self.bevels.get(&anchor.inner()).copied().unwrap_or_default()
	}

	pub fn set_bevel(&mut self, anchor: PointId, radius: f64) {
		self.corners.retain(|&(p, _, _), _| p != anchor.inner());
		if radius > 0. && radius.is_finite() {
			self.bevels.insert(anchor.inner(), radius);
		} else {
			self.bevels.remove(&anchor.inner());
		}
	}

	pub fn has_bevel(&self, p: PointId) -> bool {
		self.bevel(p) > 0. || self.corners.range((p.inner(), 0, 0)..=(p.inner(), u64::MAX, u64::MAX)).next().is_some()
	}

	pub fn corner_radius(&self, p: PointId, [a, b]: [SegmentId; 2]) -> f64 {
		self.corners.get(&(p.inner(), a.inner(), b.inner())).copied().unwrap_or_else(|| self.bevel(p))
	}

	pub fn set_corner(&mut self, p: PointId, [a, b]: [SegmentId; 2], r: f64) {
		let key = (p.inner(), a.inner(), b.inner());
		if r == self.bevel(p) {
			self.corners.remove(&key);
		} else {
			self.corners.insert(key, r.max(0.));
		}
	}

	// A split replaces one segment by several. Only the piece touching
	// the original junction inherits its corner assignments.
	pub fn replace_arm(&mut self, p: PointId, old: SegmentId, new: SegmentId) {
		if self.corners.is_empty() {
			return;
		}
		self.corners = std::mem::take(&mut self.corners)
			.into_iter()
			.map(|((anchor, a, b), r)| {
				let replace = |id| if anchor == p.inner() && id == old.inner() { new.inner() } else { id };
				((anchor, replace(a), replace(b)), r)
			})
			.collect();
	}

	pub fn widths(&self, id: SegmentId, start: PointId, base: f64) -> [f64; 2] {
		let Some(&(first, mut factors)) = self.widths.get(&id.inner()) else { return [base; 2] };
		if first != start.inner() {
			factors.reverse();
		}
		factors.map(|factor| (factor * base).max(0.01))
	}

	pub fn level(&self, id: SegmentId) -> i32 {
		self.levels.get(&id.inner()).copied().unwrap_or_default()
	}

	pub fn set_level(&mut self, id: SegmentId, level: i32) {
		if level == 0 {
			self.levels.remove(&id.inner());
		} else {
			self.levels.insert(id.inner(), level);
		}
	}

	/// Permanently delete an arm after transferring any surviving corner settings.
	pub fn discard(&mut self, id: SegmentId) {
		self.crossings.retain(|c| c.segment != id.inner() && c.peer != id.inner());
		self.remove(id);
		self.corners.retain(|&(_, a, b), _| a != id.inner() && b != id.inner());
	}

	pub fn remove(&mut self, id: SegmentId) {
		self.levels.remove(&id.inner());
		self.widths.remove(&id.inner());
	}

	pub fn set(&mut self, id: SegmentId, start: PointId, widths: [f64; 2], base: f64) {
		if widths == [base; 2] {
			self.widths.remove(&id.inner());
		} else {
			self.widths.insert(id.inner(), (start.inner(), widths.map(|w| w / base)));
		}
	}
}

/// The convex hull of the two end discs is exactly the area swept by a
/// linearly changing radius along a straight line. Use the common tangents,
/// including when one disc contains the other. All contours wind alike.
pub fn footprint(a: Point, b: Point, [r, s]: [f64; 2]) -> BezPath {
	let delta = b - a;
	let distance = delta.hypot();
	if distance <= (r - s).abs() + 1e-9 {
		return Circle::new(if r >= s { a } else { b }, r.max(s)).to_path(0.01);
	}
	let angle = delta.atan2();
	let alpha = ((r - s) / distance).acos();
	let mut path = BezPath::new();
	for (center, radius, start, sweep) in [(b, s, angle - alpha, 2. * alpha), (a, r, angle + alpha, TAU - 2. * alpha)] {
		let p = center + kurbo::Vec2::from_angle(start) * radius;
		if path.is_empty() {
			path.move_to(p);
		} else {
			path.line_to(p);
		}
		Arc::new(center, (radius, radius), start, sweep, 0.).to_cubic_beziers(0.01, |a, b, c| path.curve_to(a, b, c));
	}
	path.close_path();
	path
}

/// Subdivide bends until the centerline is within a fraction of a pixel of
/// its chords. Keep interpolation in the curve parameter so splitting a
/// segment at a new junction preserves the original taper.
pub fn append_road(path: &mut BezPath, curve: PathSeg, radii: [f64; 2]) {
	fn append(path: &mut BezPath, curve: PathSeg, [a, b]: [f64; 2], depth: u8) {
		let start = curve.start();
		let end = curve.end();
		if depth < 12 && !matches!(curve, PathSeg::Line(_)) && [0.25, 0.5, 0.75].iter().any(|&t| curve.eval(t).distance(start.lerp(end, t)) > 0.08) {
			let (left, right) = curve.subdivide();
			let mid = (a + b) / 2.;
			append(path, left, [a, mid], depth + 1);
			append(path, right, [mid, b], depth + 1);
		} else {
			path.extend(footprint(start, end, [a, b]).elements().iter().copied());
		}
	}
	append(path, curve, radii, 0);
}

type Arm = (i32, PathSeg, [f64; 2], SegmentId);

// A circle tangent to both road edges has its center on both offset
// curves. For equal widths this follows the angle bisector. Account for
// the taper by tilting each normal by the local rate of radius change.
fn corner(a: Arm, b: Arm, radius: f64) -> Option<(Point, [f64; 2], [kurbo::Vec2; 2])> {
	let offset = |(_, curve, [r, s], _): Arm, t: f64, sign: f64| {
		let lo = (t - 0.0001).max(0.);
		let hi = (t + 0.0001).min(1.);
		let velocity = (curve.eval(hi) - curve.eval(lo)) / (hi - lo);
		let speed = velocity.hypot();
		if speed <= (s - r).abs() + 1e-8 {
			return None;
		}
		let dir = velocity / speed;
		let slope = (s - r) / speed;
		let n = dir.turn_90() * (sign * (1. - slope * slope).sqrt()) - dir * slope;
		Some((curve.eval(t) + n * (radius + r + (s - r) * t), n))
	};
	let mut ts = [0_f64; 2];
	for _ in 0..14 {
		let [t, u] = ts;
		let (p, n) = offset(a, t, 1.)?;
		let (q, m) = offset(b, u, -1.)?;
		let delta = q - p;
		if delta.hypot() < 0.0001 {
			return (n.cross(m) < -1e-6 && t > 0. && u > 0.).then_some((p, ts, [n, m]));
		}
		let tangent = |arm, t: f64, sign| {
			let lo = (t - 0.0001).max(0.);
			let hi = (t + 0.0001).min(1.);
			Some((offset(arm, hi, sign)?.0 - offset(arm, lo, sign)?.0) / (hi - lo))
		};
		let x = tangent(a, t, 1.)?;
		let y = tangent(b, u, -1.)?;
		let det = x.cross(y);
		if det.abs() < 1e-9 {
			return None;
		}
		ts = [(t + delta.cross(y) / det).clamp(0., 1.), (u + delta.cross(x) / det).clamp(0., 1.)];
	}
	None
}

fn fit_corner(a: Arm, b: Arm, requested: f64) -> Option<(Point, [f64; 2], [kurbo::Vec2; 2], f64)> {
	// Reduce oversized fillets to fit the available lengths.
	let mut radius = requested;
	let mut fit = corner(a, b, radius);
	if fit.is_none() {
		let (mut lo, mut hi) = (0., radius);
		for _ in 0..14 {
			let mid = (lo + hi) * 0.5;
			if let Some(valid) = corner(a, b, mid) {
				fit = Some(valid);
				lo = mid;
			} else {
				hi = mid;
			}
		}
		radius = lo;
	}
	let (center, ts, ns) = fit?;
	Some((center, ts, ns, radius))
}

// Return a handle on the actual arc, including the sharp (zero radius) case.
pub fn corner_handle(a: Arm, b: Arm, radius: f64) -> Option<(Point, kurbo::Vec2, f64)> {
	let (center, _, [n, m], r) = fit_corner(a, b, radius)?;
	let axis = (n + m).normalize();
	let point = center - axis * r;
	let gain = (1. / axis.dot(n) - 1.).max(0.15);
	Some((point, axis, gain))
}

pub fn round_junction(arms: &[Arm], anchor: PointId, profile: &RoadProfile, edge: f64, levels: &mut BTreeMap<i32, (BezPath, BezPath)>) {
	let mut sorted = arms.to_vec();
	let direction = |arm: &Arm| (arm.1.eval(0.001) - arm.1.start()).atan2();
	sorted.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| direction(a).total_cmp(&direction(b))));
	for group in sorted.chunk_by(|a, b| a.0 == b.0) {
		if group.len() < 2 {
			continue;
		}
		for (&a, &b) in group.iter().zip(group.iter().cycle().skip(1)) {
			let requested = profile.corner_radius(anchor, [a.3, b.3]);
			if requested <= 0. {
				continue;
			}
			let angle = (direction(&b) - direction(&a)).rem_euclid(TAU);
			if !(0.001..std::f64::consts::PI - 0.001).contains(&angle) {
				continue;
			}
			let Some((center, [t, u], [n, m], radius)) = fit_corner(a, b, requested) else { continue };
			let (outline, fill) = levels.get_mut(&a.0).unwrap();
			for (path, r) in [(fill, radius), (outline, radius - edge)] {
				if r <= 0. {
					continue;
				}
				path.move_to(a.1.start());
				for i in 1..=16 {
					path.line_to(a.1.eval(t * i as f64 / 16.));
				}
				path.line_to(center - n * r);
				let sweep = n.cross(m).atan2(n.dot(m));
				Arc::new(center, (r, r), (-n).atan2(), sweep, 0.).to_cubic_beziers(0.01, |x, y, z| path.curve_to(x, y, z));
				for i in (1..=16).rev() {
					path.line_to(b.1.eval(u * i as f64 / 16.));
				}
				path.close_path();
			}
		}
	}
}

// A crossing replaces only the common footprint in each layer. The two
// patches share a key but live in their respective local coordinate spaces.
#[derive(Clone, Debug)]
pub struct Crossing {
	pub key: u64,
	pub segment: u64,
	pub peer: u64,
	pub t: f64,
	pub level: i32,
	pub border: u32,
	pub surface: u32,
	pub order: u8,
	pub mask: BezPath,
	pub fill: BezPath,
}
impl Crossing {
	fn parse(value: &str) -> Option<Self> {
		let mut parts = value.split('|');
		let mut info = parts.next()?.split_whitespace();
		let c = Self {
			key: info.next()?.parse().ok()?,
			segment: info.next()?.parse().ok()?,
			peer: info.next()?.parse().ok()?,
			t: info.next()?.parse().ok()?,
			level: info.next()?.parse().ok()?,
			border: info.next()?.parse().ok()?,
			surface: info.next()?.parse().ok()?,
			order: info.next()?.parse().ok()?,
			mask: BezPath::from_svg(parts.next()?).ok()?,
			fill: BezPath::from_svg(parts.next()?).ok()?,
		};
		((0. ..=1.).contains(&c.t) && c.mask.is_finite() && c.fill.is_finite()).then_some(c)
	}
}

pub fn clip(a: &BezPath, b: &BezPath, intersection: bool) -> Option<BezPath> {
	use linesweeper::{BinaryOp, FillRule, binary_op};
	if a.is_empty() || b.is_empty() {
		return Some(if intersection { BezPath::new() } else { a.clone() });
	}
	let pieces = binary_op(a, b, FillRule::NonZero, if intersection { BinaryOp::Intersection } else { BinaryOp::Difference }).ok()?;
	let mut path = BezPath::new();
	for part in pieces.contours() {
		path.extend(part.path.elements().iter().copied());
	}
	Some(path)
}
