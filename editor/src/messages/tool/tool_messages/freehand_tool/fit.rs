use glam::DVec2;
use kurbo::{BezPath, Point};

// Freeze completed spans. Only the tail and a small neighborhood need refitting per frame.
const SPAN: usize = 64;
const WINDOW: usize = 10;

#[derive(Clone, Debug)]
pub(super) struct Trace {
	points: Vec<DVec2>,
	path: BezPath,
	frozen: usize,
	elements: usize,
	unit: f64,
	smooth: bool,
}

fn pt(p: DVec2) -> Point {
	Point::new(p.x, p.y)
}

impl Trace {
	pub(super) fn new(scale: f64, smooth: bool) -> Self {
		Self {
			points: Vec::new(),
			path: BezPath::new(),
			frozen: 0,
			elements: 0,
			unit: 1. / scale.max(1e-9),
			smooth,
		}
	}
	pub(super) fn push(&mut self, p: DVec2) -> bool {
		if !p.is_finite() || self.points.last() == Some(&p) {
			return false;
		}
		if self.points.is_empty() {
			self.path.move_to(pt(p));
			self.elements = 1;
		} else if !self.smooth {
			self.path.line_to(pt(p));
		}
		self.points.push(p);
		true
	}
	pub(super) fn path(&mut self) -> &BezPath {
		let n = self.points.len();
		if !self.smooth || n < 2 {
			return &self.path;
		}
		self.path.truncate(self.elements);
		// Keep both sides of the seam available for identical tangent estimates.
		while self.frozen + SPAN + WINDOW < n {
			let end = self.frozen + SPAN;
			self.span(self.frozen, end);
			self.frozen = end;
			self.elements = self.path.elements().len();
		}
		self.span(self.frozen, n - 1);
		&self.path
	}
	fn neighbors(&self, i: usize) -> (usize, usize) {
		let p = self.points[i];
		let r2 = (4. * self.unit).powi(2);
		let mut a = i;
		let mut b = i;
		while a > 0 && i - a < WINDOW && self.points[a].distance_squared(p) < r2 {
			a -= 1;
		}
		while b + 1 < self.points.len() && b - i < WINDOW && self.points[b].distance_squared(p) < r2 {
			b += 1;
		}
		(a, b)
	}
	fn corner(&self, i: usize) -> bool {
		let (a, b) = self.neighbors(i);
		let p = self.points[i];
		let u = p - self.points[a];
		let v = self.points[b] - p;
		// Require a sustained turn and a local change in direction. Single pixel stairs
		// on a diagonal have aligned incoming and outgoing directions at the larger scale.
		a < i
			&& i < b
			&& u.length().min(v.length()) >= 3. * self.unit
			&& u.normalize_or_zero().dot(v.normalize_or_zero()) < 0.42
			&& (p - self.points[i - 1]).normalize_or_zero().dot((self.points[i + 1] - p).normalize_or_zero()) < 0.7
	}
	fn knot(&self, i: usize) -> DVec2 {
		let p = self.points[i];
		if i == 0 || i + 1 == self.points.len() || self.corner(i) {
			return p;
		}
		let (a, b) = self.neighbors(i);
		let mid = (self.points[a] + self.points[b]) * 0.5;
		p + ((mid - p) * 0.55).clamp_length_max(0.55 * self.unit)
	}
	fn tangent(&self, i: usize, outgoing: bool) -> DVec2 {
		let (mut a, mut b) = self.neighbors(i);
		if self.corner(i) {
			if outgoing { a = i } else { b = i }
		}
		(self.points[b] - self.points[a]).normalize_or_zero()
	}
	fn span(&mut self, start: usize, end: usize) {
		// Short or sparse polylines retain their exact anchors.
		if self.points.len() <= 4 {
			for p in &self.points[start + 1..=end] {
				self.path.line_to(pt(*p));
			}
			return;
		}
		let mut a = start;
		for i in start + 1..end {
			if self.corner(i) {
				self.fit(a, i);
				a = i;
			}
		}
		self.fit(a, end);
	}
	fn fit(&mut self, a: usize, b: usize) {
		let p = self.knot(a);
		let q = self.knot(b);
		let chord = q - p;
		let len = chord.length();
		let h = len / 3.;
		let c = p + self.tangent(a, true) * h;
		let d = q - self.tangent(b, false) * h;
		// Project onto the chord for a monotone parameterization. Split at the worst
		// sample instead of removing points at a fixed temporal rate.
		let mut split = None;
		let mut worst = (0.95 * self.unit).powi(2);
		let mut t = 0_f64;
		for i in a + 1..b {
			let raw = self.points[i];
			t = t.max(((raw - p).dot(chord) / len.powi(2)).clamp(0., 1.));
			let u = 1. - t;
			let curve = p * (u * u * u) + c * (3. * u * u * t) + d * (3. * u * t * t) + q * (t * t * t);
			let error = curve.distance_squared(raw);
			if error > worst {
				worst = error;
				split = Some(i);
			}
		}
		if let Some(i) = split {
			self.fit(a, i);
			self.fit(i, b);
		} else if b == a + 1 && len > 6. * self.unit {
			self.path.line_to(pt(q));
		} else {
			self.path.curve_to(pt(c), pt(d), pt(q));
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn test_freehand_corner_and_preview() {
		let mut trace = Trace::new(1., true);
		let mut direct = trace.clone();
		let corner = DVec2::new(140., 0.);
		for i in 0..=300 {
			let p = if i <= 140 { DVec2::new(i as f64, 0.) } else { DVec2::new(140., (i - 140) as f64) };
			trace.push(p);
			direct.push(p);
			if i % 4 == 0 {
				trace.path();
			}
		}
		let path = trace.path();
		assert_eq!(path, direct.path());
		assert!(path.elements().len() < 15);
		assert!(path.elements().iter().any(|e| e.end_point() == Some(pt(corner))));
		assert_eq!(path.elements().last().unwrap().end_point(), Some(Point::new(140., 160.)));
	}

	#[test]
	fn test_freehand_sample_error_and_endpoints() {
		use kurbo::ParamCurveNearest;
		let mut trace = Trace::new(2., true);
		let raw: Vec<_> = (0..=1024).map(|i| DVec2::new(i as f64 * 0.25, (i as f64 * 0.018).sin() * 12.)).collect();
		for &p in &raw {
			trace.push(p);
		}
		let path = trace.path();
		assert!(path.elements().len() < raw.len() / 4);
		assert_eq!(path.elements()[0].end_point(), Some(pt(raw[0])));
		assert_eq!(path.elements().last().unwrap().end_point(), Some(pt(raw[1024])));
		for p in raw {
			assert!(path.segments().any(|s| s.nearest(pt(p), 1e-5).distance_sq <= 0.25));
		}
	}
}
