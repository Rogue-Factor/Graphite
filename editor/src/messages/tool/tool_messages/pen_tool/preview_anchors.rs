use super::*;
use std::collections::HashMap;

type Hit = (LayerNodeIdentifier, PointId, DVec2);
type Cell = (i64, i64);

#[derive(Clone, Debug)]
struct Anchor {
	hit: Hit,
	viewport: DVec2,
	artboard: bool,
	order: usize,
}

#[derive(Default, Clone, Debug)]
pub(super) struct PreviewAnchors {
	state: Option<(u64, DAffine2)>,
	cells: Option<HashMap<Cell, Vec<Anchor>>>,
	last: Option<(DVec2, bool)>,
}

const RADIUS: f64 = crate::consts::SNAP_POINT_TOLERANCE;

fn cell(position: DVec2) -> Cell {
	((position.x / RADIUS).floor() as i64, (position.y / RADIUS).floor() as i64)
}

impl PreviewAnchors {
	fn refresh(&mut self, document: &DocumentMessageHandler) {
		let metadata = document.metadata();
		let current = (metadata.generation, metadata.document_to_viewport);
		if self.state != Some(current) {
			self.state = Some(current);
			self.cells = None;
			self.last = None;
		}
	}

	fn build(document: &DocumentMessageHandler) -> HashMap<Cell, Vec<Anchor>> {
		let network = &document.network_interface;
		let mut cells = HashMap::<Cell, Vec<Anchor>>::new();
		let mut order = 0;
		for layer in document.metadata().all_layers() {
			if !network.is_layer_visible(layer) {
				continue;
			}
			let Some(vector) = network.compute_modified_vector(layer) else { continue };
			let transform = document.metadata().transform_to_viewport_if_feeds(layer, network);
			let artboard = network.is_artboard(&layer.to_node(), &[]);
			for id in vector.anchor_points() {
				let Some(point) = vector.position_from_id(id) else { continue };
				let viewport = transform.transform_point2(point);
				cells.entry(cell(viewport)).or_default().push(Anchor {
					hit: (layer, id, point),
					viewport,
					artboard,
					order,
				});
				order += 1;
			}
		}
		cells
	}

	fn nearest(&mut self, document: &DocumentMessageHandler, position: DVec2, include_artboards: bool) -> Option<Hit> {
		self.refresh(document);
		let cells = self.cells.get_or_insert_with(|| Self::build(document));
		let (x, y) = cell(position);
		let mut best = None;
		let mut limit = RADIUS * RADIUS;
		let mut order = usize::MAX;
		for i in x.saturating_sub(1)..=x.saturating_add(1) {
			for j in y.saturating_sub(1)..=y.saturating_add(1) {
				let Some(bucket) = cells.get(&(i, j)) else { continue };
				for anchor in bucket {
					if anchor.artboard && !include_artboards {
						continue;
					}
					let distance = anchor.viewport.distance_squared(position);
					// Keep the original traversal's tie break and strict radius.
					if distance < limit || (best.is_some() && distance == limit && anchor.order < order) {
						best = Some(anchor.hit);
						limit = distance;
						order = anchor.order;
					}
				}
			}
		}
		best
	}

	pub(super) fn join(&mut self, document: &DocumentMessageHandler, position: DVec2) -> Option<Hit> {
		let hit = self.nearest(document, position, false);
		self.last = Some((position, hit.is_some()));
		hit
	}

	pub(super) fn close(&mut self, document: &DocumentMessageHandler, position: DVec2) -> bool {
		self.refresh(document);
		if let Some((query, found)) = self.last
			&& query == position
		{
			// Joining excludes artboards. Only their anchors still need checking on a miss.
			return found
				|| closest_point(
					document,
					position,
					RADIUS,
					document.metadata().all_layers().filter(|layer| document.network_interface.is_artboard(&layer.to_node(), &[])),
					|_| false,
				)
				.is_some();
		}
		self.nearest(document, position, true).is_some()
	}
}
