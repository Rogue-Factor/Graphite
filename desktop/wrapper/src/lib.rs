use graph_craft::application_io::PlatformApplicationIo;
use graph_craft::application_io::resource::ResourceStorage;
use graphite_editor::application::{Editor, Environment, Host, Platform};
use graphite_editor::builder::{Builder, EditorBuilder, RuntimeBuilder};
use graphite_editor::node_graph_executor::NodeRuntime;

use message_dispatcher::DesktopWrapperMessageDispatcher;
use messages::{DesktopFrontendMessage, DesktopWrapperMessage};
use std::sync::Arc;

pub use graph_craft::application_io::resource::MmapResourceStorage;
pub use graphite_editor::consts::{DOUBLE_CLICK_MILLISECONDS, FILE_EXTENSION};
pub use graphite_editor::document_store::{DocumentStore, FolderStore};
pub use graphite_editor::task::{Spawn, Task};
pub use wgpu_executor::Texture;
pub use wgpu_executor::WgpuBackends;
pub use wgpu_executor::WgpuContext;
pub use wgpu_executor::WgpuContextBuilder;
pub use wgpu_executor::WgpuCurrentSurfaceTexture;
pub use wgpu_executor::WgpuExecutor;
pub use wgpu_executor::WgpuFeatures;
pub use wgpu_executor::WgpuInstance;
pub use wgpu_executor::WgpuSurface;

mod handle_desktop_wrapper_message;
mod intercept_editor_message;
mod intercept_frontend_message;
mod message_dispatcher;
pub mod messages;
pub(crate) mod utils;

pub struct DesktopWrapper {
	editor: Editor,
}

impl DesktopWrapper {
	pub fn new(
		random_seed: u64,
		resource_storage: Arc<dyn ResourceStorage>,
		document_store: Arc<dyn DocumentStore>,
		wgpu_executor: WgpuExecutor,
		spawner: impl Spawn + Send + Sync + 'static,
		editor_wake: impl Fn() + Send + Sync + 'static,
		runtime_wake: impl Fn() + Send + Sync + 'static,
	) -> (Self, NodeRuntime) {
		#[cfg(target_os = "windows")]
		let host = Host::Windows;
		#[cfg(target_os = "macos")]
		let host = Host::Mac;
		#[cfg(target_os = "linux")]
		let host = Host::Linux;
		let url = std::env::var("GRAPHITE_URL").map_or("https://editor.graphite.art/", |url| url.leak());
		let env = Environment {
			platform: Platform::Desktop,
			host,
			url,
		};
		let application_io = PlatformApplicationIo::new_with_executor(wgpu_executor);

		let (editor, runtime) = Builder::new()
			.with_editor(
				EditorBuilder::new()
					.with_wake(editor_wake)
					.with_environment(env)
					.with_resource_storage(resource_storage)
					.with_document_store(document_store),
			)
			.with_runtime(RuntimeBuilder::new().with_wake(runtime_wake).with_application_io(application_io))
			.with_spawner(spawner)
			.with_random_seed(random_seed)
			.build();

		(Self { editor }, runtime)
	}

	pub fn freehand_active(&self) -> bool {
		self.editor.dispatcher.freehand_active()
	}

	pub fn road_active(&self) -> bool {
		self.editor.dispatcher.road_active()
	}

	/// Take only a pending overlay draw. Other UI refreshes still use the browser clock.
	pub fn take_pending_overlay(&mut self) -> bool {
		use graphite_editor::messages::prelude::OverlaysMessage;
		let draw: messages::EditorMessage = OverlaysMessage::Draw.into();
		let pending = &mut self.editor.dispatcher.frontend_update_messages;
		let Some(index) = pending.iter().position(|message| *message == draw) else { return false };
		pending.remove(index);
		true
	}

	pub fn flush_hover_overlay(&mut self, held: bool) -> Vec<DesktopFrontendMessage> {
		if !self.take_pending_overlay() && !held {
			return Vec::new();
		}
		let draw = graphite_editor::messages::prelude::OverlaysMessage::Draw.into();
		DesktopWrapperMessageDispatcher::new(&mut self.editor).execute_overlay(draw)
	}

	pub fn dispatch(&mut self, message: DesktopWrapperMessage) -> Vec<DesktopFrontendMessage> {
		let mut executor = DesktopWrapperMessageDispatcher::new(&mut self.editor);
		executor.queue_desktop_wrapper_message(message);
		executor.execute()
	}
}
