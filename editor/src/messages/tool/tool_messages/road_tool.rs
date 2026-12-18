mod crossings;
mod join;
use super::distance_tool::{distance_label, label};
use super::tool_prelude::*;
use crate::messages::portfolio::document::node_graph::document_node_definitions::{DefinitionIdentifier, resolve_proto_node_type};
use crate::messages::portfolio::document::overlays::utility_types::OverlayContext;
use crate::messages::portfolio::document::utility_types::document_metadata::LayerNodeIdentifier as Layer;
use crate::messages::tool::common_functionality::graph_modification_utils::NodeGraphLayer;
use graph_craft::document::{NodeId, NodeInput, value::TaggedValue};
use graphene_std::Color;
use graphene_std::color::SRGBA8;
use graphene_std::vector::click_target::ClickTarget;
use graphene_std::vector::misc::{dvec2_to_point, point_to_dvec2};
use graphene_std::vector::style::FillChoice;
use graphene_std::vector::{PointId, SegmentId, VectorGeometry, VectorModificationType as Change};
use graphene_std::vector_nodes::road_profile::{RoadProfile, append_road};
use kurbo::{Affine, BezPath, CubicBez, Line, ParamCurve, ParamCurveArclen, ParamCurveNearest, PathSeg, Shape};

#[derive(ExtractField)]
pub struct RoadTool {
	repair: [Option<f64>; 2],
	network_width: bool,
	wheel: Option<(u64, SegmentId, usize)>,
	bypass: bool,
	points: Vec<DVec2>,
	tangents: Vec<DVec2>,
	placing: Option<DVec2>,
	widths: Vec<f64>,
	width: f64,
	edge: f64,
	surface: Color,
	border: Color,
	mode: usize,
	section: Option<(Hit, [f64; 7])>,
	point: Option<PointId>,
	branch_layer: Option<Layer>,
	drag: Option<Gesture>,
	// Empty when translation can move the entire layer. Topology stays fixed until release.
	drag_points: Vec<PointId>,
	details: bool,
	dragging: bool,
	parent: Option<Layer>,
	pending_style: Option<Vec<NodeId>>,
	document: Option<DocumentId>,
}

impl Default for RoadTool {
	fn default() -> Self {
		Self {
			repair: [None; 2],
			network_width: false,
			wheel: None,
			bypass: false,
			points: Vec::new(),
			tangents: Vec::new(),
			placing: None,
			widths: Vec::new(),
			width: 18.,
			edge: 2.,
			surface: SRGBA8::new(245, 215, 133, 255).into(),
			border: Color::BLACK,
			mode: 9,
			details: false,
			dragging: false,
			drag_points: Vec::new(),
			section: None,
			point: None,
			branch_layer: None,
			drag: None,
			parent: None,
			pending_style: None,
			document: None,
		}
	}
}

#[impl_message(Message, ToolMessage, Road)]
#[cfg_attr(feature = "wasm", derive(tsify::Tsify))]
#[derive(PartialEq, Clone, Debug, serde::Serialize, serde::Deserialize)]
pub enum RoadToolMessage {
	FlipCrossing,
	WheelIdle,
	RefreshCrossings,
	JoinMoved,
	Overlays { context: OverlayContext },
	Move,
	Place,
	Release,
	Wheel { level: bool },
	Step { up: bool },
	Branch,
	Right,
	DeletePoint,
	DeleteBranch,
	InsertPoint,
	Bend,
	Details,
	Finish,
	Back,
	Abort,
	Apply,
	Sync,
	Mode { index: usize },
	Edit { field: usize, value: f64 },
	Width { value: f64 },
	Edge { value: f64 },
	Surface { color: Option<Color> },
	Border { color: Option<Color> },
}

impl ToolMetadata for RoadTool {
	fn icon_name(&self) -> String {
		"VectorRoadTool".into()
	}
	fn tooltip_label(&self) -> String {
		"Road Tool".into()
	}
	fn tooltip_description(&self) -> String {
		"Click to draw or select. Shift-click to branch. Drag to move. Ctrl-drag to bend. Drag edges to resize. Scroll to resize.".into()
	}
	fn tool_type(&self) -> ToolType {
		ToolType::Road
	}
}
impl ToolEditTarget for RoadTool {
	fn edit_target(&self) -> EditTarget {
		EditTarget::path()
	}
}
impl ToolContextMenu for RoadTool {
	fn context_menu_available(&self) -> bool {
		false
	}
}
impl ToolTransition for RoadTool {
	fn event_to_message_map(&self) -> EventToMessageMap {
		EventToMessageMap {
			overlay_provider: Some(|context| RoadToolMessage::Overlays { context }.into()),
			canvas_transformed: Some(RoadToolMessage::Move.into()),
			tool_abort: Some(RoadToolMessage::Abort.into()),
			switched_to_another_tool: Some(RoadToolMessage::Abort.into()),
			selection_changed: Some(RoadToolMessage::Sync.into()),
			graph_changed: Some(RoadToolMessage::Sync.into()),
			..Default::default()
		}
	}
}
impl LayoutHolder for RoadTool {
	fn layout(&self) -> Layout {
		use RoadToolMessage as M;
		let modes = [
			"Join",
			"Above",
			"Below",
			"Avoid",
			"Width point",
			"Raise section",
			"Lower section",
			"Reset level",
			"Edit section",
			"Auto",
		]
		.into_iter()
		.enumerate()
		.map(|(index, name)| MenuListEntry::new(name.to_string()).label(name).on_commit(move |_| M::Mode { index }.into()))
		.collect();
		let swatch = |color: Color| ColorInput::new(FillChoice::Solid(SRGBA8::from(color))).allow_none(false).narrow(true).sizing(WidgetSizing::fixed(42));
		let mode = DropdownInput::new(vec![modes])
			.selected_index(Some(self.mode as u32))
			.tooltip_label("Crossings")
			.tooltip_description(
				"Above and Below create separate layers. Raise or lower a section between anchors within one Road layer. Equal levels merge. Edit section controls widths, level, bend and junction rounding.",
			)
			.widget_instance();
		let details = TextButton::new(if self.details { "Done" } else { "Details" }).on_update(|_| M::Details.into()).widget_instance();
		if !self.details {
			let hint = if self.section.is_some() {
				"Delete point · Hold Shift to preview cut · Shift+Delete stretch · Right-click to branch"
			} else if self.points.is_empty() {
				"Click to draw · Drag for curves · Double-click to add point · Right-click road to branch"
			} else {
				"Drag a new point for curves · Wheel width · Right-click finish · Backspace undo point"
			};
			return Layout(vec![LayoutGroup::row(vec![
				details,
				Separator::new(SeparatorStyle::Unrelated).widget_instance(),
				TextLabel::new(hint).widget_instance(),
			])]);
		}
		if self.mode == 8 || (self.mode == 9 && self.section.is_some()) {
			let mut row = vec![details, mode];
			let Some((_, values)) = self.section else {
				row.push(TextLabel::new("Click a centerline near the end you want to edit").widget_instance());
				return Layout(vec![LayoutGroup::row(row)]);
			};
			for (field, (name, tip)) in [
				("Near width", "Width at the highlighted end of this section"),
				("Far width", "Width at the opposite end of this section"),
				("Level", "Stacking within this Road layer. Equal levels merge."),
				("Bend", "Signed midpoint offset from the straight line. Use the Path tool for independent handles."),
				("All bevels", "Reset every corner at the blue anchor to this radius."),
				("Left", "Left bevel looking from the blue anchor toward the other end."),
				("Right", "Right bevel looking from the blue anchor toward the other end."),
			]
			.into_iter()
			.enumerate()
			{
				let available = field < 5 || values[field] >= 0.;
				let input = NumberInput::new(available.then_some(values[field]))
					.disabled(!available)
					.tooltip_description(tip)
					.sizing(WidgetSizing::fixed(78));
				let input = match field {
					0 | 1 => input.min(0.01).unit(" px"),
					2 => input.int(),
					4..=6 => input.min(0.).unit(" px"),
					_ => input.unit(" px"),
				};
				row.push(Separator::new(SeparatorStyle::Unrelated).widget_instance());
				row.push(TextLabel::new(name).widget_instance());
				row.push(
					input
						.on_update(move |n: &NumberInput| {
							M::Edit {
								field,
								value: n.value.unwrap_or(values[field]),
							}
							.into()
						})
						.widget_instance(),
				);
			}
			return Layout(vec![LayoutGroup::row(row)]);
		}
		Layout(vec![LayoutGroup::row(vec![
			details,
			mode,
			Separator::new(SeparatorStyle::Unrelated).widget_instance(),
			TextLabel::new("Width").widget_instance(),
			NumberInput::new(Some(self.width))
				.tooltip_description("Surface width at the next point. To edit an existing road, choose Width point and click its centerline.")
				.min(0.01)
				.unit(" px")
				.on_update(|n: &NumberInput| M::Width { value: n.value.unwrap_or(18.) }.into())
				.widget_instance(),
			swatch(self.surface)
				.tooltip_label("Road surface")
				.on_update(|c: &ColorInput| {
					M::Surface {
						color: c.value.as_solid().map(Color::from),
					}
					.into()
				})
				.widget_instance(),
			Separator::new(SeparatorStyle::Unrelated).widget_instance(),
			TextLabel::new("Edge").widget_instance(),
			NumberInput::new(Some(self.edge))
				.min(0.)
				.unit(" px")
				.on_update(|n: &NumberInput| M::Edge { value: n.value.unwrap_or(2.) }.into())
				.widget_instance(),
			swatch(self.border)
				.tooltip_label("Road border")
				.on_update(|c: &ColorInput| {
					M::Border {
						color: c.value.as_solid().map(Color::from),
					}
					.into()
				})
				.widget_instance(),
			Separator::new(SeparatorStyle::Unrelated).widget_instance(),
			TextButton::new("Apply to selection")
				.tooltip_description("Scale all widths proportionally and update the edge and colors of selected roads.")
				.on_update(|_| M::Apply.into())
				.widget_instance(),
		])])
	}
}

pub(super) fn road_node(document: &DocumentMessageHandler, layer: Layer) -> Option<NodeId> {
	let network = &document.network_interface;
	if !network.is_layer_visible(layer) || layer.ancestors(document.metadata()).any(|id| id != Layer::ROOT_PARENT && network.is_locked(&id.to_node(), &[])) {
		return None;
	}
	NodeGraphLayer::new(layer, network).upstream_visible_node_id_from_name_in_layer(&DefinitionIdentifier::ProtoNode(graphene_std::vector_nodes::road::IDENTIFIER))
}

fn selected_roads(document: &DocumentMessageHandler) -> Vec<NodeId> {
	document
		.network_interface
		.selected_nodes()
		.selected_layers_except_artboards(&document.network_interface)
		.filter_map(|layer| road_node(document, layer))
		.collect()
}

#[derive(Clone)]
struct Profile {
	base: f64,
	data: RoadProfile,
}

impl Profile {
	fn read(document: &DocumentMessageHandler, node: NodeId) -> Option<Self> {
		let inputs = &document.network_interface.document_network().nodes.get(&node)?.inputs;
		let TaggedValue::Number(width) = inputs.get(1)?.as_value()? else { return None };
		let TaggedValue::String(value) = inputs.get(5)?.as_value()? else { return None };
		Some(Self {
			base: width.max(0.01),
			data: RoadProfile::decode(value),
		})
	}
	fn save(&self, node_id: NodeId, responses: &mut VecDeque<Message>) {
		responses.add(NodeGraphMessage::SetInputValue {
			node_id,
			input_index: 5,
			value: Box::new(TaggedValue::String(self.data.encode())),
		});
	}
	fn segment(&mut self, points: [PointId; 2], curve: Option<PathSeg>, widths: [f64; 2], level: i32, original: Option<SegmentId>) -> Change {
		let id = SegmentId::generate();
		if let Some(old) = original {
			for p in points {
				self.data.replace_arm(p, old, id);
			}
		}
		self.data.set_level(id, level);
		self.data.set(id, points[0], widths, self.base);
		let handles = match curve {
			Some(PathSeg::Cubic(c)) => [Some(point_to_dvec2(c.p1) - point_to_dvec2(c.p0)), Some(point_to_dvec2(c.p2) - point_to_dvec2(c.p3))],
			Some(PathSeg::Quad(q)) => [
				Some((point_to_dvec2(q.p1) - point_to_dvec2(q.p0)) * 2. / 3.),
				Some((point_to_dvec2(q.p1) - point_to_dvec2(q.p2)) * 2. / 3.),
			],
			_ => [None, None],
		};
		Change::InsertSegment { id, points, handles }
	}
}

fn interpolate([a, b]: [f64; 2], t: f64) -> f64 {
	a + (b - a) * t.clamp(0., 1.)
}

// A dragged point supplies symmetric incoming and outgoing control handles.
// A plain click remains a corner. Use the chord at an unhandled end.
fn road_leg(a: DVec2, b: DVec2, outgoing: DVec2, incoming: DVec2) -> PathSeg {
	let chord = (b - a) / 3.;
	if outgoing == DVec2::ZERO && incoming == DVec2::ZERO {
		return PathSeg::Line(Line::new(dvec2_to_point(a), dvec2_to_point(b)));
	}
	let p = a + if outgoing == DVec2::ZERO { chord } else { outgoing };
	let q = b - if incoming == DVec2::ZERO { chord } else { incoming };
	PathSeg::Cubic(CubicBez::new(dvec2_to_point(a), dvec2_to_point(p), dvec2_to_point(q), dvec2_to_point(b)))
}

// Split each intersected centerline once, sharing actual anchors with the branch.
// Work in the target layer's coordinates so transformed roads remain editable.
fn route(points: &[DVec2], widths: &[f64], curves: &[PathSeg], existing: Option<&VectorGeometry>, profile: &mut Profile) -> (Vec<Change>, bool) {
	let mut changes = Vec::new();
	let mut anchors = Vec::<(DVec2, PointId)>::new();
	let mut legs = vec![Vec::<(f64, PointId)>::new(); points.len() - 1];
	let mut joined = false;
	let elevation = existing
		.and_then(|v| {
			v.segment_iter()
				.find(|(_, curve, ..)| curve.nearest(dvec2_to_point(points[0]), 1e-6).distance_sq < 1e-8)
				.map(|(id, ..)| profile.data.level(id))
		})
		.unwrap_or(0);
	if let Some(vector) = existing {
		for (id, curve, start, end) in vector.segment_iter() {
			if profile.data.level(id) != elevation {
				continue;
			}
			let mut cuts = Vec::new();
			for (index, &leg) in curves.iter().enumerate() {
				let mut hits: Vec<_> = graphene_std::vector::algorithms::intersection::filtered_segment_intersections(curve, leg, Some(1e-6), Some(1e-7))
					.into_iter()
					.map(|t| (t.clamp(0., 1.), leg.nearest(curve.eval(t), 1e-7).t))
					.collect();
				for (t, p) in [(0., leg.start()), (1., leg.end())] {
					let near = curve.nearest(p, 1e-6);
					if near.distance_sq < 1e-8 {
						hits.push((near.t, t));
					}
				}
				for (t, u) in hits {
					joined = true;
					let pos = point_to_dvec2(curve.eval(t));
					let anchor = if t < 1e-7 {
						start
					} else if t > 1. - 1e-7 {
						end
					} else if let Some((_, a)) = anchors.iter().find(|(p, _)| pos.distance_squared(*p) < 1e-8) {
						*a
					} else {
						let a = PointId::generate();
						changes.push(Change::InsertPoint { id: a, position: pos });
						a
					};
					anchors.push((pos, anchor));
					legs[index].push((u, anchor));
					if anchor != start && anchor != end {
						cuts.push((t, anchor));
					}
				}
			}
			if cuts.is_empty() {
				continue;
			}
			cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
			cuts.dedup_by_key(|(_, a)| *a);
			let original = profile.data.widths(id, start, profile.base);
			let level = profile.data.level(id);
			profile.data.remove(id);
			changes.push(Change::RemoveSegment { id });
			let mut from = (0., start);
			for to in cuts.into_iter().chain([(1., end)]) {
				changes.push(profile.segment(
					[from.1, to.1],
					Some(curve.subsegment(from.0..to.0)),
					[interpolate(original, from.0), interpolate(original, to.0)],
					level,
					Some(id),
				));
				from = to;
			}
		}
	}
	let mut ids = Vec::new();
	for &position in points {
		let id = anchors.iter().find(|(p, _)| p.distance_squared(position) < 1e-8).map(|(_, a)| *a).unwrap_or_else(|| {
			let id = PointId::generate();
			anchors.push((position, id));
			changes.push(Change::InsertPoint { id, position });
			id
		});
		ids.push(id);
	}
	for (i, cuts) in legs.iter_mut().enumerate() {
		cuts.push((0., ids[i]));
		cuts.push((1., ids[i + 1]));
		cuts.sort_by(|x, y| x.0.total_cmp(&y.0));
		cuts.dedup_by_key(|(_, id)| *id);
		let w = [widths[i], widths[i + 1]];
		for pair in cuts.windows(2) {
			let [(t, a), (u, b)] = [pair[0], pair[1]];
			if a == b || u - t < 1e-9 {
				continue;
			}
			changes.push(profile.segment([a, b], Some(curves[i].subsegment(t..u)), [interpolate(w, t), interpolate(w, u)], elevation, None));
		}
	}
	(changes, joined)
}

// Both deletion and resizing stop at true junctions. A geometric crossing
// without a shared anchor is not a junction.
type Segments = std::collections::HashSet<SegmentId>;
fn connected(vector: &VectorGeometry, seed: SegmentId, through_forks: bool) -> Segments {
	let mut graph = std::collections::HashMap::<PointId, Vec<SegmentId>>::new();
	let mut ends = std::collections::HashMap::new();
	for (id, _, a, b) in vector.segment_iter() {
		graph.entry(a).or_default().push(id);
		graph.entry(b).or_default().push(id);
		ends.insert(id, [a, b]);
	}
	let mut result = Segments::new();
	let mut stack = vec![seed];
	let mut seen = std::collections::HashSet::new();
	while let Some(id) = stack.pop() {
		if !result.insert(id) {
			continue;
		}
		if let Some(pair) = ends.get(&id) {
			for p in pair {
				if seen.insert(*p) && (through_forks || graph[p].len() == 2) {
					stack.extend(graph[p].iter().copied())
				}
			}
		}
	}
	result
}
struct Branch {
	segments: std::collections::HashSet<SegmentId>,
	points: Vec<PointId>,
	roots: Vec<PointId>,
}

impl Branch {
	fn trace(vector: &VectorGeometry, hit: SegmentId, selected: Option<PointId>) -> Option<Self> {
		let (a, b, _) = vector.segment_points_from_id(hit)?;
		let mut graph = std::collections::HashMap::<PointId, Vec<(SegmentId, PointId)>>::new();
		for (id, _, x, y) in vector.segment_iter() {
			graph.entry(x).or_default().push((id, y));
			graph.entry(y).or_default().push((id, x));
		}
		let mut segments = std::collections::HashSet::from([hit]);
		let mut points = Vec::new();
		let mut roots = Vec::new();
		for mut p in [a, b] {
			let mut previous = hit;
			loop {
				let arms = graph.get(&p)?;
				if arms.len() > 2 {
					if selected == Some(p) || roots.contains(&p) {
						return None;
					}
					roots.push(p);
					break;
				}
				points.push(p);
				if arms.len() == 1 {
					break;
				}
				let &(next, q) = arms.iter().find(|(id, _)| *id != previous)?;
				if !segments.insert(next) {
					return None;
				}
				previous = next;
				p = q;
			}
		}
		(!roots.is_empty()).then_some(Self { segments, points, roots })
	}
}

#[derive(Clone, Copy)]
struct Hit {
	layer: Layer,
	node: NodeId,
	id: SegmentId,
	t: f64,
	position: DVec2,
}

#[derive(Clone, Copy)]
enum Gesture {
	Translate {
		origin: DVec2,
		previous: DVec2,
		layer: Layer,
		first: PointId,
		second: Option<PointId>,
		inverse: glam::DAffine2,
	},
	Width(WidthDrag),
	Adjust {
		field: usize,
		origin: DVec2,
		axis: DVec2,
		base: f64,
	},
}

#[derive(Clone, Copy)]
struct WidthDrag {
	index: usize,
	mouse: DVec2,
	axis: DVec2,
	widths: [f64; 2],
}

impl WidthDrag {
	fn preview(self, mouse: DVec2) -> [f64; 2] {
		let delta = 2. * (mouse - self.mouse).dot(self.axis) / self.axis.length_squared();
		let mut widths = self.widths;
		if self.index == 2 {
			let mean = (widths[0] + widths[1]) / 2.;
			widths = widths.map(|w| (w * ((mean + delta) / mean)).max(0.01));
		} else {
			widths[self.index] = (widths[self.index] + delta).max(0.01);
		}
		widths
	}
}

// Recover the original cubic when removing an inserted point. For a
// hand-drawn corner, fit one cubic with the surviving end tangents.
fn reconnect(left: PathSeg, right: PathSeg) -> PathSeg {
	let a = left.to_cubic();
	let b = right.to_cubic();
	let l = (a.p3 - a.p2).hypot();
	let r = (b.p1 - b.p0).hypot();
	let t = l / (l + r);
	if t > 1e-7 && t < 1. - 1e-7 {
		let candidate = CubicBez::new(a.p0, a.p0 + (a.p1 - a.p0) / t, b.p3 + (b.p2 - b.p3) / (1. - t), b.p3);
		let tolerance = 1e-7 * (1. + a.p0.distance(b.p3));
		if [0.25, 0.5, 0.75, 1.]
			.into_iter()
			.all(|u| candidate.eval(t * u).distance(a.eval(u)) < tolerance && candidate.eval(t + (1. - t) * u).distance(b.eval(u)) < tolerance)
		{
			return if matches!((left, right), (PathSeg::Line(_), PathSeg::Line(_))) {
				PathSeg::Line(Line::new(a.p0, b.p3))
			} else {
				PathSeg::Cubic(candidate)
			};
		}
	}
	let tangent = |v: kurbo::Vec2, fallback: kurbo::Vec2| {
		if v.hypot() > 1e-8 {
			v.normalize()
		} else if fallback.hypot() > 1e-8 {
			fallback.normalize()
		} else {
			kurbo::Vec2::ZERO
		}
	};
	let x = tangent(a.p1 - a.p0, a.p3 - a.p0);
	let y = tangent(b.p2 - b.p3, b.p0 - b.p3);
	let len = left.arclen(0.01);
	let total = len + right.arclen(0.01);
	let chord = a.p0.distance(b.p3);
	if total < 1e-8 || chord < 1e-8 {
		return PathSeg::Line(Line::new(a.p0, b.p3));
	}
	let split = (len / total).clamp(0.001, 0.999);
	let base = CubicBez::new(a.p0, a.p0, b.p3, b.p3);
	let (mut xx, mut xy, mut yy, mut px, mut py) = (0., 0., 0., 0., 0.);
	for i in 1..20 {
		let u = i as f64 / 20.;
		let target = if u < split { a.eval(u / split) } else { b.eval((u - split) / (1. - split)) };
		let delta = target - base.eval(u);
		let h = x * (3. * u * (1. - u) * (1. - u));
		let k = y * (3. * u * u * (1. - u));
		xx += h.dot(h);
		xy += h.dot(k);
		yy += k.dot(k);
		px += h.dot(delta);
		py += k.dot(delta);
	}
	let det = xx * yy - xy * xy;
	let length = |num: f64| if det > 1e-10 { (num / det).clamp(chord / 12., chord * 0.85) } else { chord / 3. };
	PathSeg::Cubic(CubicBez::new(a.p0, a.p0 + x * length(px * yy - py * xy), b.p3 + y * length(py * xx - px * xy), b.p3))
}

fn overlaps(document: &DocumentMessageHandler, a: DVec2, b: DVec2, widths: [f64; 2], edge: f64) -> bool {
	overlaps_curve(document, road_leg(a, b, DVec2::ZERO, DVec2::ZERO), widths, edge)
}

fn overlaps_curve(document: &DocumentMessageHandler, curve: PathSeg, widths: [f64; 2], edge: f64) -> bool {
	let metadata = document.metadata();
	let network = &document.network_interface;
	let radii = widths.map(|w| w * 0.5 + edge + 1e-6);
	let mut path = BezPath::new();
	append_road(&mut path, curve, radii);
	let bounds = path.bounding_box();
	let min = DVec2::new(bounds.x0, bounds.y0);
	let max = DVec2::new(bounds.x1, bounds.y1);
	metadata.all_layers().any(|layer| {
		if !network.is_layer_visible(layer) || network.is_artboard(&layer.to_node(), &[]) {
			return false;
		}
		let Some([lo, hi]) = metadata.bounding_box_document_with_stroke_and_effects(layer) else {
			return false;
		};
		if max.cmplt(lo).any() || min.cmpgt(hi).any() {
			return false;
		}
		let Some(targets) = metadata.click_targets(layer) else { return false };
		let transform = metadata.transform_to_document(layer);
		let stroke = metadata.layer_appearance_attributes.get(&layer).and_then(|a| a.first_stroke_params());
		targets.iter().any(|target| {
			if target.intersect_path(|| path.segments(), transform) {
				return true;
			}
			let Some(stroke) = &stroke else { return false };
			let Some((geometry, placement)) = target.path_with_transform() else { return false };
			if stroke.weight <= 0. {
				return false;
			}
			use graphene_std::vector::style::{StrokeAlign, StrokeCap, StrokeJoin};
			let cap = match stroke.cap {
				StrokeCap::Butt => kurbo::Cap::Butt,
				StrokeCap::Round => kurbo::Cap::Round,
				StrokeCap::Square => kurbo::Cap::Square,
			};
			let join = match stroke.join {
				StrokeJoin::Miter => kurbo::Join::Miter,
				StrokeJoin::Bevel => kurbo::Join::Bevel,
				StrokeJoin::Round => kurbo::Join::Round,
			};
			let thickness = if stroke.align == StrokeAlign::Outside { stroke.weight * 2. } else { stroke.weight };
			let style = kurbo::Stroke::new(thickness).with_caps(cap).with_join(join).with_miter_limit(stroke.join_miter_limit);
			let outline = kurbo::stroke(geometry, &style, &kurbo::StrokeOpts::default(), 0.05);
			ClickTarget::new_with_path(outline, 0.).intersect_path(|| path.segments(), transform * placement)
		})
	})
}

impl RoadTool {
	fn inputs(&self) -> [TaggedValue; 4] {
		[
			TaggedValue::Number(self.width),
			TaggedValue::Number(self.edge),
			TaggedValue::Color(self.surface),
			TaggedValue::Color(self.border),
		]
	}

	fn sync(&mut self, document: &DocumentMessageHandler) {
		// A render or selection notification can arrive between editing the toolbar and Apply.
		let selection = selected_roads(document);
		if self.pending_style.as_ref() == Some(&selection) {
			return;
		}
		self.pending_style = None;
		let Some(id) = selection.first().copied() else { return };
		let Some(node) = document.network_interface.document_network().nodes.get(&id) else { return };
		if let Some(TaggedValue::Number(v)) = node.inputs.get(1).and_then(NodeInput::as_value) {
			self.width = *v;
		}
		if let Some(TaggedValue::Number(v)) = node.inputs.get(2).and_then(NodeInput::as_value) {
			self.edge = *v;
		}
		if let Some(TaggedValue::Color(v)) = node.inputs.get(3).and_then(NodeInput::as_value) {
			self.surface = *v;
		}
		if let Some(TaggedValue::Color(v)) = node.inputs.get(4).and_then(NodeInput::as_value) {
			self.border = *v;
		}
	}

	// Use the same swept outer contour as rendering, including the disc at
	// the first point. A centerline test alone misses tangencies and containment.
	fn blocked(&self, document: &DocumentMessageHandler, point: DVec2) -> bool {
		if self.mode != 3 {
			return false;
		}
		let Some(&start) = self.points.last() else {
			return overlaps(document, point, point, [self.width; 2], self.edge);
		};
		let curve = road_leg(start, point, *self.tangents.last().unwrap(), DVec2::ZERO);
		overlaps_curve(document, curve, [*self.widths.last().unwrap(), self.width], self.edge)
	}

	fn nearest(&self, document: &DocumentMessageHandler, mouse: DVec2) -> Option<Hit> {
		if !matches!(self.mode, 0 | 4..=9) {
			return None;
		}
		let mut best = f64::INFINITY;
		let mut hit = None;
		for layer in document.metadata().all_layers() {
			if let Some([min, max]) = document.metadata().bounding_box_viewport(layer)
				&& mouse.clamp(min, max).distance_squared(mouse) > best.min(100.)
			{
				continue;
			}
			let Some(node) = road_node(document, layer) else { continue };
			let Some(vector) = document.network_interface.upstream_path_node_vector(layer) else { continue };
			let transform = Affine::new(document.metadata().transform_to_viewport(layer).to_cols_array());
			let wide = matches!(self.mode, 8 | 9) && self.points.is_empty();
			let profile = if wide { Profile::read(document, node) } else { None };
			let edge = document
				.network_interface
				.document_network()
				.nodes
				.get(&node)
				.and_then(|n| n.inputs.get(2))
				.and_then(NodeInput::as_value)
				.and_then(|v| if let TaggedValue::Number(e) = v { Some(*e) } else { None })
				.unwrap_or(0.);
			for (id, seg, start, _) in vector.segment_iter() {
				let local = seg;
				let seg = transform * seg;
				let nearest = seg.nearest(dvec2_to_point(mouse), 1e-6);
				if nearest.distance_sq >= best {
					continue;
				}
				if nearest.distance_sq > 100. {
					let Some(profile) = &profile else { continue };
					let p = transform.inverse() * dvec2_to_point(mouse);
					let near = local.nearest(p, 1e-6);
					let radius = interpolate(profile.data.widths(id, start, profile.base), near.t) / 2. + edge;
					if near.distance_sq > (radius + 3. / transform.as_coeffs()[0].hypot(transform.as_coeffs()[1]).max(1e-6)).powi(2) {
						continue;
					}
				}
				best = nearest.distance_sq;
				let t = if self.mode == 4 && seg.start().distance(dvec2_to_point(mouse)) < 5. {
					0.
				} else if self.mode == 4 && seg.end().distance(dvec2_to_point(mouse)) < 5. {
					1.
				} else {
					nearest.t
				};
				hit = Some(Hit {
					layer,
					node,
					id,
					t,
					position: point_to_dvec2(seg.eval(t)),
				});
			}
		}
		hit
	}

	// Angles increase clockwise in document coordinates. A corner is shared
	// by the right side of its first arm and the left side of its second.
	fn sides(vector: &VectorGeometry, profile: &RoadProfile, anchor: PointId, id: SegmentId) -> [Option<[SegmentId; 2]>; 2] {
		let mut arms: Vec<_> = vector
			.segment_iter()
			.filter_map(|(other, c, a, b)| {
				if profile.level(other) != profile.level(id) {
					return None;
				}
				let d = if a == anchor {
					c.eval(0.001) - c.start()
				} else if b == anchor {
					c.eval(0.999) - c.end()
				} else {
					return None;
				};
				Some((d.atan2(), other))
			})
			.collect();
		arms.sort_by(|a, b| a.0.total_cmp(&b.0));
		let Some(i) = arms.iter().position(|a| a.1 == id) else { return [None, None] };
		let pair = |a: usize, b: usize| {
			let angle = (arms[b].0 - arms[a].0).rem_euclid(std::f64::consts::TAU);
			(0.001..std::f64::consts::PI - 0.001).contains(&angle).then_some([arms[a].1, arms[b].1])
		};
		[pair((i + arms.len() - 1) % arms.len(), i), pair(i, (i + 1) % arms.len())]
	}

	fn section_values(document: &DocumentMessageHandler, hit: Hit) -> Option<(Hit, [f64; 7])> {
		if road_node(document, hit.layer)? != hit.node {
			return None;
		}
		let profile = Profile::read(document, hit.node)?;
		let vector = document.network_interface.upstream_path_node_vector(hit.layer)?;
		let (a, b, curve) = vector.segment_points_from_id(hit.id)?;
		let mut widths = profile.data.widths(hit.id, a, profile.base);
		let chord = curve.end() - curve.start();
		if chord.hypot() < 1e-8 {
			return None;
		}
		let bend = (curve.eval(0.5) - curve.start()).dot(chord.normalize().turn_90());
		let anchor = if hit.t > 0.5 {
			widths.reverse();
			b
		} else {
			a
		};
		let [left, right] = Self::sides(&vector, &profile.data, anchor, hit.id).map(|pair| pair.map_or(-1., |ids| profile.data.corner_radius(anchor, ids)));
		Some((hit, [widths[0], widths[1], profile.data.level(hit.id) as f64, bend, profile.data.bevel(anchor), left, right]))
	}

	fn edit_section(&mut self, document: &DocumentMessageHandler, field: usize, value: f64, responses: &mut VecDeque<Message>) {
		let Some((hit, values)) = self.section else { return };
		if road_node(document, hit.layer) != Some(hit.node) || (field != 4 && values[field] == value) {
			return;
		}
		let Some(mut profile) = Profile::read(document, hit.node) else { return };
		let Some(vector) = document.network_interface.upstream_path_node_vector(hit.layer) else { return };
		let Some((a, b, curve)) = vector.segment_points_from_id(hit.id) else { return };
		let mut change = None;
		match field {
			0 | 1 => {
				let mut widths = profile.data.widths(hit.id, a, profile.base);
				widths[if hit.t > 0.5 { 1 - field } else { field }] = value.max(0.01);
				profile.data.set(hit.id, a, widths, profile.base);
			}
			2 => profile.data.set_level(hit.id, value.round() as i32),
			3 => {
				let d = point_to_dvec2(curve.end()) - point_to_dvec2(curve.start());
				let offset = d.normalize_or_zero().perp() * (value * 4. / 3.);
				let handles = if value == 0. { [None, None] } else { [Some(d / 3. + offset), Some(-d / 3. + offset)] };
				change = Some(Change::SetHandles { segment: hit.id, handles });
			}
			4 => profile.data.set_bevel(if hit.t > 0.5 { b } else { a }, value),
			5 | 6 => {
				let anchor = if hit.t > 0.5 { b } else { a };
				let Some(pair) = Self::sides(&vector, &profile.data, anchor, hit.id)[field - 5] else { return };
				profile.data.set_corner(anchor, pair, value);
			}
			_ => return,
		}
		if !self.dragging && self.wheel.is_none() {
			responses.add(DocumentMessage::StartTransaction);
		}
		if let Some(modification_type) = change {
			responses.add(GraphOperationMessage::Vector { layer: hit.layer, modification_type });
		} else {
			profile.save(hit.node, responses);
		}
		responses.add(NodeGraphMessage::RunDocumentGraph);
		if !self.dragging && self.wheel.is_none() {
			responses.add(DocumentMessage::EndTransaction);
		}
		if let Some((_, fields)) = &mut self.section {
			fields[field] = value;
		}
	}

	// Point removal and branch removal share a single transaction. Only
	// collapse the junction when two compatible arms would remain.
	fn deletion(&self, document: &DocumentMessageHandler, branch: bool) -> Option<(Hit, Profile, Vec<Change>)> {
		let Some((hit, _)) = self.section else { return None };
		if road_node(document, hit.layer) != Some(hit.node) {
			return None;
		}
		let Some(vector) = document.network_interface.upstream_path_node_vector(hit.layer) else {
			return None;
		};
		let Some(mut profile) = Profile::read(document, hit.node) else { return None };
		let (roots, mut removed, mut points) = if branch {
			let Some(plan) = Branch::trace(&vector, hit.id, self.point) else { return None };
			(plan.roots, plan.segments, plan.points)
		} else {
			let Some(point) = self.point else { return None };
			(vec![point], std::collections::HashSet::new(), Vec::new())
		};
		let mut replacements = Vec::new();
		let cut = removed.clone();
		for (index, &point) in roots.iter().enumerate() {
			let arms: Vec<_> = vector
				.segment_iter()
				.filter_map(|(id, c, a, b)| {
					if cut.contains(&id) {
						return None;
					}
					let w = profile.data.widths(id, a, profile.base);
					if a == point {
						Some((id, c, b, w[1]))
					} else if b == point {
						Some((id, c.reverse(), a, w[0]))
					} else {
						None
					}
				})
				.collect();

			match arms.as_slice() {
				&[(id, c, a, w), (other, d, b, v)] if a != b && profile.data.level(id) == profile.data.level(other) => {
					let level = profile.data.level(id);
					if roots.contains(&a) || roots.contains(&b) {
						continue;
					}
					let mut repaired = reconnect(c.reverse(), d);
					if branch {
						let wc = profile.data.widths(id, point, profile.base)[0];
						let wd = profile.data.widths(other, point, profile.base)[0];
						let near = repaired.nearest(c.start(), 1e-7);
						// Preserve a hand-set width knot and a level change even after the fork disappears.
						if (wc - wd).abs() > 1e-5 || (wc - interpolate([w, v], near.t)).abs() > 1e-4 {
							continue;
						}
						if near.distance_sq > 1e-8 || self.repair[index].is_some() {
							let radius = self.repair[index].unwrap_or(wc).min(c.arclen(0.01) * 0.45).min(d.arclen(0.01) * 0.45);
							if radius <= 0.001 {
								continue;
							}
							let t = c.inv_arclen(radius, 0.01);
							let u = d.inv_arclen(radius, 0.01);
							let x = PointId::generate();
							let y = PointId::generate();
							let wx = interpolate([wc, w], t);
							let wy = interpolate([wd, v], u);
							let l = c.subsegment(t..1.);
							let r = d.subsegment(u..1.);
							replacements.push(Change::InsertPoint {
								id: x,
								position: point_to_dvec2(l.start()),
							});
							replacements.push(Change::InsertPoint {
								id: y,
								position: point_to_dvec2(r.start()),
							});
							replacements.push(profile.segment([x, a], Some(l), [wx, w], level, Some(id)));
							replacements.push(profile.segment([y, b], Some(r), [wy, v], level, Some(other)));
							// Lines and stationary endpoints can have a coincident first control point.
							let direction = |curve: PathSeg| {
								let c = curve.to_cubic();
								[c.p1, c.p2, c.p3].into_iter().map(|p| p - c.p0).find(|v| v.hypot() > 1e-8).map(|v| v.normalize())
							};
							let (Some(left), Some(right)) = (direction(l), direction(r)) else { continue };
							let join = CubicBez::new(l.start(), l.start() - left * radius * 0.55, r.start() - right * radius * 0.55, r.start());
							repaired = PathSeg::Cubic(join);
							replacements.push(profile.segment([x, y], Some(repaired), [wx, wy], level, None));
							removed.extend([id, other]);
							points.push(point);
							continue;
						}
					}
					let new = profile.segment([a, b], Some(repaired), [w, v], level, Some(id));
					if let Change::InsertSegment { id: new_id, .. } = &new {
						profile.data.replace_arm(b, other, *new_id);
					}
					replacements.push(new);
					removed.extend([id, other]);
					points.push(point);
				}
				&[(id, _, _, _)] if !branch && vector.segment_iter().count() > 1 => {
					removed.insert(id);
					points.push(point);
				}
				_ if branch => {
					if let Some(radius) = self.repair[index] {
						profile.data.set_bevel(point, radius);
					}
				}
				_ => return None,
			}
		}
		let mut changes = Vec::new();
		for id in removed {
			profile.data.discard(id);
			changes.push(Change::RemoveSegment { id });
		}
		for id in points {
			profile.data.set_bevel(id, 0.);
			changes.push(Change::RemovePoint { id });
		}
		changes.extend(replacements);
		Some((hit, profile, changes))
	}
	fn delete_geometry(&mut self, document: &DocumentMessageHandler, branch: bool, responses: &mut VecDeque<Message>) {
		let Some((hit, profile, changes)) = self.deletion(document, branch) else { return };
		self.repair = [None; 2];
		responses.add(DocumentMessage::StartTransaction);
		for modification_type in changes {
			responses.add(GraphOperationMessage::Vector { layer: hit.layer, modification_type });
		}
		profile.save(hit.node, responses);
		if !self.dragging && self.wheel.is_none() {
			responses.add(RoadToolMessage::RefreshCrossings);
		}
		responses.add(NodeGraphMessage::RunDocumentGraph);
		responses.add(DocumentMessage::EndTransaction);
		self.point = None;
		self.section = None;
	}

	// One stroke of the mouse is one undo record, including all live renders.
	fn resize(&mut self, document: &DocumentMessageHandler, widths: [f64; 2], responses: &mut VecDeque<Message>) {
		let Some((hit, _)) = self.section else { return };
		if road_node(document, hit.layer) != Some(hit.node) {
			return;
		}
		let Some(mut profile) = Profile::read(document, hit.node) else { return };
		let Some(vector) = document.network_interface.upstream_path_node_vector(hit.layer) else { return };
		let Some((a, _, _)) = vector.segment_points_from_id(hit.id) else { return };
		let base = profile.base;
		let current = profile.data.widths(hit.id, a, base);

		if self.mode == 9 {
			let ids = connected(&vector, hit.id, self.network_width);
			let scale = (widths[0] + widths[1]) / (current[0] + current[1]);
			for (id, _, start, _) in vector.segment_iter().filter(|(id, ..)| ids.contains(id)) {
				let old = profile.data.widths(id, start, base);
				profile.data.set(id, start, old.map(|w| w * scale), base);
			}
		} else {
			profile.data.set(hit.id, a, widths, base);
		}
		if !self.dragging && self.wheel.is_none() {
			responses.add(DocumentMessage::StartTransaction);
		}
		profile.save(hit.node, responses);
		if !self.dragging && self.wheel.is_none() {
			responses.add(RoadToolMessage::RefreshCrossings);
		}
		responses.add(NodeGraphMessage::RunDocumentGraph);
		if !self.dragging && self.wheel.is_none() {
			responses.add(DocumentMessage::EndTransaction);
		}
		if let Some((_, values)) = &mut self.section {
			let [a, b] = if hit.t > 0.5 { [widths[1], widths[0]] } else { widths };
			values[0] = a;
			values[1] = b;
		}
	}

	fn finish_wheel(&mut self, cancel: bool, responses: &mut VecDeque<Message>) {
		if self.wheel.take().is_none() {
			return;
		}
		responses.add(BroadcastMessage::UnsubscribeEvent {
			on: EventMessage::AnimationFrame,
			send: Box::new(RoadToolMessage::WheelIdle.into()),
		});
		if !cancel {
			responses.add(RoadToolMessage::RefreshCrossings);
		}
		responses.add(if cancel { DocumentMessage::AbortTransaction } else { DocumentMessage::EndTransaction });
	}
	fn begin_wheel(&mut self, time: u64, field: usize, responses: &mut VecDeque<Message>) {
		let Some((hit, _)) = self.section else { return };
		if self.wheel.is_some_and(|(t, id, f)| id != hit.id || field != f || time.saturating_sub(t) > 250) {
			self.finish_wheel(false, responses);
		}
		if self.wheel.is_none() {
			responses.add(DocumentMessage::StartTransaction);
			responses.add(BroadcastMessage::SubscribeEvent {
				on: EventMessage::AnimationFrame,
				send: Box::new(RoadToolMessage::WheelIdle.into()),
			});
		}
		self.wheel = Some((time, hit.id, field));
	}
	fn step_width(&mut self, document: &DocumentMessageHandler, up: bool, responses: &mut VecDeque<Message>) {
		let step = if up { 2. } else { -2. };
		if let Some((hit, fields)) = self.section {
			let mut widths = [fields[0], fields[1]];
			if hit.t > 0.5 {
				widths.reverse();
			}
			let mean = interpolate(widths, hit.t);
			self.resize(document, widths.map(|w| (w * (mean + step).max(0.5) / mean).max(0.01)), responses);
		} else {
			self.width = (self.width + step).max(0.5);
			self.pending_style = Some(selected_roads(document));
		}
	}

	fn update_drag(&mut self, document: &DocumentMessageHandler, mouse: DVec2, responses: &mut VecDeque<Message>) {
		let Some(gesture) = self.drag else { return };
		let origin = match gesture {
			Gesture::Width(d) => d.mouse,
			Gesture::Adjust { origin, .. } | Gesture::Translate { origin, .. } => origin,
		};
		let starting = !self.dragging;
		if starting {
			self.drag_points.clear();
			if mouse.distance(origin) < 3. {
				return;
			}
			responses.add(DocumentMessage::StartTransaction);
			self.dragging = true;
		}
		match gesture {
			Gesture::Translate {
				previous,
				layer,
				first,
				second,
				inverse,
				..
			} => {
				// The graph may still be rendering the last move. Accumulate only
				// the new pointer delta and never reapply it on button release.
				let delta = inverse.transform_vector2(mouse - previous);
				if !delta.is_finite() || delta == DVec2::ZERO {
					return;
				}
				if let Some(Gesture::Translate { previous, .. }) = &mut self.drag {
					*previous = mouse;
				}
				if second.is_some() && self.mode == 9 {
					if starting
						&& let Some((hit, _)) = self.section
						&& let Some(vector) = document.network_interface.upstream_path_node_vector(layer)
					{
						let ids = connected(&vector, hit.id, true);
						if ids.len() < vector.segment_iter().count() {
							self.drag_points = vector
								.segment_iter()
								.filter(|(id, ..)| ids.contains(id))
								.flat_map(|(_, _, a, b)| [a, b])
								.collect::<std::collections::HashSet<_>>()
								.into_iter()
								.collect();
						}
					}
					if !self.drag_points.is_empty() {
						for &point in &self.drag_points {
							responses.add(GraphOperationMessage::Vector {
								layer,
								modification_type: Change::ApplyPointDelta { point, delta },
							});
						}
						responses.add(NodeGraphMessage::RunDocumentGraph);
						return;
					}
					responses.add(GraphOperationMessage::TransformChange {
						layer,
						transform: glam::DAffine2::from_translation(mouse - previous),
						transform_in: crate::messages::portfolio::document::graph_operation::utility_types::TransformIn::Viewport,
						skip_rerender: false,
					});
					return;
				}
				for point in std::iter::once(first).chain(second) {
					responses.add(GraphOperationMessage::Vector {
						layer,
						modification_type: Change::ApplyPointDelta { point, delta },
					});
				}
				responses.add(NodeGraphMessage::RunDocumentGraph);
			}
			Gesture::Width(d) => self.resize(document, d.preview(mouse), responses),
			Gesture::Adjust { field, axis, base, .. } => {
				let value = base + (mouse - origin).dot(axis) / axis.length_squared().max(1e-10);
				self.edit_section(document, field, if field == 3 { value } else { value.max(0.) }, responses);
			}
		}
	}

	fn stop_drag(&mut self, cancel: bool, responses: &mut VecDeque<Message>) {
		self.drag = None;
		if std::mem::take(&mut self.dragging) {
			responses.add(if cancel { DocumentMessage::AbortTransaction } else { DocumentMessage::EndTransaction });
		}
	}

	fn corner_controls(&self, document: &DocumentMessageHandler, mouse: DVec2, mut overlay: Option<&mut OverlayContext>) -> Option<Gesture> {
		let (hit, fields) = self.section?;
		if fields[5] < 0. && fields[6] < 0. {
			return None;
		}
		let profile = Profile::read(document, hit.node)?;
		let vector = document.network_interface.upstream_path_node_vector(hit.layer)?;
		let (a, b, _) = vector.segment_points_from_id(hit.id)?;
		let anchor = if hit.t > 0.5 { b } else { a };
		let transform = document.metadata().transform_to_viewport(hit.layer);
		let arm = |id| {
			let (start, _, curve) = vector.segment_points_from_id(id)?;
			let mut radii = profile.data.widths(id, start, profile.base).map(|w| w * 0.5);
			let curve = if start == anchor {
				curve
			} else {
				radii.reverse();
				curve.subsegment(1. ..0.)
			};
			Some((profile.data.level(id), curve, radii, id))
		};
		let mut control = None;
		for (i, pair) in Self::sides(&vector, &profile.data, anchor, hit.id).into_iter().enumerate() {
			let Some([x, y]) = pair else { continue };
			let field = 5 + i;
			let base = fields[field].max(0.);
			let Some((p, axis, gain)) = graphene_std::vector_nodes::road_profile::corner_handle(arm(x)?, arm(y)?, base) else {
				continue;
			};
			let p = transform.transform_point2(point_to_dvec2(p));
			let axis = transform.transform_vector2(DVec2::new(axis.x, axis.y) * gain);
			let over = p.distance(mouse) < 15.;
			if let Some(o) = overlay.as_deref_mut() {
				o.circle(p, if over { 10. } else { 7. }, Some("#ed7d13"), Some("#ffffff"));
			}
			if over {
				control = Some(Gesture::Adjust { field, origin: mouse, axis, base });
			}
		}
		control
	}

	fn section_drag(&self, document: &DocumentMessageHandler, mouse: DVec2, bend: bool) -> Option<Gesture> {
		let (hit, fields) = self.section?;
		let vector = document.network_interface.upstream_path_node_vector(hit.layer)?;
		let (a, b, curve) = vector.segment_points_from_id(hit.id)?;
		let transform = document.metadata().transform_to_viewport(hit.layer);
		let translate = |first, second| Gesture::Translate {
			origin: mouse,
			previous: mouse,
			layer: hit.layer,
			first,
			second,
			inverse: transform.inverse(),
		};
		if !bend {
			for (point, p) in [(a, curve.start()), (b, curve.end())] {
				if mouse.distance(transform.transform_point2(point_to_dvec2(p))) <= 9. {
					return Some(translate(point, None));
				}
			}
		}
		let delta = mouse - hit.position;
		let t = hit.t;
		let tangent = point_to_dvec2(curve.eval((t + 0.001).min(1.))) - point_to_dvec2(curve.eval((t - 0.001).max(0.)));
		let mut axis = transform.transform_vector2(tangent.normalize_or_zero().perp());
		let mut widths = [fields[0], fields[1]];
		if t > 0.5 {
			widths.reverse();
		}
		let radius = axis.length() * interpolate(widths, t) / 2.;
		if !bend && delta.length() >= (radius - 9.).max(radius * 0.6).max(4.) && axis.length_squared() > 1e-9 {
			if delta.dot(axis) < 0. {
				axis = -axis;
			}
			let index = if self.mode == 9 && !self.details {
				2
			} else if t < 0.17 {
				0
			} else if t > 0.83 {
				1
			} else {
				2
			};
			return Some(Gesture::Width(WidthDrag { index, mouse, axis, widths }));
		}
		if !bend {
			return Some(translate(a, (a != b).then_some(b)));
		}
		let chord = point_to_dvec2(curve.end()) - point_to_dvec2(curve.start());
		let axis = transform.transform_vector2(chord.normalize_or_zero().perp() * (4. * t * (1. - t)).max(0.35));
		Some(Gesture::Adjust {
			field: 3,
			origin: mouse,
			base: fields[3],
			axis,
		})
	}

	fn next_level(&self, level: i32) -> i32 {
		match self.mode {
			5 => level.saturating_add(1),
			6 => level.saturating_sub(1),
			_ => 0,
		}
	}

	fn set_width_point(&self, document: &DocumentMessageHandler, hit: Hit, preserve: bool, responses: &mut VecDeque<Message>) {
		let Some(mut profile) = Profile::read(document, hit.node) else { return };
		let Some(vector) = document.network_interface.upstream_path_node_vector(hit.layer) else { return };
		let Some((start, end, curve)) = vector.segment_points_from_id(hit.id) else { return };
		let mut changes = Vec::new();
		let mut peers = Vec::new();
		if hit.t <= 0. || hit.t >= 1. {
			if preserve {
				return;
			}
			let anchor = if hit.t <= 0. { start } else { end };
			let incident: Vec<_> = vector.segment_iter().filter(|(_, _, a, b)| *a == anchor || *b == anchor).collect();
			// At a fork each arm owns its own endpoint. Never resize a sibling.
			for &(id, _, a, b) in &incident {
				if incident.len() > 2 && id != hit.id {
					continue;
				}
				let mut widths = profile.data.widths(id, a, profile.base);
				if a == anchor {
					widths[0] = self.width
				}
				if b == anchor {
					widths[1] = self.width
				}
				profile.data.set(id, a, widths, profile.base);
			}
		} else {
			let mid = PointId::generate();
			let [a, b] = profile.data.widths(hit.id, start, profile.base);
			let width = if preserve { interpolate([a, b], hit.t) } else { self.width };
			let level = profile.data.level(hit.id);
			profile.data.remove(hit.id);
			changes.push(Change::InsertPoint {
				id: mid,
				position: point_to_dvec2(curve.eval(hit.t)),
			});
			changes.push(Change::RemoveSegment { id: hit.id });
			let left = profile.segment([start, mid], Some(curve.subsegment(0. ..hit.t)), [a, width], level, Some(hit.id));
			let right = profile.segment([mid, end], Some(curve.subsegment(hit.t..1.)), [width, b], level, Some(hit.id));
			if let (Change::InsertSegment { id: l, .. }, Change::InsertSegment { id: r, .. }) = (&left, &right) {
				let mut replacements = std::collections::HashMap::new();
				for c in &mut profile.data.crossings {
					if c.segment != hit.id.inner() {
						continue;
					}
					if c.t < hit.t {
						c.segment = l.inner();
						c.t /= hit.t;
					} else {
						c.segment = r.inner();
						c.t = (c.t - hit.t) / (1. - hit.t);
					}
					replacements.insert(c.key, c.segment);
				}
				for c in &mut profile.data.crossings {
					if c.peer == hit.id.inner()
						&& let Some(new) = replacements.get(&c.key)
					{
						c.peer = *new;
					}
				}
				for layer in document.metadata().all_layers() {
					if let Some(node) = road_node(document, layer)
						&& node != hit.node
						&& let Some(mut p) = Profile::read(document, node)
					{
						let mut changed = false;
						for c in &mut p.data.crossings {
							if c.peer == hit.id.inner()
								&& let Some(new) = replacements.get(&c.key)
							{
								c.peer = *new;
								changed = true;
							}
						}
						if changed {
							peers.push((node, p));
						}
					}
				}
			}
			changes.extend([left, right]);
		}
		responses.add(DocumentMessage::StartTransaction);
		for (node, p) in peers {
			p.save(node, responses);
		}
		for modification_type in changes {
			responses.add(GraphOperationMessage::Vector { layer: hit.layer, modification_type });
		}
		profile.save(hit.node, responses);
		if !self.dragging {
			responses.add(RoadToolMessage::RefreshCrossings);
		}
		responses.add(NodeGraphMessage::RunDocumentGraph);
		responses.add(DocumentMessage::EndTransaction);
	}

	fn draw_handle(&mut self, document: &DocumentMessageHandler, mouse: DVec2) {
		let Some(origin) = self.placing else { return };
		let delta = mouse - origin;
		let tangent = if delta.length() < 3. {
			DVec2::ZERO
		} else {
			document.metadata().document_to_viewport.inverse().transform_vector2(delta)
		};
		if let Some(last) = self.tangents.last_mut() {
			*last = tangent;
		}
	}

	fn legs(&self) -> impl Iterator<Item = PathSeg> + '_ {
		self.points.windows(2).zip(self.tangents.windows(2)).map(|(p, t)| road_leg(p[0], p[1], t[0], t[1]))
	}

	fn finish(&mut self, document: &DocumentMessageHandler, responses: &mut VecDeque<Message>) {
		self.placing = None;
		let curves: Vec<_> = self.legs().collect();
		if self.mode == 3 && curves.iter().zip(self.widths.windows(2)).any(|(&curve, w)| overlaps_curve(document, curve, [w[0], w[1]], self.edge)) {
			return;
		}
		self.tangents.clear();
		let points = std::mem::take(&mut self.points);
		let widths = std::mem::take(&mut self.widths);
		let parent = self.parent.take().filter(|layer| layer.exists(document.metadata())).unwrap_or(Layer::ROOT_PARENT);
		if points.len() < 2 {
			return;
		}
		let metadata = document.metadata();
		let local = |layer| {
			let inv = metadata.transform_to_document(layer).inverse();
			let transform = Affine::new(inv.to_cols_array());
			(
				points.iter().map(|&p| inv.transform_point2(p)).collect::<Vec<_>>(),
				curves.iter().map(|&c| transform * c).collect::<Vec<_>>(),
			)
		};
		let source = self.branch_layer.take();
		let bypass = std::mem::take(&mut self.bypass);
		let mut targets = Vec::new();
		if !bypass && matches!(self.mode, 0 | 9) {
			for layer in source.into_iter().chain(metadata.all_layers().filter(|l| Some(*l) != source)) {
				let Some(node) = road_node(document, layer) else { continue };
				let Some(profile) = Profile::read(document, node) else { continue };
				let Some(vector) = document.network_interface.upstream_path_node_vector(layer) else { continue };
				let (local_points, local_curves) = local(layer);
				if local_points.iter().any(|p| !p.is_finite()) {
					continue;
				}
				if route(&local_points, &widths, &local_curves, Some(&vector), &mut profile.clone()).1 {
					targets.push((layer, node, profile, vector));
				}
			}
		}
		responses.add(DocumentMessage::StartTransaction);
		let mut targets = targets.into_iter();
		let (layer, changes) = if let Some((layer, node, mut profile, mut vector)) = targets.next() {
			let mut changes = Vec::new();
			let (local_points, local_curves) = local(layer);
			for (other, ..) in targets {
				let mut candidate = profile.clone();
				let Some(extra) = join::import(document, layer, node, &mut candidate, other) else { continue };
				let mut merged = vector.clone();
				join::apply(&mut merged, &extra);
				let level = vector
					.segment_iter()
					.find(|(_, c, ..)| c.nearest(dvec2_to_point(local_points[0]), 1e-6).distance_sq < 1e-8)
					.map_or(0, |(id, ..)| profile.data.level(id));
				let intersects = extra.iter().any(|e| {
					if let Change::InsertSegment { id, .. } = e {
						candidate.data.level(*id) == level
							&& merged.segment_from_id(*id).is_some_and(|c| {
								local_curves.iter().any(|d| {
									!graphene_std::vector::algorithms::intersection::filtered_segment_intersections(c, *d, None, None).is_empty()
										|| [d.start(), d.end()].iter().any(|p| c.nearest(*p, 1e-7).distance_sq < 1e-8)
								})
							})
					} else {
						false
					}
				});
				if !intersects {
					continue;
				}
				profile = candidate;
				vector = merged;
				changes.extend(extra);
				responses.add(NodeGraphMessage::DeleteNodes {
					node_ids: vec![other.to_node()],
					delete_children: true,
				});
			}
			changes.extend(route(&local_points, &widths, &local_curves, Some(&vector), &mut profile).0);
			profile.save(node, responses);
			(layer, changes)
		} else {
			let (local_points, local_curves) = if parent == Layer::ROOT_PARENT { (points, curves) } else { local(parent) };
			let mut profile = Profile {
				base: self.width,
				data: RoadProfile::default(),
			};
			let changes = route(&local_points, &widths, &local_curves, None, &mut profile).0;
			let reference = document.network_interface.selected_nodes().selected_layers_except_artboards(&document.network_interface).next();
			let index = parent.children(metadata).position(|l| Some(l) == reference);
			let insert_index = match self.mode {
				1 => index.unwrap_or(0),
				2 => index.map_or_else(|| parent.children(metadata).count(), |i| i + 1),
				_ => 0,
			};
			let path = resolve_proto_node_type(graphene_std::vector::path::IDENTIFIER).unwrap().default_node_template();
			let inputs = std::iter::once(Some(NodeInput::node(NodeId(1), 0)))
				.chain(self.inputs().map(|v| Some(NodeInput::value(v, false))))
				.chain([Some(NodeInput::value(TaggedValue::String(profile.data.encode()), false))]);
			let road = resolve_proto_node_type(graphene_std::vector_nodes::road::IDENTIFIER).unwrap().node_template_input_override(inputs);
			let id = NodeId::new();
			let layer = Layer::new_unchecked(id);
			responses.add(GraphOperationMessage::NewCustomLayer {
				id,
				nodes: vec![(NodeId(1), path), (NodeId(0), road)],
				parent,
				insert_index,
			});
			responses.add(GraphOperationMessage::SetUpstreamToChain { layer });
			responses.add(NodeGraphMessage::SetDisplayNameImpl {
				node_id: id,
				network_path: Vec::new(),
				alias: "Road".into(),
			});
			(layer, changes)
		};
		for modification_type in changes {
			responses.add(GraphOperationMessage::Vector { layer, modification_type });
		}
		responses.add(NodeGraphMessage::SelectedNodesSet { nodes: vec![layer.to_node()] });
		responses.add(NodeGraphMessage::RunDocumentGraph);
		responses.add(DocumentMessage::EndTransaction);
	}
}

#[message_handler_data]
impl<'a> MessageHandler<ToolMessage, &mut ToolActionMessageContext<'a>> for RoadTool {
	fn process_message(&mut self, message: ToolMessage, responses: &mut VecDeque<Message>, context: &mut ToolActionMessageContext<'a>) {
		use RoadToolMessage as M;
		let document = &*context.document;
		let mouse = context.input.mouse.position;
		if self.wheel.is_some() {
			match &message {
				ToolMessage::Road(M::Abort) => {
					self.finish_wheel(true, responses);
					return;
				}
				ToolMessage::Road(M::WheelIdle | M::Wheel { .. } | M::Sync | M::RefreshCrossings | M::Move | M::Overlays { .. }) => {}
				ToolMessage::Road(_) => self.finish_wheel(false, responses),
				_ => {}
			}
		}
		if matches!(message, ToolMessage::Road(M::WheelIdle)) {
			if self.wheel.is_some_and(|(time, ..)| context.input.time.saturating_sub(time) >= 250) {
				self.finish_wheel(false, responses);
			}
			return;
		}

		if self.document != Some(context.document_id) {
			self.repair = [None; 2];
			self.document = Some(context.document_id);
			self.dragging = false;
			self.drag = None;
			self.section = None;
			self.point = None;
			self.branch_layer = None;
			self.points.clear();
			self.bypass = false;
			self.tangents.clear();
			self.placing = None;
			self.widths.clear();
			self.parent = None;
			self.pending_style = None;
		}
		if matches!(&message, ToolMessage::Road(M::Width { .. } | M::Edge { .. } | M::Surface { .. } | M::Border { .. })) {
			self.pending_style = Some(selected_roads(document));
		}
		match message {
			ToolMessage::UpdateCursor => return responses.add(FrontendMessage::UpdateMouseCursor { cursor: MouseCursorIcon::Crosshair }),
			ToolMessage::UpdateHints => {
				return HintData(vec![HintGroup(vec![
					HintInfo::mouse(
						MouseMotion::Lmb,
						if matches!(self.mode, 8 | 9) {
							"Right-click branch · Alt bypass · J join on move · X flip · W+wheel network"
						} else {
							"Place road point"
						},
					),
					HintInfo::keys([Key::Enter], "Finish"),
					HintInfo::keys([Key::Backspace], "Remove last"),
					HintInfo::keys([Key::Escape], "Cancel"),
				])])
				.send_layout(responses);
			}
			ToolMessage::Road(m) => match m {
				M::InsertPoint if matches!(self.mode, 8 | 9) => {
					if !self.points.is_empty() {
						self.finish(document, responses);
					} else if !self.dragging
						&& let Some(hit) = self.nearest(document, mouse)
					{
						self.drag = None;
						let Some(vector) = document.network_interface.upstream_path_node_vector(hit.layer) else { return };
						let Some((_, _, curve)) = vector.segment_points_from_id(hit.id) else { return };
						let transform = document.metadata().transform_to_viewport(hit.layer);
						if [curve.start(), curve.end()].iter().any(|&p| transform.transform_point2(point_to_dvec2(p)).distance(hit.position) < 5.) {
							return;
						}
						self.section = None;
						self.point = None;
						self.set_width_point(document, hit, true, responses);
					}
				}
				M::JoinMoved => {
					if let Some((hit, _)) = self.section {
						join::moved(document, hit, responses);
					}
					return;
				}
				M::RefreshCrossings => {
					crossings::refresh(document, responses);
					return;
				}
				M::FlipCrossing if self.drag.is_none() && self.points.is_empty() => {
					if let Some(site) = crossings::nearest(document, mouse) {
						crossings::flip(document, site, responses);
					}
					return responses.add(OverlaysMessage::Draw);
				}
				M::Move => {
					if !context.input.keyboard.get(Key::Shift as usize) {
						self.repair = [None; 2];
					}
					self.draw_handle(document, mouse);
					self.update_drag(document, mouse, responses);
					return responses.add(OverlaysMessage::Draw);
				}
				M::Details => {
					self.details = !self.details;
					if !self.details {
						self.mode = 9;
					}
				}
				M::Step { up } if self.drag.is_none() => {
					self.network_width = true;
					self.step_width(document, up, responses);
					self.network_width = false;
				}
				M::Wheel { level } => {
					if self.drag.is_some() {
						return;
					}
					let dy = context.input.mouse.scroll_delta.y;
					if context.input.keyboard.get(Key::Shift as usize) && self.points.is_empty() {
						if let Some((hit, _)) = self.section
							&& let Some(vector) = document.network_interface.upstream_path_node_vector(hit.layer)
							&& let Some(plan) = Branch::trace(&vector, hit.id, self.point)
							&& let Some(profile) = Profile::read(document, hit.node)
						{
							let transform = document.metadata().transform_to_viewport(hit.layer);
							for (i, root) in plan.roots.iter().enumerate() {
								if let Some(p) = vector.position_from_id(*root)
									&& transform.transform_point2(p).distance(mouse) < 32.
								{
									self.repair[i] = Some((self.repair[i].unwrap_or(profile.base) + if dy < 0. { 2. } else { -2. }).max(0.));
									return responses.add(OverlaysMessage::Draw);
								}
							}
						}
						return responses.add(NavigationMessage::CanvasPanMouseWheel {
							artwork_behind_graph: false,
							use_y_as_x: true,
						});
					}
					let up = dy < 0.;
					let hovered = self.nearest(document, mouse);
					let over = self.section.is_some_and(|(h, _)| hovered.is_some_and(|n| h.node == n.node && (self.mode == 9 || h.id == n.id)));
					if over && let Some(h) = hovered {
						self.section = Self::section_values(document, h);
					}
					let corner = self.corner_controls(document, mouse, None);
					if !level && let Some(Gesture::Adjust { field, base, .. }) = corner {
						self.begin_wheel(context.input.time, field, responses);
						self.edit_section(document, field, (base + if up { 4. } else { -4. }).max(0.), responses);
					} else if level
						&& over
						&& let Some((_, v)) = self.section
					{
						self.begin_wheel(context.input.time, 2, responses);
						self.edit_section(document, 2, v[2] + if up { 1. } else { -1. }, responses);
					} else if !level && (over || !self.points.is_empty()) {
						self.network_width = context.input.keyboard.get(Key::KeyW as usize);
						self.begin_wheel(context.input.time, if self.network_width { 8 } else { 9 }, responses);
						self.step_width(document, up, responses);
						self.network_width = false;
					} else if context.preferences.zoom_with_scroll {
						return responses.add(NavigationMessage::CanvasZoomMouseWheel { artwork_behind_graph: level });
					} else {
						return responses.add(NavigationMessage::CanvasPanMouseWheel {
							artwork_behind_graph: level,
							use_y_as_x: false,
						});
					}
				}
				M::Overlays { context: mut overlay } => {
					if self.dragging
						&& context.input.keyboard.get(Key::KeyJ as usize)
						&& let Some((hit, _)) = self.section
					{
						crossings::move_hints(document, &mut overlay, hit);
					}
					if self.mode == 9
						&& self.drag.is_none()
						&& self.points.is_empty()
						&& !context.input.keyboard.get(Key::Shift as usize)
						&& let Some(site) = crossings::nearest(document, mouse)
					{
						let p = document.metadata().document_to_viewport.transform_point2(site.pos);
						overlay.circle(p, 5., Some("#ffffff"), Some("#007bad"));
						label(&overlay, p - DVec2::new(14., 0.), "⇅ Flip · X");
						return;
					}
					let selected = self.section.map(|(h, _)| h);
					let hit = if self.drag.is_some() || context.input.keyboard.get(Key::Shift as usize) || self.point.is_some() {
						selected.or_else(|| self.nearest(document, mouse))
					} else {
						self.nearest(document, mouse).or(selected)
					};
					let snapped = hit.is_some();
					let screen = hit.as_ref().map_or(mouse, |h| h.position);
					let pos = document.metadata().document_to_viewport.inverse().transform_point2(screen);
					if self.mode >= 5 && self.points.is_empty() {
						if let Some(hit) = hit
							&& let Some(profile) = Profile::read(document, hit.node)
							&& let Some(vector) = document.network_interface.upstream_path_node_vector(hit.layer)
							&& let Some((start, _, curve)) = vector.segment_points_from_id(hit.id)
						{
							let level = profile.data.level(hit.id);
							let transform = document.metadata().transform_to_viewport(hit.layer);
							if self.section.is_some() && self.drag.is_none() && context.input.keyboard.get(Key::Shift as usize) {
								if let Some(plan) = Branch::trace(&vector, hit.id, self.point) {
									let mut preview = BezPath::new();
									for (id, curve, a, _) in vector.segment_iter() {
										if plan.segments.contains(&id) {
											append_road(&mut preview, curve, profile.data.widths(id, a, profile.base).map(|w| w / 2.));
										}
									}
									overlay.fill_path(&preview, transform, "#e04836");
									if let Some((_, after, changes)) = self.deletion(document, true) {
										let mut modified = vector.clone();
										let mut edits = graphene_std::vector::VectorModification::default();
										for change in &changes {
											edits.modify(change);
										}
										edits.apply(&mut modified.vector, &mut modified.paths);
										let mut patch = BezPath::new();
										for (id, c, a, b) in modified.segment_iter() {
											if plan.roots.contains(&a) || plan.roots.contains(&b) || changes.iter().any(|ch| matches!(ch,Change::InsertSegment{id:new,..} if *new==id)) {
												append_road(&mut patch, c, after.data.widths(id, a, after.base).map(|w| w / 2.));
											}
										}
										overlay.fill_path(&patch, transform, "#159977");
									}
									for (i, root) in plan.roots.iter().enumerate() {
										if let Some(p) = vector.position_from_id(*root) {
											overlay.circle(transform.transform_point2(p), 6., Some("#ffffff"), Some("#c73320"));
										}
										if let Some(p) = vector.position_from_id(*root) {
											let pos = transform.transform_point2(p);
											let radius = self.repair[i].unwrap_or(profile.base);
											label(&overlay, pos + DVec2::new(14., -22.), &format!("Repair {radius:.1} · Scroll"));
										}
									}
									if !plan
										.roots
										.iter()
										.filter_map(|p| vector.position_from_id(*p))
										.any(|p| transform.transform_point2(p).distance(mouse) < 60.)
									{
										label(&overlay, mouse, "Shift+Delete removes the red stretch");
									}
								} else {
									label(&overlay, mouse, "Select a stretch away from the junction");
								}
								return;
							}
							let mut path = BezPath::new();
							let whole = self.mode == 9;
							let stretch = connected(&vector, hit.id, context.input.keyboard.get(Key::KeyW as usize));
							for (id, c, _, _) in vector.segment_iter() {
								if (whole && !stretch.contains(&id)) || (!whole && id != hit.id) {
									continue;
								}
								path.move_to(c.start());
								match c {
									PathSeg::Line(l) => path.line_to(l.p1),
									PathSeg::Quad(q) => path.quad_to(q.p1, q.p2),
									PathSeg::Cubic(c) => path.curve_to(c.p1, c.p2, c.p3),
								}
							}
							overlay.stroke_path(&path, transform, "#008aca");
							// Skip secondary handles during a slow drag. Shape, width and target stay exact.
							if self.dragging && !context.preferences.full_quality_preview && context.input.frame_time.frame_duration().is_some_and(|d| d.as_micros() > 4167) {
								label(
									&overlay,
									mouse,
									&format!("{:.1} px · Level {level}", interpolate(profile.data.widths(hit.id, start, profile.base), hit.t)),
								);
								return;
							}
							let mut point_label = None;
							for id in vector.anchor_points() {
								let Some(p) = vector.position_from_id(id) else { continue };
								let p = transform.transform_point2(p);
								let selected = self.point == Some(id) && self.section.is_some();
								overlay.circle(
									p,
									if selected { 8. } else { 5. },
									Some(if selected { "#008aca" } else { "#ffffff" }),
									Some(if selected { "#ffffff" } else { "#008aca" }),
								);
								if selected {
									let levels: Vec<_> = vector
										.segment_iter()
										.filter(|(_, _, a, b)| *a == id || *b == id)
										.map(|(seg, _, _, _)| profile.data.level(seg))
										.collect();
									let hint = match levels.as_slice() {
										[a, b] if a == b => "Delete to reconnect",
										[_, _] => "Level change · Match levels to reconnect",
										[_] if vector.segment_iter().count() > 1 => "Delete trims end · Hold Shift to preview cut",
										[_] => "Last road segment",
										_ => "Junction · Drag to move",
									};
									point_label = Some((p, hint));
								}
							}
							if matches!(self.mode, 8 | 9) {
								let widths = profile.data.widths(hit.id, start, profile.base);
								if let Some((_, fields)) = self.section {
									if let Some((pos, text)) = point_label
										&& !self.dragging
									{
										label(&overlay, pos, text);
										return;
									}
									let corner = self.corner_controls(document, mouse, Some(&mut overlay));
									let text = match self.drag.or(corner) {
										Some(Gesture::Translate { origin, second, .. }) if self.dragging => {
											let offset = document.metadata().document_to_viewport.inverse().transform_vector2(mouse - origin);
											format!(
												"{} · Δx {:.1} · Δy {:.1}",
												if second.is_none() {
													"Move point"
												} else if self.mode == 9 && !self.details {
													"Move road · J to join"
												} else {
													"Move section"
												},
												offset.x,
												offset.y
											)
										}
										Some(Gesture::Adjust { field: 3, .. }) if self.dragging => format!("Bend {:.1} px", fields[3]),
										Some(Gesture::Adjust { field, .. }) if field >= 5 => format!("Round {:.1} px · Drag or scroll", fields[field]),
										_ if whole => {
											let length = vector
												.segment_iter()
												.filter(|(id, ..)| stretch.contains(id))
												.map(|(_, c, _, _)| (Affine::new(document.metadata().transform_to_document(hit.layer).to_cols_array()) * c).arclen(0.1))
												.sum();
											let t = (Affine::new(transform.to_cols_array()) * curve).nearest(dvec2_to_point(mouse), 0.1).t;
											format!("{} · {:.1} px · Level {level} · W+wheel network", distance_label(document, length), interpolate(widths, t))
										}
										_ => format!("{:.1} → {:.1} px · Level {level}", fields[0], fields[1]),
									};
									let mid = transform.transform_point2(point_to_dvec2(curve.eval(0.5)));
									label(&overlay, if whole || self.drag.is_some() || corner.is_some() { mouse } else { mid + DVec2::new(10., -18.) }, &text);
								} else {
									label(&overlay, mouse, &format!("{:.1} px · Right-click branch · Ctrl+drag bend", interpolate(widths, hit.t)));
								}
							} else {
								label(&overlay, screen, &format!("Level {level} → {}", self.next_level(level)));
							}
						} else if self.mode == 9 {
							overlay.circle(mouse, 5., Some("#008aca"), Some("#ffffff"));
							label(&overlay, mouse, &format!("{:.1} px · [ ] width", self.width));
						}
						return;
					}
					if self.mode == 4 {
						if let Some(hit) = hit {
							overlay.circle(screen, 5., Some("#ffffff"), Some("#008aca"));
							label(&overlay, screen, &format!("Set width · {:.2} px", self.width));
							if let Some(vector) = document.network_interface.upstream_path_node_vector(hit.layer) {
								for id in vector.anchor_points() {
									if let Some(p) = vector.position_from_id(id) {
										overlay.circle(document.metadata().transform_to_viewport(hit.layer).transform_point2(p), 3., Some("#ffffff"), Some("#008aca"));
									}
								}
							}
						}
						return;
					}
					let transform = document.metadata().document_to_viewport;
					let mut blocked = self.blocked(document, pos);
					if let Some(&last) = self.points.last() {
						let mut legs: Vec<_> = self.legs().zip(self.widths.windows(2)).map(|(c, w)| (c, [w[0], w[1]])).collect();
						if self.placing.is_none() && last.distance_squared(pos) > 1e-8 {
							legs.push((road_leg(last, pos, *self.tangents.last().unwrap(), DVec2::ZERO), [*self.widths.last().unwrap(), self.width]));
						}
						if self.mode == 3 {
							blocked = legs.iter().any(|&(c, w)| overlaps_curve(document, c, w, self.edge));
						}
						for (edge, color) in [(self.edge, self.border), (0., self.surface)] {
							let mut path = BezPath::new();
							for &(curve, widths) in &legs {
								append_road(&mut path, curve, widths.map(|w| w / 2. + edge));
							}
							overlay.fill_path(&path, transform, &SRGBA8::from(color).to_css_hex());
						}
						if matches!(self.mode, 0 | 9) {
							crossings::hints(document, &mut overlay, &legs, self.bypass || context.input.keyboard.get(Key::Alt as usize));
						}
						for &p in &self.points {
							overlay.circle(transform.transform_point2(p), 4., Some("#ffffff"), Some("#008aca"));
						}
						let handle = *self.tangents.last().unwrap();
						if handle != DVec2::ZERO {
							let a = transform.transform_point2(last - handle);
							let b = transform.transform_point2(last + handle);
							overlay.line(a, b, Some("#008aca"), Some(1.));
							for p in [a, b] {
								overlay.circle(p, 5., Some("#008aca"), Some("#ffffff"));
							}
						}
						let total = legs.iter().map(|(c, _)| c.arclen(0.01)).sum();
						if !blocked {
							label(&overlay, mouse, &format!("{} · {:.1} px · Wheel width", distance_label(document, total), self.width));
						}
					}
					if blocked {
						overlay.circle(mouse, 6., Some("#d43825"), Some("#ffffff"));
						label(&overlay, mouse, "Blocked · choose another point");
					} else if snapped {
						overlay.circle(transform.transform_point2(pos), 5., Some("#ffffff"), Some("#008aca"));
					}
					return;
				}
				M::Release => {
					if self.placing.is_some() {
						self.draw_handle(document, mouse);
						self.placing = None;
						return responses.add(OverlaysMessage::Draw);
					}
					if self.drag.is_none() {
						return;
					}
					self.update_drag(document, mouse, responses);
					if self.dragging {
						if context.input.keyboard.get(Key::KeyJ as usize) && matches!(self.drag, Some(Gesture::Translate { .. })) {
							responses.add(M::JoinMoved);
						}
						responses.add(M::RefreshCrossings);
					}
					self.stop_drag(false, responses);
					return responses.add(OverlaysMessage::Draw);
				}
				M::DeletePoint | M::DeleteBranch => {
					if self.drag.is_none() && self.points.is_empty() {
						self.delete_geometry(document, matches!(m, M::DeleteBranch), responses);
					}
				}
				M::Right if !self.points.is_empty() || !matches!(self.mode, 8 | 9) => {
					self.bypass |= context.input.keyboard.get(Key::Alt as usize);
					self.finish(document, responses)
				}
				M::Place | M::Branch | M::Bend | M::Right => {
					if matches!(m, M::Place)
						&& self.mode == 9
						&& self.points.is_empty()
						&& let Some(site) = crossings::nearest(document, mouse)
					{
						let delta = mouse - document.metadata().document_to_viewport.transform_point2(site.pos);
						if delta.y < -10. && delta.x >= 0. {
							crossings::flip(document, site, responses);
							return responses.add(OverlaysMessage::Draw);
						}
					}
					let bend = matches!(m, M::Bend);
					let branch = matches!(m, M::Branch | M::Right);
					if matches!(self.mode, 8 | 9) && !branch && self.points.is_empty() {
						if !bend && let Some(drag) = self.corner_controls(document, mouse, None) {
							self.drag = Some(drag);
							return responses.add(OverlaysMessage::Draw);
						}
						let selected = self.nearest(document, mouse).and_then(|h| Self::section_values(document, h));
						let had_selection = self.section.is_some();
						self.repair = [None; 2];
						self.section = selected;
						self.point = None;
						if self.section.is_some() || had_selection || self.mode == 8 {
							self.drag = self.section_drag(document, mouse, bend);
							if let Some(Gesture::Translate { first, second: None, .. }) = self.drag {
								self.point = Some(first);
							}
							self.send_layout(responses, LayoutTarget::ToolOptions);
							return responses.add(OverlaysMessage::Draw);
						}
					}
					let hit = self.nearest(document, mouse);
					if matches!(m, M::Right) && hit.is_none() {
						return;
					}
					if branch && matches!(self.mode, 8 | 9) {
						if self.points.is_empty() {
							self.branch_layer = hit.map(|h| h.layer);
						}
						self.section = None;
						self.point = None;
						self.mode = 9;
					}
					if (5..=7).contains(&self.mode) {
						let Some(hit) = hit else { return };
						let Some(mut profile) = Profile::read(document, hit.node) else { return };
						let level = profile.data.level(hit.id);
						let next = self.next_level(level);
						if level == next {
							return;
						}
						profile.data.set_level(hit.id, next);
						responses.add(DocumentMessage::StartTransaction);
						profile.save(hit.node, responses);
						responses.add(NodeGraphMessage::RunDocumentGraph);
						responses.add(DocumentMessage::EndTransaction);
						return responses.add(OverlaysMessage::Draw);
					}
					if self.mode == 4 {
						if let Some(hit) = hit {
							self.set_width_point(document, hit, false, responses);
						}
						return;
					}
					let point = document.metadata().document_to_viewport.inverse().transform_point2(hit.map_or(mouse, |h| h.position));
					if self.blocked(document, point) {
						return;
					}
					if self.points.is_empty() {
						self.parent = Some(document.new_layer_bounding_artboard(context.input, context.viewport));
					}
					if self.points.last().is_none_or(|p| p.distance_squared(point) > 1e-8) {
						self.bypass |= context.input.keyboard.get(Key::Alt as usize);
						self.points.push(point);
						self.tangents.push(DVec2::ZERO);
						self.placing = (!matches!(m, M::Right)).then_some(mouse);
						self.widths.push(self.width);
					}
				}
				M::Edit { field, value } if field < 7 && matches!(self.mode, 8 | 9) && value.is_finite() => self.edit_section(document, field, value, responses),
				M::Finish => {
					self.bypass |= context.input.keyboard.get(Key::Alt as usize);
					self.finish(document, responses)
				}
				M::Abort if self.drag.is_some() => {
					self.stop_drag(true, responses);
					return responses.add(OverlaysMessage::Draw);
				}
				M::Abort => {
					self.repair = [None; 2];
					self.drag = None;
					self.section = None;
					self.point = None;
					self.branch_layer = None;
					self.points.clear();
					self.bypass = false;
					self.tangents.clear();
					self.placing = None;
					self.widths.clear();
					self.parent = None;
					self.sync(document);
				}
				M::Back => {
					self.points.pop();
					if self.points.is_empty() {
						self.branch_layer = None;
					}
					self.tangents.pop();
					self.placing = None;
					self.widths.pop();
				}
				M::Mode { index } if index < 10 => {
					if index >= 4 && !self.points.is_empty() {
						return;
					}
					self.stop_drag(true, responses);
					self.section = None;
					self.point = None;
					self.mode = index;
					self.details = index != 9;
				}
				M::Width { value } if value.is_finite() => self.width = value.max(0.01),
				M::Edge { value } if value.is_finite() => self.edge = value.max(0.),
				M::Surface { color: Some(c) } => self.surface = c,
				M::Border { color: Some(c) } => self.border = c,
				M::Apply => {
					let ids = selected_roads(document);
					if ids.is_empty() {
						return;
					}
					self.pending_style = None;
					responses.add(DocumentMessage::StartTransaction);
					for node_id in ids {
						for (i, value) in self.inputs().into_iter().enumerate() {
							responses.add(NodeGraphMessage::SetInputValue {
								node_id,
								input_index: i + 1,
								value: Box::new(value),
							});
						}
					}
					responses.add(NodeGraphMessage::RunDocumentGraph);
					responses.add(DocumentMessage::EndTransaction);
				}
				M::Sync if self.points.is_empty() => {
					self.section = self.section.and_then(|(hit, _)| Self::section_values(document, hit));
					if self.section.is_none() {
						self.point = None;
					}
					self.sync(document);
				}
				_ => return,
			},
			_ => return,
		}
		self.send_layout(responses, LayoutTarget::ToolOptions);
		responses.add(OverlaysMessage::Draw);
	}
	advertise_actions!(RoadToolMessageDiscriminant; FlipCrossing, Move, Place, Release, Wheel, Step, Branch, Right, DeletePoint, DeleteBranch, InsertPoint, Bend, Finish, Back, Abort);
}

#[cfg(test)]
mod road_width_tests {
	use super::{Profile, RoadToolMessage as R, overlaps, road_node};
	use crate::test_utils::test_prelude::*;

	async fn point(editor: &mut EditorTestUtils, x: f64, y: f64, width: f64) {
		editor.handle_message(R::Width { value: width }).await;
		editor.click_tool(ToolType::Road, MouseKeys::LEFT, (x, y).into(), ModifierKeys::empty()).await;
	}

	async fn setup() -> EditorTestUtils {
		let mut editor = EditorTestUtils::create();
		editor.new_document().await;
		editor.select_tool(ToolType::Road).await;
		editor.handle_message(R::Mode { index: 0 }).await;
		editor
	}

	fn widths(document: &DocumentMessageHandler) -> Vec<[f64; 2]> {
		let layer = document.metadata().all_layers().next().unwrap();
		let node = road_node(document, layer).unwrap();
		let profile = Profile::read(document, node).unwrap();
		let vector = document.network_interface.upstream_path_node_vector(layer).unwrap();
		let mut values = vector
			.segment_iter()
			.map(|(id, _, a, _)| {
				let mut pair = profile.data.widths(id, a, profile.base);
				pair.sort_by(f64::total_cmp);
				pair
			})
			.collect::<Vec<_>>();
		values.sort_by(|a, b| a.partial_cmp(b).unwrap());
		values
	}

	#[tokio::test]
	async fn tapered_branch_preserves_trunk_and_saves() {
		let mut editor = setup().await;
		point(&mut editor, -360., 0., 60.).await;
		point(&mut editor, 360., 0., 20.).await;
		editor.handle_message(R::Finish).await;
		assert_eq!(widths(editor.active_document()), [[20., 60.]]);
		point(&mut editor, 0., 0., 12.).await;
		point(&mut editor, 0., 200., 8.).await;
		editor.handle_message(R::Finish).await;
		let doc = editor.active_document();
		assert_eq!(doc.metadata().all_layers().count(), 1);
		assert_eq!(widths(doc), [[8., 12.], [20., 40.], [40., 60.]]);
		let layer = doc.metadata().all_layers().next().unwrap();
		let node = road_node(doc, layer).unwrap();
		let loaded = DocumentMessageHandler::deserialize_document(&doc.serialize_document()).unwrap();
		assert_eq!(Profile::read(&loaded, node).unwrap().data.encode(), Profile::read(doc, node).unwrap().data.encode());
		editor.handle_message(R::Mode { index: 4 }).await;
		point(&mut editor, 0., 100., 24.).await;
		assert_eq!(widths(editor.active_document()), [[8., 24.], [12., 24.], [20., 40.], [40., 60.]]);
		editor.handle_message(DocumentMessage::Undo).await;
		assert_eq!(widths(editor.active_document()), [[8., 12.], [20., 40.], [40., 60.]]);
	}

	#[tokio::test]
	async fn avoid_both_borders_caps_and_narrow_end() {
		let mut editor = setup().await;
		point(&mut editor, 0., 0., 20.).await;
		point(&mut editor, 400., 0., 20.).await;
		editor.handle_message(R::Finish).await;
		let doc = editor.active_document();
		// Existing outer radius 12, proposed outer radius 8.
		let hit = |x: f64, y: f64| overlaps(doc, DVec2::new(x, y), DVec2::new(x + 80., y), [10., 10.], 3.);
		assert!(hit(100., 19.5));
		assert!(!hit(100., 20.5));
		assert!(hit(419.5, 0.));
		assert!(!hit(420.5, 0.));
		assert!(overlaps(doc, DVec2::new(419., 0.), DVec2::new(419., 0.), [10., 10.], 3.));
		assert!(!overlaps(doc, DVec2::new(300., 20.), DVec2::new(500., 120.), [6., 40.], 2.));
	}

	#[tokio::test]
	async fn edit_width_at_existing_anchor_and_junction() {
		let mut editor = setup().await;
		for x in [-360., 0., 360.] {
			point(&mut editor, x, 0., 40.).await;
		}
		editor.handle_message(R::Finish).await;
		editor.handle_message(R::Mode { index: 4 }).await;
		point(&mut editor, 0., 0., 64.).await;
		assert_eq!(widths(editor.active_document()), [[40., 64.], [40., 64.]]);
		editor.handle_message(R::Mode { index: 0 }).await;
		point(&mut editor, 0., 0., 12.).await;
		point(&mut editor, 0., 125., 12.).await;
		point(&mut editor, 90., 215., 22.).await;
		editor.handle_message(R::Finish).await;
		assert_eq!(widths(editor.active_document()), [[12., 12.], [12., 22.], [40., 64.], [40., 64.]]);
		point(&mut editor, -195., 0., 16.).await;
		point(&mut editor, -240., -110., 16.).await;
		point(&mut editor, -160., -210., 8.).await;
		editor.handle_message(R::Finish).await;
	}

	fn levels(doc: &DocumentMessageHandler) -> Vec<i32> {
		let layer = doc.metadata().all_layers().next().unwrap();
		let profile = Profile::read(doc, road_node(doc, layer).unwrap()).unwrap();
		let vector = doc.network_interface.upstream_path_node_vector(layer).unwrap();
		let mut result: Vec<_> = vector.segment_iter().map(|(id, ..)| profile.data.level(id)).collect();
		result.sort();
		result
	}

	#[tokio::test]
	async fn section_order_over_and_under() {
		let mut editor = setup().await;
		for (x, y) in [(-380., 0.), (360., 0.), (360., -190.), (150., -190.), (150., 190.), (-150., 190.), (-150., -190.)] {
			point(&mut editor, x, y, 32.).await;
		}
		editor.handle_message(R::Finish).await;
		editor.handle_message(R::Mode { index: 5 }).await;
		point(&mut editor, 150., 90., 32.).await;
		editor.handle_message(R::Mode { index: 6 }).await;
		point(&mut editor, -150., 90., 32.).await;
		let doc = editor.active_document();
		assert_eq!(doc.metadata().all_layers().count(), 1);
		assert_eq!(levels(doc), [-1, 0, 0, 0, 0, 1]);
		let node = road_node(doc, doc.metadata().all_layers().next().unwrap()).unwrap();
		let loaded = DocumentMessageHandler::deserialize_document(&doc.serialize_document()).unwrap();
		assert_eq!(Profile::read(&loaded, node).unwrap().data.encode(), Profile::read(doc, node).unwrap().data.encode());
		editor.handle_message(R::Mode { index: 7 }).await;
		point(&mut editor, -150., 90., 32.).await;
		assert_eq!(levels(editor.active_document()), [0, 0, 0, 0, 0, 1]);
		editor.handle_message(DocumentMessage::Undo).await;
		assert_eq!(levels(editor.active_document()), [-1, 0, 0, 0, 0, 1]);
		editor.handle_message(R::Mode { index: 4 }).await;
		point(&mut editor, 150., 90., 22.).await;
		assert_eq!(levels(editor.active_document()), [-1, 0, 0, 0, 0, 1, 1]);
		editor.handle_message(R::Mode { index: 0 }).await;
		point(&mut editor, -150., -90., 12.).await;
		point(&mut editor, -270., -90., 12.).await;
		editor.handle_message(R::Finish).await;
		assert_eq!(levels(editor.active_document()), [-1, -1, -1, 0, 0, 0, 0, 1, 1]);
	}

	#[tokio::test]
	async fn edit_section_curve_and_junction() {
		let mut editor = setup().await;
		point(&mut editor, -300., 240., 68.).await;
		point(&mut editor, 300., -240., 68.).await;
		editor.handle_message(R::Finish).await;
		point(&mut editor, 0., 0., 48.).await;
		point(&mut editor, 130., 265., 48.).await;
		editor.handle_message(R::Finish).await;
		editor.handle_message(R::Mode { index: 8 }).await;
		point(&mut editor, 26., 53., 48.).await;
		for (field, value) in [(0, 54.), (1, 36.), (2, 2.)] {
			editor.handle_message(R::Edit { field, value }).await;
		}
		assert_eq!(levels(editor.active_document()), [0, 0, 2]);
		assert_eq!(widths(editor.active_document()), [[36., 54.], [68., 68.], [68., 68.]]);
		for (field, value) in [(2, 0.), (3, 30.), (4, 55.)] {
			editor.handle_message(R::Edit { field, value }).await;
		}
		let doc = editor.active_document();
		let layer = doc.metadata().all_layers().next().unwrap();
		let node = road_node(doc, layer).unwrap();
		let vector = doc.network_interface.upstream_path_node_vector(layer).unwrap();
		let (id, curve, _, _) = vector.segment_iter().find(|(_, c, _, _)| matches!(c, kurbo::PathSeg::Cubic(_))).unwrap();
		let (anchor, _, _) = vector.segment_points_from_id(id).unwrap();
		let profile = Profile::read(doc, node).unwrap();
		assert_eq!(profile.data.bevel(anchor), 55.);
		use kurbo::ParamCurve;
		assert!((curve.eval(0.5).distance(curve.start().lerp(curve.end(), 0.5)) - 30.).abs() < 1e-5);
		let loaded = DocumentMessageHandler::deserialize_document(&doc.serialize_document()).unwrap();
		assert_eq!(Profile::read(&loaded, node).unwrap().data.bevel(anchor), 55.);
		editor.handle_message(DocumentMessage::Undo).await;
		assert_eq!(Profile::read(editor.active_document(), node).unwrap().data.bevel(anchor), 0.);
	}

	#[tokio::test]
	async fn drag_width_once_and_undo() {
		let mut editor = setup().await;
		point(&mut editor, -200., 0., 40.).await;
		point(&mut editor, 200., 0., 40.).await;
		editor.handle_message(R::Finish).await;
		editor.handle_message(R::Mode { index: 8 }).await;
		point(&mut editor, -80., 0., 40.).await;
		editor.drag_tool(ToolType::Road, 0., 20., 0., 32., ModifierKeys::empty()).await;
		assert_eq!(widths(editor.active_document()), [[64., 64.]]);
		editor.handle_message(DocumentMessage::Undo).await;
		assert_eq!(widths(editor.active_document()), [[40., 40.]]);
	}

	#[tokio::test]
	async fn branch_sides_survive_split_and_save() {
		use kurbo::ParamCurve;
		let mut editor = setup().await;
		point(&mut editor, -320., -100., 60.).await;
		point(&mut editor, 320., -100., 60.).await;
		editor.handle_message(R::Finish).await;
		point(&mut editor, 0., -100., 44.).await;
		point(&mut editor, 0., 250., 36.).await;
		editor.handle_message(R::Finish).await;
		editor.handle_message(R::Mode { index: 8 }).await;
		point(&mut editor, 0., -30., 44.).await;
		for (field, value) in [(4, 35.), (5, 0.), (6, 92.)] {
			editor.handle_message(R::Edit { field, value }).await;
		}
		let doc = editor.active_document();
		let layer = doc.metadata().all_layers().next().unwrap();
		let node = road_node(doc, layer).unwrap();
		let profile = Profile::read(doc, node).unwrap();
		let loaded = DocumentMessageHandler::deserialize_document(&doc.serialize_document()).unwrap();
		assert_eq!(Profile::read(&loaded, node).unwrap().data.encode(), profile.data.encode());
		editor.handle_message(R::Mode { index: 4 }).await;
		point(&mut editor, 0., 100., 40.).await;
		let doc = editor.active_document();
		let profile = Profile::read(doc, node).unwrap();
		let vector = doc.network_interface.upstream_path_node_vector(layer).unwrap();
		let (id, _, a, _) = vector.segment_iter().find(|(_, c, _, _)| c.start().distance(c.end()) == 200.).unwrap();
		let sides = super::RoadTool::sides(&vector, &profile.data, a, id);
		assert_eq!(sides.map(|pair| profile.data.corner_radius(a, pair.unwrap())), [0., 92.]);
	}

	#[tokio::test]
	async fn direct_mouse_and_shortcuts() {
		let check_width = |doc: &DocumentMessageHandler, expected: f64| {
			let pairs = widths(doc);
			assert_eq!(pairs.len(), 1);
			assert!(pairs[0].iter().all(|v| (*v - expected).abs() < 1e-8), "{pairs:?}");
		};
		let mut editor = EditorTestUtils::create();
		editor.new_document().await;
		editor.select_tool(ToolType::Road).await;
		point(&mut editor, -200., 0., 60.).await;
		point(&mut editor, 200., 0., 60.).await;
		editor.handle_message(R::Finish).await;
		// Click inside the painted road, well outside the old centerline target.
		editor.click_tool(ToolType::Road, MouseKeys::LEFT, (50., 18.).into(), ModifierKeys::empty()).await;
		editor.press(Key::BracketRight, ModifierKeys::empty()).await;
		check_width(editor.active_document(), 62.);
		editor.drag_tool(ToolType::Road, 65., 31., 65., 40., ModifierKeys::empty()).await;
		check_width(editor.active_document(), 80.);
		editor.handle_message(DocumentMessage::Undo).await;
		check_width(editor.active_document(), 62.);
		editor.click_tool(ToolType::Road, MouseKeys::LEFT, (0., 0.).into(), ModifierKeys::SHIFT).await;
		editor.click_tool(ToolType::Road, MouseKeys::LEFT, (0., 200.).into(), ModifierKeys::empty()).await;
		editor.handle_message(R::Finish).await;
		assert_eq!(widths(editor.active_document()).len(), 3);
		assert_eq!(editor.active_document().metadata().all_layers().count(), 1);
	}

	#[tokio::test]
	async fn drag_section_and_shared_endpoint() {
		let mut editor = EditorTestUtils::create();
		editor.new_document().await;
		editor.select_tool(ToolType::Road).await;
		point(&mut editor, -200., 0., 40.).await;
		point(&mut editor, 200., 0., 40.).await;
		editor.handle_message(R::Finish).await;
		editor.click_tool(ToolType::Road, MouseKeys::LEFT, (0., 0.).into(), ModifierKeys::SHIFT).await;
		point(&mut editor, 0., 200., 20.).await;
		editor.handle_message(R::Finish).await;
		let positions = |doc: &DocumentMessageHandler| {
			let layer = doc.metadata().all_layers().next().unwrap();
			let vector = doc.network_interface.upstream_path_node_vector(layer).unwrap();
			let mut points = vector
				.anchor_points()
				.map(|id| {
					let p = doc.metadata().transform_to_viewport(layer).transform_point2(vector.position_from_id(id).unwrap());
					(p.x.round() as i32, p.y.round() as i32)
				})
				.collect::<Vec<_>>();
			points.sort();
			points
		};
		editor.handle_message(R::Mode { index: 8 }).await;
		let original = positions(editor.active_document());
		let widths_before = widths(editor.active_document());
		editor.drag_tool(ToolType::Road, 0., 100., 60., 130., ModifierKeys::empty()).await;
		assert_eq!(positions(editor.active_document()), [(-200, 0), (60, 30), (60, 230), (200, 0)]);
		assert_eq!(widths(editor.active_document()), widths_before);
		editor.drag_tool(ToolType::Road, 60., 30., 40., 10., ModifierKeys::empty()).await;
		assert_eq!(positions(editor.active_document()), [(-200, 0), (40, 10), (60, 230), (200, 0)]);
		editor.handle_message(DocumentMessage::Undo).await;
		editor.handle_message(DocumentMessage::Undo).await;
		assert_eq!(positions(editor.active_document()), original);
	}

	#[tokio::test]
	async fn draw_curve_and_split_without_reshaping() {
		use kurbo::{ParamCurve, ParamCurveArclen};
		let mut editor = EditorTestUtils::create();
		editor.new_document().await;
		editor.select_tool(ToolType::Road).await;
		point(&mut editor, -200., 0., 20.).await;
		editor.handle_message(R::Width { value: 60. }).await;
		editor.drag_tool(ToolType::Road, 200., 0., 200., 160., ModifierKeys::empty()).await;
		editor.handle_message(R::Finish).await;
		let curves = |doc: &DocumentMessageHandler| {
			let layer = doc.metadata().all_layers().next().unwrap();
			let vector = doc.network_interface.upstream_path_node_vector(layer).unwrap();
			vector.segment_iter().map(|(_, c, _, _)| c).collect::<Vec<_>>()
		};
		let original = curves(editor.active_document())[0];
		assert!(original.arclen(0.001) > 400.);
		let mid = original.eval(0.5);
		editor.move_mouse(mid.x, mid.y, ModifierKeys::empty(), MouseKeys::empty()).await;
		editor.press(Key::Insert, ModifierKeys::empty()).await;
		let split = curves(editor.active_document());
		assert_eq!(split.len(), 2);
		let length: f64 = split.iter().map(|c| c.arclen(0.0001)).sum();
		assert!((original.arclen(0.0001) - length).abs() < 0.001);
		let w = widths(editor.active_document());
		assert!((w[0][1] - 40.).abs() < 0.001 && (w[1][0] - 40.).abs() < 0.001);
		for i in 0..=40 {
			let t = i as f64 / 40.;
			let p = original.eval(t);
			use kurbo::ParamCurveNearest;
			assert!(split.iter().any(|c| c.nearest(p, 1e-7).distance_sq < 1e-6));
		}
		editor.handle_message(DocumentMessage::Undo).await;
		assert_eq!(curves(editor.active_document()), [original]);
	}

	#[tokio::test]
	async fn joined_curves_share_a_smooth_anchor() {
		use kurbo::ParamCurve;
		let mut editor = EditorTestUtils::create();
		editor.new_document().await;
		editor.select_tool(ToolType::Road).await;
		point(&mut editor, -370., 100., 38.).await;
		editor.drag_tool(ToolType::Road, -130., -120., -5., -120., ModifierKeys::empty()).await;
		editor.drag_tool(ToolType::Road, 130., 120., 255., 120., ModifierKeys::empty()).await;
		point(&mut editor, 370., -100., 38.).await;
		editor.handle_message(R::Finish).await;
		let doc = editor.active_document();
		let layer = doc.metadata().all_layers().next().unwrap();
		let vector = doc.network_interface.upstream_path_node_vector(layer).unwrap();
		assert_eq!(vector.segment_iter().count(), 3);
		assert!(vector.segment_iter().all(|(_, c, _, _)| matches!(c, kurbo::PathSeg::Cubic(_))));
		let center = vector.segment_iter().find(|(_, c, _, _)| c.eval(0.5).distance(kurbo::Point::ORIGIN) < 0.001).unwrap().1;
		assert!((center.eval(0.01).y - center.start().y).abs() < 0.1);
		editor.click_tool(ToolType::Road, MouseKeys::LEFT, (0., 0.).into(), ModifierKeys::SHIFT).await;
		editor.drag_tool(ToolType::Road, 0., -250., 120., -250., ModifierKeys::empty()).await;
		editor.handle_message(R::Finish).await;
		let doc = editor.active_document();
		assert_eq!(doc.metadata().all_layers().count(), 1);
		let vector = doc.network_interface.upstream_path_node_vector(layer).unwrap();
		assert!(vector.anchor_points().any(|p| vector.segment_iter().filter(|(_, _, a, b)| *a == p || *b == p).count() == 3));
	}

	#[tokio::test]
	async fn delete_inserted_curve_point_restores_geometry() {
		use kurbo::ParamCurve;
		let mut editor = EditorTestUtils::create();
		editor.new_document().await;
		editor.select_tool(ToolType::Road).await;
		point(&mut editor, -200., 0., 20.).await;
		editor.handle_message(R::Width { value: 60. }).await;
		editor.drag_tool(ToolType::Road, 200., 0., 200., 160., ModifierKeys::empty()).await;
		editor.handle_message(R::Finish).await;
		let curves = |doc: &DocumentMessageHandler| {
			let layer = doc.metadata().all_layers().next().unwrap();
			let vector = doc.network_interface.upstream_path_node_vector(layer).unwrap();
			vector.segment_iter().map(|(_, c, _, _)| c).collect::<Vec<_>>()
		};
		let before = curves(editor.active_document())[0];
		let mid = before.eval(0.43);
		editor.move_mouse(mid.x, mid.y, ModifierKeys::empty(), MouseKeys::empty()).await;
		editor.press(Key::Insert, ModifierKeys::empty()).await;
		assert_eq!(curves(editor.active_document()).len(), 2);
		editor.click_tool(ToolType::Road, MouseKeys::LEFT, (mid.x, mid.y).into(), ModifierKeys::empty()).await;
		editor.press(Key::Delete, ModifierKeys::empty()).await;
		let after = curves(editor.active_document());
		assert_eq!(after.len(), 1);
		let reverse = before.start().distance(after[0].start()) > 0.01;
		for i in 0..=40 {
			let t = i as f64 / 40.;
			assert!(before.eval(t).distance(after[0].eval(if reverse { 1. - t } else { t })) < 0.001);
		}
		assert_eq!(widths(editor.active_document()), [[20., 60.]]);
		editor.handle_message(DocumentMessage::Undo).await;
		assert_eq!(curves(editor.active_document()).len(), 2);
	}

	#[tokio::test]
	async fn right_click_branch_moves_and_scales_as_one_road() {
		let mut editor = EditorTestUtils::create();
		editor.new_document().await;
		editor.select_tool(ToolType::Road).await;
		point(&mut editor, -200., 0., 40.).await;
		point(&mut editor, 200., 0., 40.).await;
		editor.handle_message(R::Finish).await;
		editor.handle_message(R::Width { value: 20. }).await;
		editor.click_tool(ToolType::Road, MouseKeys::RIGHT, (0., 12.).into(), ModifierKeys::empty()).await;
		point(&mut editor, 0., 200., 20.).await;
		editor.click_tool(ToolType::Road, MouseKeys::RIGHT, (0., 200.).into(), ModifierKeys::empty()).await;
		assert_eq!(widths(editor.active_document()), [[20., 20.], [40., 40.], [40., 40.]]);
		editor.click_tool(ToolType::Road, MouseKeys::LEFT, (0., 0.).into(), ModifierKeys::empty()).await;
		editor.press(Key::Delete, ModifierKeys::empty()).await;
		assert_eq!(widths(editor.active_document()).len(), 3);
		editor.drag_tool(ToolType::Road, 0., 100., 60., 130., ModifierKeys::empty()).await;
		let doc = editor.active_document();
		assert_eq!(doc.metadata().all_layers().count(), 1);
		let layer = doc.metadata().all_layers().next().unwrap();
		let vector = doc.network_interface.upstream_path_node_vector(layer).unwrap();
		let mut positions = vector
			.anchor_points()
			.map(|id| {
				let p = doc.metadata().transform_to_viewport(layer).transform_point2(vector.position_from_id(id).unwrap());
				(p.x.round() as i32, p.y.round() as i32)
			})
			.collect::<Vec<_>>();
		positions.sort();
		assert_eq!(positions, [(-140, 30), (60, 30), (60, 230), (260, 30)]);
		editor.press(Key::BracketRight, ModifierKeys::empty()).await;
		let w = widths(editor.active_document());
		assert!((w[0][0] - 22.).abs() < 0.001 && (w[1][0] - 44.).abs() < 0.001 && (w[2][0] - 44.).abs() < 0.001);
	}

	#[tokio::test]
	async fn delete_hand_drawn_bend_preserves_ends_and_last_segment() {
		let mut editor = EditorTestUtils::create();
		editor.new_document().await;
		editor.select_tool(ToolType::Road).await;
		point(&mut editor, -200., 100., 30.).await;
		point(&mut editor, 0., -80., 50.).await;
		point(&mut editor, 200., 100., 60.).await;
		editor.handle_message(R::Finish).await;
		for (x, y) in [(0., -80.), (-200., 100.)] {
			editor.click_tool(ToolType::Road, MouseKeys::LEFT, (x, y).into(), ModifierKeys::empty()).await;
			editor.press(Key::Delete, ModifierKeys::empty()).await;
			let doc = editor.active_document();
			assert_eq!(widths(doc), [[30., 60.]]);
			let layer = doc.metadata().all_layers().next().unwrap();
			let vector = doc.network_interface.upstream_path_node_vector(layer).unwrap();
			assert_eq!(vector.anchor_points().count(), 2);
			assert!(matches!(vector.segment_iter().next().unwrap().1, kurbo::PathSeg::Cubic(_)));
		}
	}

	#[tokio::test]
	async fn remove_bent_branch_restores_curved_trunk_and_undo() {
		use kurbo::ParamCurve;
		let mut editor = EditorTestUtils::create();
		editor.new_document().await;
		editor.select_tool(ToolType::Road).await;
		editor.handle_message(R::Width { value: 48. }).await;
		editor.drag_tool(ToolType::Road, -360., 0., -120., -160., ModifierKeys::empty()).await;
		editor.handle_message(R::Width { value: 64. }).await;
		editor.drag_tool(ToolType::Road, 360., 0., 600., 160., ModifierKeys::empty()).await;
		editor.handle_message(R::Finish).await;
		let layer = editor.active_document().metadata().all_layers().next().unwrap();
		let geometry = |doc: &DocumentMessageHandler| doc.network_interface.upstream_path_node_vector(layer).unwrap();
		let original = geometry(editor.active_document()).segment_iter().next().unwrap().1;
		let root = original.eval(0.5);
		editor.handle_message(R::Width { value: 30. }).await;
		editor.click_tool(ToolType::Road, MouseKeys::RIGHT, (root.x, root.y).into(), ModifierKeys::empty()).await;
		point(&mut editor, 0., 80., 30.).await;
		point(&mut editor, 130., 200., 24.).await;
		point(&mut editor, 260., 200., 24.).await;
		editor.handle_message(R::Finish).await;
		assert_eq!(geometry(editor.active_document()).segment_iter().count(), 5);
		editor.click_tool(ToolType::Road, MouseKeys::LEFT, (65., 140.).into(), ModifierKeys::empty()).await;
		editor.press(Key::Delete, ModifierKeys::SHIFT).await;
		let after = geometry(editor.active_document());
		assert_eq!(after.anchor_points().count(), 2);
		assert_eq!(widths(editor.active_document()), [[48., 64.]]);
		let curve = after.segment_iter().next().unwrap().1;
		let reverse = original.start().distance(curve.start()) > 0.01;
		for i in 0..=40 {
			let t = i as f64 / 40.;
			assert!(original.eval(t).distance(curve.eval(if reverse { 1. - t } else { t })) < 0.001);
		}
		editor.handle_message(DocumentMessage::Undo).await;
		assert_eq!(geometry(editor.active_document()).segment_iter().count(), 5);
	}

	#[tokio::test]
	async fn branch_delete_protects_junctions_and_cuts_fork_to_fork_links() {
		let mut editor = setup().await;
		for (x, y) in [(-300., 0.), (300., 0.)] {
			point(&mut editor, x, y, 32.).await;
		}
		editor.handle_message(R::Finish).await;
		for (x, y) in [(-120., 200.), (120., 200.), (120., -200.)] {
			point(&mut editor, x, 0., 16.).await;
			point(&mut editor, x, y, 16.).await;
			editor.handle_message(R::Finish).await;
		}
		editor.handle_message(R::Mode { index: 9 }).await;
		for (x, y, count) in [(120., 0., 6), (0., 0., 5)] {
			editor.click_tool(ToolType::Road, MouseKeys::LEFT, (x, y).into(), ModifierKeys::empty()).await;
			editor.press(Key::Delete, ModifierKeys::SHIFT).await;
			assert_eq!(widths(editor.active_document()).len(), count);
		}
	}

	#[tokio::test]
	async fn stretch_scaling_stops_at_forks_and_preserves_tapers() {
		let mut editor = setup().await;
		point(&mut editor, -300., 0., 40.).await;
		point(&mut editor, 300., 0., 40.).await;
		editor.handle_message(R::Finish).await;
		point(&mut editor, 0., 0., 20.).await;
		point(&mut editor, 0., 100., 20.).await;
		point(&mut editor, 0., 200., 30.).await;
		editor.handle_message(R::Finish).await;
		editor.handle_message(R::Mode { index: 9 }).await;
		editor.click_tool(ToolType::Road, MouseKeys::LEFT, (0., 50.).into(), ModifierKeys::empty()).await;
		editor.handle_message(R::Wheel { level: false }).await;
		let w = widths(editor.active_document());
		assert_eq!(w, [[18., 18.], [18., 27.], [40., 40.], [40., 40.]]);
		editor.handle_message(R::Wheel { level: false }).await;
		editor.handle_message(R::Abort).await;
		assert_eq!(widths(editor.active_document()), [[20., 20.], [20., 30.], [40., 40.], [40., 40.]]);
	}

	#[tokio::test]
	async fn reconnect_two_roads_and_undo() {
		let mut editor = setup().await;
		for y in [-150., 150.] {
			point(&mut editor, -300., y, 40.).await;
			point(&mut editor, 300., y, 40.).await;
			editor.handle_message(R::Finish).await;
		}
		assert_eq!(editor.active_document().metadata().all_layers().count(), 2);
		point(&mut editor, 0., -150., 20.).await;
		point(&mut editor, 0., 150., 20.).await;
		editor.handle_message(R::Finish).await;
		assert_eq!(editor.active_document().metadata().all_layers().count(), 1);
		assert_eq!(widths(editor.active_document()).len(), 5);
		editor.handle_message(R::Mode { index: 9 }).await;
		editor.click_tool(ToolType::Road, MouseKeys::LEFT, (0., 0.).into(), ModifierKeys::empty()).await;
		editor.press(Key::Delete, ModifierKeys::SHIFT).await;
		let doc = editor.active_document();
		let layer = doc.metadata().all_layers().next().unwrap();
		let v = doc.network_interface.upstream_path_node_vector(layer).unwrap();
		assert_eq!(v.segment_iter().count(), 2);
		for (id, ..) in v.segment_iter() {
			assert_eq!(super::connected(&v, id, true).len(), 1);
		}
		// Each new drag must resolve its own component, even on the same layer.
		for (y, dy) in [(-150., -40.), (150., 60.)] {
			editor.drag_tool(ToolType::Road, 0., y, 0., y + dy, ModifierKeys::empty()).await;
		}
		let doc = editor.active_document();
		let vector = doc.network_interface.upstream_path_node_vector(layer).unwrap();
		let to_viewport = doc.metadata().transform_to_viewport(layer);
		let mut ys = vector.anchors().map(|(_, p)| to_viewport.transform_point2(p).y.round() as i32).collect::<Vec<_>>();
		ys.sort_unstable();
		assert_eq!(ys, [-190, -190, 210, 210]);
		editor.handle_message(DocumentMessage::Undo).await;
		editor.handle_message(DocumentMessage::Undo).await;
		editor.handle_message(DocumentMessage::Undo).await;
		assert_eq!(widths(editor.active_document()).len(), 5);
		editor.handle_message(DocumentMessage::Undo).await;
		assert_eq!(editor.active_document().metadata().all_layers().count(), 2);
	}

	#[tokio::test]
	async fn crossing_flip_is_local_and_persisted() {
		let mut editor = setup().await;
		point(&mut editor, -300., 0., 40.).await;
		point(&mut editor, 300., 0., 40.).await;
		editor.handle_message(R::Finish).await;
		editor.handle_message(R::Mode { index: 1 }).await;
		for (x, y) in [(-100., -120.), (-100., 120.), (100., 120.), (100., -120.)] {
			point(&mut editor, x, y, 24.).await;
		}
		editor.handle_message(R::Finish).await;
		editor.handle_message(R::Mode { index: 9 }).await;
		editor.move_mouse(-100., 0., ModifierKeys::empty(), MouseKeys::empty()).await;
		editor.press(Key::KeyX, ModifierKeys::empty()).await;
		let doc = editor.active_document();
		let nodes: Vec<_> = doc.metadata().all_layers().filter_map(|l| road_node(doc, l)).collect();
		assert_eq!(nodes.len(), 2);
		let saved = DocumentMessageHandler::deserialize_document(&doc.serialize_document()).unwrap();
		for node in &nodes {
			let profile = Profile::read(&saved, *node).unwrap();
			assert_eq!(profile.data.crossings.len(), 1);
			assert!(!profile.data.crossings[0].mask.is_empty());
		}
		editor.handle_message(DocumentMessage::Undo).await;
		for node in nodes {
			assert!(Profile::read(editor.active_document(), node).unwrap().data.crossings.is_empty());
		}
	}

	#[tokio::test]
	async fn cut_repairs_angled_straight_arms_at_both_ends() {
		let mut editor = setup().await;
		for y in [-150., 150.] {
			for (x, h) in [(-300., y), (0., y * 0.8), (300., y)] {
				point(&mut editor, x, h, 40.).await;
			}
			editor.handle_message(R::Finish).await;
		}
		point(&mut editor, 0., -120., 20.).await;
		point(&mut editor, 32., 0., 20.).await;
		point(&mut editor, 0., 120., 20.).await;
		editor.handle_message(R::Finish).await;
		editor.handle_message(R::Mode { index: 9 }).await;
		editor.click_tool(ToolType::Road, MouseKeys::LEFT, (16., -60.).into(), ModifierKeys::empty()).await;
		editor.press(Key::Delete, ModifierKeys::SHIFT).await;
		let doc = editor.active_document();
		let layer = doc.metadata().all_layers().next().unwrap();
		let v = doc.network_interface.upstream_path_node_vector(layer).unwrap();
		assert_eq!(v.segment_iter().filter(|(_, c, ..)| matches!(c, kurbo::PathSeg::Cubic(_))).count(), 2);
		for (id, ..) in v.segment_iter() {
			assert_eq!(super::connected(&v, id, true).len(), 3);
		}
	}
}
