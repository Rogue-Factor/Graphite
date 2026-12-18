//! A flip exchanges the two painted footprints only inside the common area.
//! Keep patches in layer coordinates so unrelated layers never change order.
use super::*;
use graphene_std::vector::algorithms::intersection::filtered_segment_intersections;
use graphene_std::vector_nodes::road_profile::{Crossing, clip};
use std::collections::HashMap;

#[derive(Copy, Clone)]
struct Arm {
	node: NodeId,
	segment: SegmentId,
	ends: [PointId; 2],
	level: i32,
	local: PathSeg,
	world: PathSeg,
	transform: Affine,
	widths: [f64; 2],
	edge: f64,
	border: u32,
	surface: u32,
}
impl Arm {
	fn path(&self, outline: bool) -> BezPath {
		let mut path = BezPath::new();
		append_road(&mut path, self.local, self.widths.map(|w| w * 0.5 + if outline { self.edge } else { 0. }));
		self.transform * path
	}
}
fn arms(document: &DocumentMessageHandler, near: Option<DVec2>) -> Vec<Arm> {
	let mut all = Vec::new();
	for layer in document.metadata().all_layers() {
		if let Some(mouse) = near
			&& let Some([a, b]) = document.metadata().bounding_box_viewport(layer)
			&& mouse.distance(mouse.clamp(a, b)) > 24.
		{
			continue;
		}
		let Some(node) = road_node(document, layer) else { continue };
		let Some(profile) = Profile::read(document, node) else { continue };
		let Some(geometry) = document.network_interface.upstream_path_node_vector(layer) else { continue };
		let transform = Affine::new(document.metadata().transform_to_document(layer).to_cols_array());
		if !transform.inverse().is_finite() {
			continue;
		}
		let inputs = &document.network_interface.document_network().nodes[&node].inputs;
		let paint = |i: usize| match inputs[i].as_value() {
			Some(TaggedValue::Color(c)) => Some(u32::from_be_bytes(SRGBA8::from(*c).into())),
			_ => None,
		};
		let (Some(border), Some(surface), Some(TaggedValue::Number(edge))) = (paint(4), paint(3), inputs[2].as_value()) else {
			continue;
		};
		for (segment, local, a, b) in geometry.segment_iter() {
			let world = transform * local;
			if let Some(mouse) = near {
				let view = Affine::new(document.metadata().document_to_viewport.to_cols_array()) * world;
				if !view.bounding_box().inflate(24., 24.).contains(dvec2_to_point(mouse)) {
					continue;
				}
			}
			all.push(Arm {
				node,
				segment,
				ends: [a, b],
				local,
				world,
				transform,
				level: profile.data.level(segment),
				widths: profile.data.widths(segment, a, profile.base),
				edge: *edge,
				border,
				surface,
			});
		}
	}
	all
}

#[derive(Clone, Copy)]
pub(super) struct Site {
	arms: [Arm; 2],
	t: [f64; 2],
	pub pos: DVec2,
}
fn intersections(a: Arm, b: Arm) -> Vec<Site> {
	if a.node == b.node && a.ends.iter().any(|p| b.ends.contains(p)) {
		return Vec::new();
	}
	filtered_segment_intersections(a.world, b.world, Some(1e-6), Some(1e-7))
		.into_iter()
		.filter_map(|t| {
			let pos = a.world.eval(t);
			let near = b.world.nearest(pos, 1e-7);
			(near.distance_sq < 1e-6).then_some(Site {
				arms: [a, b],
				t: [t, near.t],
				pos: point_to_dvec2(pos),
			})
		})
		.collect()
}
pub(super) fn nearest(document: &DocumentMessageHandler, mouse: DVec2) -> Option<Site> {
	let all = arms(document, Some(mouse));
	let mut best = 21.;
	let mut result = None;
	for (i, &a) in all.iter().enumerate() {
		for &b in &all[i + 1..] {
			for site in intersections(a, b) {
				let p = document.metadata().document_to_viewport.transform_point2(site.pos);
				let d = p.distance(mouse);
				if d < best {
					best = d;
					result = Some(site);
				}
			}
		}
	}
	result
}
fn install(profiles: &mut HashMap<NodeId, Profile>, site: Site, key: u64, top: usize) -> bool {
	let [a, b] = site.arms;
	let Some(common) = clip(&a.path(true), &b.path(true), true) else { return false };
	// Two curved roads can cross several times. Only exchange the contour at this hit.
	let mut mask = BezPath::new();
	let mut path = BezPath::new();
	for &el in common.elements() {
		path.push(el);
		if matches!(el, kurbo::PathEl::ClosePath) {
			if path.contains(dvec2_to_point(site.pos)) {
				mask = path;
				break;
			}
			path = BezPath::new();
		}
	}
	if mask.is_empty() {
		return false;
	}
	let mut patches = Vec::new();
	for (i, arm) in site.arms.into_iter().enumerate() {
		let before = if a.node == b.node { usize::from(b.level > a.level) } else { 0 };
		let swap = before != top;
		let source = site.arms[if swap { 1 - i } else { i }];
		let Some(fill) = clip(&source.path(false), &mask, true) else { return false };
		patches.push((
			arm.node,
			Crossing {
				key,
				segment: arm.segment.inner(),
				peer: site.arms[1 - i].segment.inner(),
				t: site.t[i],
				level: arm.level,
				border: source.border,
				surface: source.surface,
				order: u8::from(i == top),
				mask: arm.transform.inverse() * mask.clone(),
				fill: arm.transform.inverse() * fill,
			},
		));
	}
	for (node, patch) in patches {
		profiles.get_mut(&node).unwrap().data.crossings.push(patch);
	}
	true
}
pub(super) fn flip(document: &DocumentMessageHandler, site: Site, responses: &mut VecDeque<Message>) {
	let [a, b] = site.arms;
	let mut profiles = HashMap::new();
	for arm in [a, b] {
		let Some(p) = Profile::read(document, arm.node) else { return };
		profiles.insert(arm.node, p);
	}
	let old = profiles[&a.node]
		.data
		.crossings
		.iter()
		.find(|c| c.segment == a.segment.inner() && c.peer == b.segment.inner() && (c.t - site.t[0]).abs() < 1e-4);
	let top = old.map_or_else(|| if a.node == b.node && b.level > a.level { 0 } else { 1 }, |c| usize::from(c.order == 1));
	let key = old.map_or_else(|| SegmentId::generate().inner(), |c| c.key);
	for p in profiles.values_mut() {
		p.data.crossings.retain(|c| c.key != key);
	}
	if !install(&mut profiles, site, key, top) {
		return;
	}
	responses.add(DocumentMessage::StartTransaction);
	for (node, profile) in profiles {
		profile.save(node, responses);
	}
	responses.add(NodeGraphMessage::RunDocumentGraph);
	responses.add(DocumentMessage::EndTransaction);
}

// Recompute only on commit. A temporary separation during a drag must not
// erase an override. Match crossings by segment pair and nearest parameter.
pub(super) fn refresh(document: &DocumentMessageHandler, responses: &mut VecDeque<Message>) {
	let all = arms(document, None);
	let mut profiles = HashMap::new();
	let mut original = HashMap::new();
	let mut old = Vec::new();
	for arm in &all {
		if profiles.contains_key(&arm.node) {
			continue;
		}
		if let Some(mut p) = Profile::read(document, arm.node) {
			original.insert(arm.node, p.data.encode());
			old.append(&mut p.data.crossings);
			profiles.insert(arm.node, p);
		}
	}
	let mut used = std::collections::HashSet::new();
	// Sweep left to right so an edit in a grid doesn't compare every pair.
	let mut boxes = all.iter().enumerate().map(|(i, a)| (a.world.bounding_box().inflate(0.001, 0.001), i)).collect::<Vec<_>>();
	boxes.sort_by(|a, b| a.0.x0.total_cmp(&b.0.x0));
	for (n, &(bounds, i)) in boxes.iter().enumerate() {
		for &(other, j) in &boxes[n + 1..] {
			if other.x0 > bounds.x1 {
				break;
			}
			if other.y0 > bounds.y1 || bounds.y0 > other.y1 {
				continue;
			}
			let (a, b) = (all[i.min(j)], all[i.max(j)]);
			if a.node != b.node && !old.iter().any(|c| c.segment == a.segment.inner() && c.peer == b.segment.inner()) {
				continue;
			}
			for site in intersections(a, b) {
				let last = old
					.iter()
					.filter(|c| c.segment == a.segment.inner() && c.peer == b.segment.inner() && !used.contains(&c.key))
					.min_by(|x, y| (x.t - site.t[0]).abs().total_cmp(&(y.t - site.t[0]).abs()));
				if let Some(c) = last {
					used.insert(c.key);
					install(&mut profiles, site, c.key, usize::from(c.order == 0));
				} else if a.node == b.node && a.level == b.level {
					install(&mut profiles, site, SegmentId::generate().inner(), 0);
				}
			}
		}
	}
	for (node, p) in profiles {
		if original[&node] != p.data.encode() {
			p.save(node, responses);
		}
	}
}

pub(super) fn hints(document: &DocumentMessageHandler, overlay: &mut OverlayContext, legs: &[(PathSeg, [f64; 2])], bypass: bool) {
	let Some((first, _)) = legs.first() else { return };
	let roads = arms(document, None);
	let level = roads.iter().find(|a| a.world.nearest(first.start(), 1e-6).distance_sq < 1e-8).map_or(0, |a| a.level);
	let view = document.metadata().document_to_viewport;
	for (curve, _) in legs {
		let rect = curve.bounding_box().inflate(0.1, 0.1);
		for a in &roads {
			if rect.intersect(a.world.bounding_box().inflate(0.1, 0.1)).area() <= 0. {
				continue;
			}
			let color = if !bypass && a.level == level { "#029857" } else { "#007bad" };
			for t in filtered_segment_intersections(*curve, a.world, None, None) {
				overlay.circle(view.transform_point2(point_to_dvec2(curve.eval(t))), 6., Some(color), Some("#ffffff"));
			}
		}
	}
}

pub(super) fn move_hints(document: &DocumentMessageHandler, overlay: &mut OverlayContext, hit: Hit) {
	let Some(v) = document.network_interface.upstream_path_node_vector(hit.layer) else { return };
	let moving = connected(&v, hit.id, true);
	let roads = arms(document, None);
	let view = document.metadata().document_to_viewport;
	let selected = |arm: &&Arm| arm.node == hit.node && moving.contains(&arm.segment);
	for a in roads.iter().filter(selected) {
		for b in roads.iter().filter(|b| !selected(b) && b.level == a.level) {
			for site in intersections(*a, *b) {
				overlay.circle(view.transform_point2(site.pos), 6., Some("#029857"), Some("#ffffff"));
			}
		}
	}
}
