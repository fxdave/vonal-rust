use std::cell::RefCell;

use wasmtime::component::Resource;

use super::{
    bindings::vonal::plugin::ui::{self, CanvasInput, Shape, TextInputResponse, TextStyle, Toggle},
    host::HostState,
};
use convert::to_emphasis;

mod convert;
mod frame;
mod image;
mod shapes;
#[cfg(test)]
mod tests;

pub use frame::{Built, Frame};
pub use image::Image;

/// 256 MiB
const MAX_IMAGE_PIXELS_OF_PLUGIN: usize = 64 << 20;

thread_local! {
    /// It can't be in the store, which has to be `Send`, as egui's `Ui` isn't.
    /// Plugins are only called from the event loop, see `Runtime::watch`.
    static CURRENT_FRAME: RefCell<Option<Frame>> = const { RefCell::new(None) };
}

pub fn begin_frame(frame: Frame) {
    CURRENT_FRAME.with(|current| *current.borrow_mut() = Some(frame));
}

pub fn end_frame() -> Option<Frame> {
    CURRENT_FRAME.with(|current| current.borrow_mut().take())
}

fn with_current_frame<R>(build: impl FnOnce(&mut Frame) -> R) -> wasmtime::Result<R> {
    CURRENT_FRAME.with(|current| match current.borrow_mut().as_mut() {
        Some(frame) => Ok(build(frame)),
        None => Err(wasmtime::format_err!("the ui can only be built in search")),
    })
}

impl ui::Host for HostState {
    fn row(&mut self) -> wasmtime::Result<()> {
        with_current_frame(|frame| frame.start_row(true))
    }

    fn passive_row(&mut self) -> wasmtime::Result<()> {
        with_current_frame(|frame| frame.start_row(false))
    }

    fn end_row(&mut self) -> wasmtime::Result<()> {
        with_current_frame(|frame| frame.end_row())
    }

    fn start_unselected(&mut self) -> wasmtime::Result<()> {
        with_current_frame(|frame| frame.start_unselected())
    }

    fn space(&mut self, points: f32) -> wasmtime::Result<()> {
        with_current_frame(|frame| frame.space(points))
    }

    fn separator(&mut self) -> wasmtime::Result<()> {
        with_current_frame(|frame| frame.separator())
    }

    fn section_title(&mut self, text: String) -> wasmtime::Result<()> {
        with_current_frame(|frame| frame.section_title(&text))
    }

    fn label(&mut self, text: String) -> wasmtime::Result<()> {
        with_current_frame(|frame| frame.label(&text))
    }

    fn styled_label(&mut self, text: String, style: TextStyle) -> wasmtime::Result<()> {
        with_current_frame(|frame| frame.styled_label(&text, &style))
    }

    fn item(&mut self, title: String, description: String, emphasis: ui::Emphasis) -> wasmtime::Result<bool> {
        with_current_frame(|frame| frame.item(&title, &description, to_emphasis(emphasis)))
    }

    fn check_item(&mut self, title: String, checked: bool, emphasis: ui::Emphasis) -> wasmtime::Result<bool> {
        with_current_frame(|frame| frame.check_item(&title, checked, to_emphasis(emphasis)))
    }

    fn hint(&mut self, text: String) -> wasmtime::Result<()> {
        with_current_frame(|frame| frame.hint(&text))
    }

    fn icon(&mut self, names: Option<String>) -> wasmtime::Result<()> {
        with_current_frame(|frame| frame.icon(names.as_deref()))
    }

    fn primary_action(&mut self, text: String) -> wasmtime::Result<bool> {
        with_current_frame(|frame| frame.primary_action(&text))
    }

    fn secondary_action(&mut self, text: String) -> wasmtime::Result<bool> {
        with_current_frame(|frame| frame.secondary_action(&text))
    }

    fn accent_action(&mut self, text: String) -> wasmtime::Result<bool> {
        with_current_frame(|frame| frame.accent_action(&text))
    }

    fn choice(&mut self, text: String, selected: bool) -> wasmtime::Result<bool> {
        with_current_frame(|frame| frame.choice(&text, selected))
    }

    fn filled_action(&mut self, text: String) -> wasmtime::Result<bool> {
        with_current_frame(|frame| frame.filled_action(&text))
    }

    fn setting_label(&mut self, text: String) -> wasmtime::Result<()> {
        with_current_frame(|frame| frame.setting_label(&text))
    }

    fn select(&mut self, options: Vec<String>, selected: u32) -> wasmtime::Result<Option<u32>> {
        with_current_frame(|frame| frame.select(&options, selected))
    }

    fn segmented(&mut self, options: Vec<String>, selected: Vec<bool>) -> wasmtime::Result<Option<u32>> {
        with_current_frame(|frame| frame.segmented(&options, &selected))
    }

    fn toggles(&mut self, options: Vec<Toggle>) -> wasmtime::Result<Option<u32>> {
        with_current_frame(|frame| frame.toggles(&options))
    }

    fn text_input(
        &mut self,
        id: String,
        text: String,
        hint: String,
        width: f32,
    ) -> wasmtime::Result<TextInputResponse> {
        with_current_frame(|frame| frame.text_input(&id, text, &hint, width))
    }

    fn show_image(&mut self, image: Resource<Image>, width: f32, height: f32) -> wasmtime::Result<bool> {
        let ctx = with_current_frame(|frame| frame.ctx().clone())?;
        let texture = self.table.get_mut(&image)?.get_or_load_texture(&ctx).clone();
        with_current_frame(|frame| frame.show_image(&texture, width, height))
    }

    fn canvas(&mut self, width: f32, height: f32) -> wasmtime::Result<CanvasInput> {
        with_current_frame(|frame| frame.canvas(width, height))
    }

    fn draw(&mut self, shapes: Vec<Shape>) -> wasmtime::Result<()> {
        with_current_frame(|frame| frame.draw(&shapes))?.map_err(|error| wasmtime::format_err!("{error}"))
    }
}

impl HostState {
    fn add_image(&mut self, image: Result<Image, String>) -> wasmtime::Result<Result<Resource<Image>, String>> {
        let image = match image {
            Ok(image) => image,
            Err(error) => return Ok(Err(error)),
        };
        if self.image_pixels + image.pixel_count() > MAX_IMAGE_PIXELS_OF_PLUGIN {
            return Ok(Err(format!(
                "the plugin's images would have more than {MAX_IMAGE_PIXELS_OF_PLUGIN} pixels, drop the ones which aren't needed"
            )));
        }
        self.image_pixels += image.pixel_count();
        Ok(Ok(self.table.push(image)?))
    }
}

impl ui::HostImage for HostState {
    fn from_png(&mut self, png: Vec<u8>) -> wasmtime::Result<Result<Resource<Image>, String>> {
        self.add_image(Image::from_png(&png))
    }

    fn from_rgba(
        &mut self,
        width: u32,
        height: u32,
        pixels: Vec<u8>,
    ) -> wasmtime::Result<Result<Resource<Image>, String>> {
        self.add_image(Image::from_rgba(width, height, &pixels))
    }

    fn size(&mut self, image: Resource<Image>) -> wasmtime::Result<(u32, u32)> {
        let [width, height] = self.table.get(&image)?.size();
        Ok((width as u32, height as u32))
    }

    fn drop(&mut self, image: Resource<Image>) -> wasmtime::Result<()> {
        let image = self.table.delete(image)?;
        self.image_pixels = self.image_pixels.saturating_sub(image.pixel_count());
        Ok(())
    }
}
