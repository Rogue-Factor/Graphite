//! Import only simple, compatible sibling roads. Keep layers with custom
//! chains, effects, transforms that change width, or distinct paint intact.
use super::*;
use crate::messages::portfolio::document::node_graph::node_inspector::input_chain;
use crate::messages::portfolio::document::utility_types::network_interface::LAYER_SECONDARY_INPUT_INDEX;
use std::collections::HashMap;

pub(super) fn import(document: &DocumentMessageHandler, layer: Layer, node: NodeId, profile: &mut Profile, other: Layer) -> Option<Vec<Change>> {
	let net = &document.network_interface;
	let meta = document.metadata();
	if layer == other || layer.parent(meta) != other.parent(meta) || other.has_children(meta) {
		return None;
	}
	let source = road_node(document, other)?;
	let (chain, stack) = input_chain(other.to_node(), LAYER_SECONDARY_INPUT_INDEX, net, &[])?;
	if stack.is_some() || chain.len() != 2 || chain[0] != source {
		return None;
	}
	let nodes = &net.document_network().nodes;
	for index in 2..=4 {
		if nodes[&source].inputs[index].as_value()? != nodes[&node].inputs[index].as_value()? {
			return None;
		}
	}
	let relative = meta.transform_to_document(layer).inverse() * meta.transform_to_document(other);
	if !relative.is_finite() || !relative.matrix2.abs_diff_eq(glam::DMat2::IDENTITY, 1e-7) {
		return None;
	}
	let source_profile = Profile::read(document, source)?;
	if !source_profile.data.crossings.is_empty() {
		return None;
	}
	let v = net.upstream_path_node_vector(other)?;
	let mut changes = Vec::new();
	let mut points = HashMap::new();
	let mut arms = HashMap::<PointId, Vec<(SegmentId, SegmentId)>>::new();
	for (old, pos) in v.anchors() {
		let id = PointId::generate();
		points.insert(old, id);
		changes.push(Change::InsertPoint {
			id,
			position: relative.transform_point2(pos),
		});
		profile.data.set_bevel(id, source_profile.data.bevel(old));
	}
	for (old, c, a, b) in v.segment_iter() {
		let w = source_profile.data.widths(old, a, source_profile.base);
		let change = profile.segment([points[&a], points[&b]], Some(Affine::new(relative.to_cols_array()) * c), w, source_profile.data.level(old), None);
		if let Change::InsertSegment { id, .. } = &change {
			for p in [a, b] {
				arms.entry(p).or_default().push((old, *id));
			}
		}
		changes.push(change);
	}
	for (point, links) in arms {
		if !source_profile.data.has_bevel(point) {
			continue;
		}
		for &(x, a) in &links {
			for &(y, b) in &links {
				if x != y {
					profile.data.set_corner(points[&point], [a, b], source_profile.data.corner_radius(point, [x, y]));
				}
			}
		}
	}
	Some(changes)
}

// Split both centerlines at each intentional same-level crossing.
pub(super) fn splice(vector: &VectorGeometry, profile: &mut Profile, moving: &Segments) -> Vec<Change> {
	let mut changes = Vec::new();
	let mut cuts = HashMap::<SegmentId, Vec<(f64, PointId)>>::new();
	let mut anchors = Vec::<(kurbo::Point, PointId)>::new();
	for (id, c, a, b) in vector.segment_iter().filter(|(id, ..)| moving.contains(id)) {
		for (other, d, x, y) in vector.segment_iter().filter(|(id, ..)| !moving.contains(id)) {
			if [x, y].contains(&a) || [x, y].contains(&b) || profile.data.level(id) != profile.data.level(other) {
				continue;
			}
			let mut hits = graphene_std::vector::algorithms::intersection::filtered_segment_intersections(c, d, Some(1e-6), Some(1e-7));
			for t in [0., 1.] {
				if d.nearest(c.eval(t), 1e-7).distance_sq < 1e-7 {
					hits.push(t);
				}
			}
			for t in hits {
				let pos = c.eval(t);
				let u = d.nearest(pos, 1e-7).t;
				let p = if t < 1e-6 {
					a
				} else if t > 1. - 1e-6 {
					b
				} else if u < 1e-6 {
					x
				} else if u > 1. - 1e-6 {
					y
				} else if let Some((_, p)) = anchors.iter().find(|(v, _)| v.distance(pos) < 1e-5) {
					*p
				} else {
					let p = PointId::generate();
					anchors.push((pos, p));
					changes.push(Change::InsertPoint { id: p, position: point_to_dvec2(pos) });
					p
				};
				if t > 1e-6 && t < 1. - 1e-6 {
					cuts.entry(id).or_default().push((t, p));
				}
				if u > 1e-6 && u < 1. - 1e-6 {
					cuts.entry(other).or_default().push((u, p));
				}
			}
		}
	}
	for (id, mut hits) in cuts {
		let Some((a, b, curve)) = vector.segment_points_from_id(id) else { continue };
		let w = profile.data.widths(id, a, profile.base);
		let level = profile.data.level(id);
		hits.sort_by(|a, b| a.0.total_cmp(&b.0));
		hits.dedup_by(|a, b| (a.0 - b.0).abs() < 1e-6);
		let mut from = (0., a);
		changes.push(Change::RemoveSegment { id });
		for to in hits.into_iter().chain([(1., b)]) {
			changes.push(profile.segment([from.1, to.1], Some(curve.subsegment(from.0..to.0)), [interpolate(w, from.0), interpolate(w, to.0)], level, Some(id)));
			from = to;
		}
		profile.data.discard(id);
	}
	changes
}
pub(super) fn moved(document: &DocumentMessageHandler, hit: Hit, responses: &mut VecDeque<Message>) {
	if road_node(document, hit.layer) != Some(hit.node) {
		return;
	}
	let Some(mut profile) = Profile::read(document, hit.node) else { return };
	let Some(mut v) = document.network_interface.upstream_path_node_vector(hit.layer) else { return };
	let moving = connected(&v, hit.id, true);
	for other in document.metadata().all_layers() {
		let mut candidate = profile.clone();
		let Some(extra) = import(document, hit.layer, hit.node, &mut candidate, other) else { continue };
		let mut merged = v.clone();
		apply(&mut merged, &extra);
		let added: Segments = extra.iter().filter_map(|c| if let Change::InsertSegment { id, .. } = c { Some(*id) } else { None }).collect();
		if !merged.segment_iter().filter(|(id, ..)| moving.contains(id)).any(|(id, c, ..)| {
			merged.segment_iter().any(|(x, d, ..)| {
				added.contains(&x)
					&& candidate.data.level(id) == candidate.data.level(x)
					&& (!graphene_std::vector::algorithms::intersection::filtered_segment_intersections(c, d, None, None).is_empty()
						|| [c.start(), c.end()].iter().any(|p| d.nearest(*p, 1e-7).distance_sq < 1e-7))
			})
		}) {
			continue;
		}
		profile = candidate;
		v = merged;
		for modification_type in extra {
			responses.add(GraphOperationMessage::Vector { layer: hit.layer, modification_type });
		}
		responses.add(NodeGraphMessage::DeleteNodes {
			node_ids: vec![other.to_node()],
			delete_children: true,
		});
	}
	for modification_type in splice(&v, &mut profile, &moving) {
		responses.add(GraphOperationMessage::Vector { layer: hit.layer, modification_type });
	}
	profile.save(hit.node, responses);
	responses.add(NodeGraphMessage::RunDocumentGraph);
}
pub(super) fn apply(v: &mut VectorGeometry, changes: &[Change]) {
	let mut delta = graphene_std::vector::VectorModification::default();
	for change in changes {
		delta.modify(change);
	}
	delta.apply(&mut v.vector, &mut v.paths);
}
