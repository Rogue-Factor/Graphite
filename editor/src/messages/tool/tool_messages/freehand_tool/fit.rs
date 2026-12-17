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
	/// Finish once on release. During the drag the normal incremental preview remains in use.
	pub(super) fn finish(&mut self, ultra: bool) -> &BezPath {
		if !ultra || !self.smooth || self.points.len() < 5 {
			return self.path();
		}
		let mut length = 0.;
		for pair in self.points.windows(2) {
			length += pair[0].distance(pair[1]);
		}
		if !length.is_finite() || length <= self.unit {
			return self.path();
		}

		// Uniform arc-length samples give the same weight to slow and fast motions.
		// Limit memory even for extreme transforms or widely separated events.
		let spans = ((length / (12. * self.unit)).ceil() as usize).clamp(4, self.points.len().min(65536));
		let count = spans * 6;
		let mut samples = Vec::with_capacity(count + 1);
		let mut edge = 1;
		let mut offset = 0.;
		let mut size = self.points[0].distance(self.points[1]);
		for i in 0..=count {
			let at = length * (i as f64 / count as f64);
			while edge + 1 < self.points.len() && offset + size < at {
				offset += size;
				edge += 1;
				size = self.points[edge - 1].distance(self.points[edge]);
			}
			let t = if size > 0. { ((at - offset) / size).clamp(0., 1.) } else { 0. };
			samples.push(self.points[edge - 1].lerp(self.points[edge], t));
		}
		samples[count] = *self.points.last().unwrap();
		// A symmetric Gaussian with reflected ends avoids shortening the stroke.
		let weights: [f64; 18] = std::array::from_fn(|i| (-0.5 * ((i + 1) as f64 / 6.).powi(2)).exp());
		let norm = 1. + 2. * weights.iter().sum::<f64>();
		let mut knots = Vec::with_capacity(spans + 1);
		knots.push(samples[0]);
		for i in (6..count).step_by(6) {
			let mut sum = samples[i];
			for (j, &w) in weights.iter().enumerate() {
				let r = j + 1;
				let left = if r > i { 2. * samples[0] - samples[r - i] } else { samples[i - r] };
				let right = if i + r > count { 2. * samples[count] - samples[2 * count - i - r] } else { samples[i + r] };
				sum += (left + right) * w;
			}
			knots.push(sum / norm);
		}
		knots.push(samples[count]);
		// Use one shared tangent on both sides of each knot.
		let tangent = |i: usize| {
			if i == 0 {
				return knots[1] - knots[0];
			}
			if i == spans {
				return knots[i] - knots[i - 1];
			}
			let a = knots[i] - knots[i - 1];
			let b = knots[i + 1] - knots[i];
			((a + b) * 0.5).clamp_length_max(a.length().min(b.length()))
		};
		let mut path = BezPath::new();
		path.move_to(pt(knots[0]));
		for i in 1..=spans {
			path.curve_to(pt(knots[i - 1] + tangent(i - 1) / 3.), pt(knots[i] - tangent(i) / 3.), pt(knots[i]));
		}
		self.path = path;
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
	#[test]
	fn test_freehand_ultra_reduces_ripple_after_release() {
		let mut trace = Trace::new(1., true);
		for i in 0..=400 {
			trace.push(DVec2::new(i as f64, 3. * (i as f64 * std::f64::consts::PI / 8.).sin()));
		}
		let preview = trace.path().clone();
		assert_eq!(trace.finish(false), &preview);
		let result = trace.finish(true);
		assert!(result.elements().len() < preview.elements().len());
		assert_eq!(result.elements().first(), preview.elements().first());
		assert_eq!(result.elements().last().unwrap().end_point(), preview.elements().last().unwrap().end_point());
		assert!(result.elements().iter().all(|e| e.end_point().unwrap().y.abs() < 0.1));
	}
	#[test]
	fn test_freehand_ultra_short_strokes() {
		let mut trace = Trace::new(1., true);
		for i in 0..=8 {
			trace.push(DVec2::new(i as f64, 0.));
			let result = trace.finish(true);
			assert_eq!(result.elements().last().unwrap().end_point(), Some(Point::new(i as f64, 0.)));
		}
	}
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
