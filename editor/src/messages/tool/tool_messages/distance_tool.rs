use super::tool_prelude::*;
use crate::messages::portfolio::document::overlays::utility_types::{OverlayContext, Pivot};
use crate::messages::portfolio::document::utility_types::document_metadata::LayerNodeIdentifier;
use kurbo::{Affine, ParamCurveArclen};

const UNITS: [(&str, f64); 7] = [("mi", 1609.344), ("km", 1000.), ("m", 1.), ("ft", 0.3048), ("in", 0.0254), ("cm", 0.01), ("mm", 0.001)];

pub(super) fn distance_label(document: &DocumentMessageHandler, length: f64) -> String {
	let Some((meters, unit)) = &document.map_scale else { return format!("{length:.2} px") };
	let factor = UNITS.iter().find(|(name, _)| name == unit).map(|(_, factor)| *factor).unwrap_or(1.);
	let value = length * meters / factor;
	let digits = if value.abs() < 0.01 { 6 } else { 3 };
	format!("{value:.digits$} {unit}")
}

pub(super) fn label(context: &OverlayContext, position: DVec2, text: &str) {
	context.text(
		text,
		"#ffffff",
		Some("#174764"),
		DAffine2::from_translation(position + DVec2::new(14., -20.)),
		5.,
		[Pivot::Start, Pivot::Middle],
	);
}

pub(super) fn length(points: &[DVec2]) -> f64 {
	points.windows(2).map(|pair| pair[0].distance(pair[1])).sum()
}

fn object_measurements(document: &DocumentMessageHandler, layer: LayerNodeIdentifier) -> Option<(DVec2, f64)> {
	let metadata = document.metadata();
	if !layer.exists(metadata) {
		return None;
	}
	let [min, max] = metadata.bounding_box_document(layer)?;
	let transform = Affine::new(metadata.transform_to_document(layer).to_cols_array());
	// A road paints the same path twice. Measure the editable centerline only once.
	let path_length = if super::road_tool::road_node(document, layer).is_some() {
		let vector = document.network_interface.upstream_path_node_vector(layer)?;
		vector.segment_iter().map(|(_, seg, _, _)| (transform * seg).arclen(0.001)).sum()
	} else {
		metadata.layer_outline(layer).map(|path| path.segments().map(|seg| (transform * seg).arclen(0.001)).sum::<f64>()).sum()
	};
	Some((max - min, path_length))
}

#[derive(ExtractField)]
pub struct DistanceTool {
	document: Option<DocumentId>,
	points: Vec<DVec2>,
	finished: bool,
	object_mode: bool,
	tracked: Option<LayerNodeIdentifier>,
	known: f64,
	unit: usize,
	scale: Option<f64>,
}

impl Default for DistanceTool {
	fn default() -> Self {
		Self {
			document: None,
			points: Vec::new(),
			finished: false,
			object_mode: false,
			tracked: None,
			known: 1.,
			unit: 0,
			scale: None,
		}
	}
}

#[impl_message(Message, ToolMessage, Distance)]
#[cfg_attr(feature = "wasm", derive(tsify::Tsify))]
#[derive(PartialEq, Clone, Debug, serde::Serialize, serde::Deserialize)]
pub enum DistanceToolMessage {
	Overlays { context: OverlayContext },
	Move,
	Place,
	Finish,
	Back,
	Abort,
	ClearScale,
	Calibrate,
	SetUnit { index: usize },
	SetKnown { value: f64 },
	Object { enabled: bool },
}

impl ToolMetadata for DistanceTool {
	fn icon_name(&self) -> String {
		"VectorDistanceTool".into()
	}
	fn tooltip_label(&self) -> String {
		"Distance Tool".into()
	}
	fn tooltip_description(&self) -> String {
		"Trace a route or track an object's size and path length. Set a known distance to calibrate the document.".into()
	}
	fn tool_type(&self) -> ToolType {
		ToolType::Distance
	}
}
impl ToolEditTarget for DistanceTool {
	fn edit_target(&self) -> EditTarget {
		EditTarget::Nothing
	}
}
impl ToolContextMenu for DistanceTool {
	fn context_menu_available(&self) -> bool {
		false
	}
}
impl ToolTransition for DistanceTool {
	fn event_to_message_map(&self) -> EventToMessageMap {
		EventToMessageMap {
			overlay_provider: Some(|context| DistanceToolMessage::Overlays { context }.into()),
			canvas_transformed: Some(DistanceToolMessage::Move.into()),
			tool_abort: Some(DistanceToolMessage::Abort.into()),
			switched_to_another_tool: Some(DistanceToolMessage::Abort.into()),
			..Default::default()
		}
	}
}

impl LayoutHolder for DistanceTool {
	fn layout(&self) -> Layout {
		use DistanceToolMessage as M;
		let units = UNITS
			.iter()
			.enumerate()
			.map(|(index, &(name, _))| MenuListEntry::new(name.to_string()).label(name).on_commit(move |_| M::SetUnit { index }.into()))
			.collect();
		let scale = self
			.scale
			.map_or_else(|| "Uncalibrated".to_string(), |meters| format!("1 {} = {:.3} px", UNITS[self.unit].0, UNITS[self.unit].1 / meters));
		Layout(vec![LayoutGroup::row(vec![
			DropdownInput::new(vec![vec![
				MenuListEntry::new("Trace").label("Trace").on_commit(|_| M::Object { enabled: false }.into()),
				MenuListEntry::new("Object").label("Object").on_commit(|_| M::Object { enabled: true }.into()),
			]])
			.selected_index(Some(self.object_mode as u32))
			.widget_instance(),
			Separator::new(SeparatorStyle::Unrelated).widget_instance(),
			TextLabel::new("Known distance").widget_instance(),
			NumberInput::new(Some(self.known))
				.min(0.000001)
				.on_update(|n: &NumberInput| M::SetKnown { value: n.value.unwrap_or(1.) }.into())
				.widget_instance(),
			DropdownInput::new(vec![units]).selected_index(Some(self.unit as u32)).widget_instance(),
			TextButton::new("Calibrate")
				.disabled(if self.object_mode { self.tracked.is_none() } else { self.points.len() < 2 })
				.tooltip_description("Assign the known distance to the traced route or tracked object's full path length.")
				.on_update(|_| M::Calibrate.into())
				.widget_instance(),
			TextButton::new("Reset scale").disabled(self.scale.is_none()).on_update(|_| M::ClearScale.into()).widget_instance(),
			TextLabel::new(scale).widget_instance(),
		])])
	}
}

impl DistanceTool {
	fn clear(&mut self) {
		self.points.clear();
		self.finished = false;
		self.tracked = None;
	}

	fn draw(&self, document: &DocumentMessageHandler, pointer: DVec2, mut overlay: OverlayContext) {
		let transform = document.metadata().document_to_viewport;
		if self.object_mode {
			let Some(layer) = self.tracked.or_else(|| document.click_based_on_position(pointer)) else {
				return;
			};
			let Some((size, path)) = object_measurements(document, layer) else { return };
			let Some([min, max]) = document.metadata().bounding_box_document(layer) else { return };
			let corners = [min, DVec2::new(max.x, min.y), max, DVec2::new(min.x, max.y)].map(|p| transform.transform_point2(p));
			for i in 0..4 {
				overlay.line(corners[i], corners[(i + 1) % 4], Some("#009fe3"), Some(1.));
			}
			let show = |v| distance_label(document, v);
			for (i,(name,v)) in [("Width",size.x),("Height",size.y),("Path",path)].into_iter().enumerate(){
 label(&overlay,corners[0]+DVec2::new(0.,i as f64*25.),&format!("{name} {}",show(v)));
 }
			return;
		}
		if self.points.is_empty() {
			return;
		}
		let mut points = self.points.clone();
		if !self.finished {
			points.push(pointer);
		}
		let mut prev = None;
		for &p in &points {
			let pos = transform.transform_point2(p);
			if let Some(a) = prev {
				overlay.line(a, pos, Some("#009fe3"), Some(2.));
			}
			overlay.circle(pos, 4., Some("#ffffff"), Some("#007bad"));
			prev = Some(pos);
		}
		let mut text = distance_label(document, length(&points));
		if points.len() > 2 {
			let segment = length(&points[points.len() - 2..]);
			text = format!("Total {text}   Segment {}", distance_label(document, segment));
		}
		if let Some(pos) = prev {
			label(&overlay, pos, &text);
		}
	}
}

#[message_handler_data]
impl<'a> MessageHandler<ToolMessage, &mut ToolActionMessageContext<'a>> for DistanceTool {
	fn process_message(&mut self, message: ToolMessage, responses: &mut VecDeque<Message>, context: &mut ToolActionMessageContext<'a>) {
		use DistanceToolMessage as M;
		let document = &*context.document;
		if self.document != Some(context.document_id) {
			self.clear();
			self.document = Some(context.document_id);
			self.scale = document.map_scale.as_ref().map(|(scale, _)| *scale);
			self.unit = document.map_scale.as_ref().and_then(|(_, unit)| UNITS.iter().position(|(name, _)| name == unit)).unwrap_or(0);
			self.send_layout(responses, LayoutTarget::ToolOptions);
		}
		let pointer = document.metadata().document_to_viewport.inverse().transform_point2(context.input.mouse.position);
		match message {
			ToolMessage::UpdateCursor => return responses.add(FrontendMessage::UpdateMouseCursor { cursor: MouseCursorIcon::Crosshair }),
			ToolMessage::UpdateHints => {
				return HintData(vec![HintGroup(vec![
					HintInfo::mouse(MouseMotion::Lmb, "Place point / track object"),
					HintInfo::keys([Key::Enter], "Finish"),
					HintInfo::keys([Key::Backspace], "Remove last"),
					HintInfo::keys([Key::Escape], "Clear"),
				])])
				.send_layout(responses);
			}
			ToolMessage::Distance(m) => match m {
				M::Overlays { context } => return self.draw(document, pointer, context),
				M::Move => return responses.add(OverlaysMessage::Draw),
				M::Object { enabled } => {
					self.clear();
					self.object_mode = enabled;
				}
				M::Place if self.object_mode => {
 let target=self.tracked.and_then(|layer|{
 let (size,path)=object_measurements(document,layer)?;
 let [min,_]=document.metadata().bounding_box_document(layer)?;
 let pos=context.input.mouse.position-document.metadata().document_to_viewport.transform_point2(min)-DVec2::new(14.,-20.);
 let index=(pos.y/25.).round();
 if !(0. ..=175.).contains(&pos.x)||!(0. ..=2.).contains(&index)||(pos.y-index*25.).abs()>11.{return None;}
 Some([size.x,size.y,path][index as usize])
 });
 if let Some(pixels)=target{
 let scale=self.known*UNITS[self.unit].1/pixels;
 if scale.is_finite()&&scale>0.{self.scale=Some(scale);}
 }else{self.tracked=document.click_based_on_position(pointer);}
 },
				M::Place => {
					if self.finished {
						self.clear();
					}
					self.points.push(pointer);
				}
				M::Finish => self.finished = true,
				M::Back => {
					self.points.pop();
					self.finished = false;
				}
				M::Abort => self.clear(),
				M::SetKnown { value } if value.is_finite() && value > 0. => self.known = value,
				M::SetUnit { index } if index < UNITS.len() => self.unit = index,
				M::ClearScale => self.scale = None,
				M::Calibrate => {
					let pixels = if self.object_mode {
						self.tracked.and_then(|layer| object_measurements(document, layer)).map_or(0., |(_, path)| path)
					} else {
						length(&self.points)
					};
					let scale = self.known * UNITS[self.unit].1 / pixels;
					if !scale.is_finite() || scale <= 0. {
						return;
					}
					self.scale = Some(scale);
 if !self.object_mode { self.clear(); }
				}
				_ => return,
			},
			_ => return,
		}
		let setting = self.scale.map(|s| (s, UNITS[self.unit].0.to_owned()));
		if setting != document.map_scale {
			context.document.map_scale = setting;
			responses.add(PortfolioMessage::UpdateOpenDocumentsList);
		}
		self.send_layout(responses, LayoutTarget::ToolOptions);
		responses.add(OverlaysMessage::Draw);
	}
	advertise_actions!(DistanceToolMessageDiscriminant; Move, Place, Finish, Back, Abort);
}

#[cfg(test)]
mod map_tests {
	use super::{DistanceToolMessage as D, distance_label, object_measurements};
	use crate::messages::tool::tool_messages::road_tool::RoadToolMessage as R;
	use crate::test_utils::test_prelude::*;

	#[tokio::test]
	async fn calibrated_trace_and_units_survive_save() {
		let mut editor = EditorTestUtils::create();
		editor.new_document().await;
		for point in [(0., 0.), (60., 0.), (60., 40.)] {
			editor.click_tool(ToolType::Distance, MouseKeys::LEFT, point.into(), ModifierKeys::empty()).await;
		}
		editor.handle_message(D::Calibrate).await;
		assert_eq!(distance_label(editor.active_document(), 200.), "2.000 mi");
		editor.handle_message(D::SetUnit { index: 3 }).await;
		assert_eq!(distance_label(editor.active_document(), 100.), "5280.000 ft");
		let saved = editor.active_document().serialize_document();
		let loaded = super::DocumentMessageHandler::deserialize_document(&saved).unwrap();
		assert_eq!(distance_label(&loaded, 100.), "5280.000 ft");
		editor.handle_message(D::ClearScale).await;
		assert_eq!(distance_label(editor.active_document(), 100.), "100.00 px");
	}

	async fn draw(editor: &mut EditorTestUtils, points: &[(f64, f64)]) {
		for (i, &p) in points.iter().enumerate() {
			let modifiers = if i == 0 { ModifierKeys::SHIFT } else { ModifierKeys::empty() };
			editor.click_tool(ToolType::Road, MouseKeys::LEFT, p.into(), modifiers).await;
		}
		editor.press(Key::Enter, ModifierKeys::empty()).await;
	}

	#[tokio::test]
	async fn road_branch_has_shared_anchor_and_single_undo() {
		let mut editor = EditorTestUtils::create();
		editor.new_document().await;
		draw(&mut editor, &[(0., 100.), (400., 100.)]).await;
		let layer = editor.active_document().metadata().all_layers().next().unwrap();
		assert!((object_measurements(editor.active_document(), layer).unwrap().1 - 400.).abs() < 0.01);
		draw(&mut editor, &[(200., 104.), (200., 300.)]).await;
		let document = editor.active_document();
		assert_eq!(document.metadata().all_layers().count(), 1);
		let vector = document.network_interface.compute_modified_vector(layer).unwrap();
		assert_eq!(vector.point_count(), 4);
		assert_eq!(vector.segment_iter().count(), 3);
		assert!(vector.anchor_points().any(|a| vector.segment_iter().filter(|(_, _, s, e)| *s == a || *e == a).count() == 3));
		assert!((object_measurements(document, layer).unwrap().1 - 600.).abs() < 0.01);
		editor.handle_message(DocumentMessage::Undo).await;
		assert_eq!(editor.active_document().network_interface.compute_modified_vector(layer).unwrap().point_count(), 2);
	}

	#[tokio::test]
	async fn avoid_rejects_crossing_an_object() {
		let mut editor = EditorTestUtils::create();
		editor.new_document().await;
		editor.draw_rect(100., 100., 200., 200.).await;
		editor.select_tool(ToolType::Road).await;
		editor.handle_message(R::Mode { index: 3 }).await;
		draw(&mut editor, &[(50., 150.), (250., 150.)]).await;
		assert_eq!(editor.active_document().metadata().all_layers().count(), 1);
		draw(&mut editor, &[(50., 50.), (250., 50.)]).await;
		assert_eq!(editor.active_document().metadata().all_layers().count(), 2);
	}

	#[tokio::test]
	async fn road_bridge_underpass_and_width() {
		let mut editor = EditorTestUtils::create();
		editor.new_document().await;
		draw(&mut editor, &[(-360., 0.), (-120., 0.), (90., 50.), (360., 50.)]).await;
		draw(&mut editor, &[(-120., 0.), (-160., -100.), (-280., -210.)]).await;
		let original = editor.active_document().metadata().all_layers().next().unwrap();
		assert!(
			editor
				.active_document()
				.network_interface
				.selected_nodes()
				.selected_layers_except_artboards(&editor.active_document().network_interface)
				.any(|l| l == original)
		);
		editor.handle_message(R::Width { value: 34. }).await;
		editor.handle_message(R::Sync).await;
		editor.handle_message(R::Apply).await;
		let node_id = super::super::road_tool::road_node(editor.active_document(), original).unwrap();
		let node = &editor.active_document().network_interface.document_network().nodes[&node_id];
		assert_eq!(node.inputs[1].as_value(), Some(&graph_craft::document::value::TaggedValue::Number(34.)));
		editor.handle_message(R::Mode { index: 2 }).await;
		editor.handle_message(R::Width { value: 14. }).await;
		draw(&mut editor, &[(-220., -230.), (-220., 180.)]).await;
		let layers = editor.active_document().metadata().all_layers().collect::<Vec<_>>();
		assert_eq!(layers.len(), 2);
		assert_eq!(layers[0], original);
		editor.handle_message(NodeGraphMessage::SelectedNodesSet { nodes: vec![original.to_node()] }).await;
		editor.handle_message(R::Mode { index: 1 }).await;
		draw(&mut editor, &[(110., -220.), (185., 50.), (230., 230.)]).await;
		let layers = editor.active_document().metadata().all_layers().collect::<Vec<_>>();
		assert_eq!(layers.len(), 3);
		assert_eq!(layers[1], original);
	}
}
