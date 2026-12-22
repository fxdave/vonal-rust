//! A plugin's part of the window, built while its `search` runs.
//!
//! egui builds a list with closures, `List::with_builder` and
//! `ListUi::row`, but a plugin calls a function for each element. So the
//! frame owns the `Ui`s of the list and its row, and does what the
//! closures do: a row is a horizontal child `Ui`, which is allocated in the
//! list when the next one starts, and the list state is updated at the end.
//! Everything a plugin gives is checked, it can't make vonal panic.

use std::cell::RefCell;

use egui::{
    vec2, Align, Align2, Color32, ColorImage, FontId, Id, Key, Label, Layout, Pos2, Rect,
    RichText, Rounding, Sense, Stroke, TextEdit, TextureHandle, TextureOptions, Ui, Vec2,
};
use wasmtime::component::Resource;

use super::{
    bindings::vonal::plugin::{
        types::{Color, Point},
        ui::{self, Anchor, CanvasInput, Shape, TextInputResponse, TextStyle, Toggle},
    },
    host::HostState,
};
use crate::theme::{
    self,
    list::{self, Emphasis, ListState, RowUi},
};

/// The space on the right of something as wide as the window, like a graph
const RIGHT_PADDING: f32 = 15.0;
const MAX_CANVAS_HEIGHT: f32 = 4000.0;
/// The biggest coordinate a shape can have
const MAX_COORDINATE: f32 = 1.0e6;
const MAX_IMAGE_SIDE: u32 = 8192;
/// The most pixels of images a plugin can have at once, 256 MiB
pub const MAX_IMAGE_PIXELS: usize = 64 << 20;

pub struct Frame {
    /// For the ids of text fields
    plugin: String,
    /// The plugin's part of the window, its rows are under each other
    root: Ui,
    row: Option<Row>,
    /// Only when there's a row for the keyboard
    list: Option<ListFrame>,
    start_unselected: bool,
    keyboard_rows: i32,
    /// The last canvas, `draw` draws on it
    canvas: Option<Rect>,
    /// Something was added
    used: bool,
}

struct Row {
    ui: Ui,
    /// It's focused with the keyboard
    focused: bool,
    keyboard: bool,
    /// The number of its buttons so far
    col: i32,
}

struct ListFrame {
    old: ListState,
    state: ListState,
    actual_row_length: i32,
}

/// What the plugin built
#[derive(Debug)]
pub struct Built {
    pub keyboard_rows: i32,
}

impl Frame {
    pub fn new(ui: &mut Ui, plugin: &str) -> Self {
        let root = ui.child_ui(ui.available_rect_before_wrap(), *ui.layout());
        Self {
            plugin: plugin.to_string(),
            root,
            row: None,
            list: None,
            start_unselected: false,
            keyboard_rows: 0,
            canvas: None,
            used: false,
        }
    }

    /// Puts the plugin's part into `ui`, and moves the focus for the keys
    /// pressed, like `List` does
    pub fn finish(mut self, ui: &mut Ui) -> Built {
        self.end_row();
        if let Some(list) = &mut self.list {
            list.state.update(
                ui.ctx(),
                self.keyboard_rows as usize,
                list.actual_row_length as usize,
            );
            if list.state != list.old {
                ui.ctx().request_repaint();
                list.state.store(ui.ctx());
            }
        }
        if self.used {
            ui.allocate_rect(self.root.min_rect(), Sense::hover());
        }
        Built {
            keyboard_rows: self.keyboard_rows,
        }
    }

    pub fn ctx(&self) -> &egui::Context {
        self.root.ctx()
    }

    pub fn row(&mut self, keyboard: bool) {
        self.end_row();
        let focused = keyboard && {
            let row = self.keyboard_rows;
            self.keyboard_rows += 1;
            self.list().state.row == row
        };
        // like `Ui::horizontal`
        let height = self.root.spacing().interact_size.y;
        let width = self.root.available_width().max(0.0);
        let rect = Rect::from_min_size(self.root.cursor().min, vec2(width, height));
        let ui = self.root.child_ui(rect, Layout::left_to_right(Align::Center));
        self.row = Some(Row {
            ui,
            focused,
            keyboard,
            col: 0,
        });
        self.used = true;
    }

    pub fn end_row(&mut self) {
        let Some(row) = self.row.take() else {
            return;
        };
        self.root.allocate_rect(row.ui.min_rect(), Sense::hover());
        if row.keyboard && row.focused {
            if let Some(list) = &mut self.list {
                list.actual_row_length = row.col;
            }
        }
    }

    pub fn start_unselected(&mut self) {
        self.start_unselected = true;
    }

    fn list(&mut self) -> &mut ListFrame {
        let initial_row = if self.start_unselected { -1 } else { 0 };
        let ctx = self.root.ctx().clone();
        self.list.get_or_insert_with(|| {
            let state = ListState::load_or_create(&ctx, initial_row);
            ListFrame {
                old: state,
                state,
                actual_row_length: 0,
            }
        })
    }

    /// Where an element goes: the row, or under the last row
    fn ui(&mut self) -> &mut Ui {
        self.used = true;
        match &mut self.row {
            Some(row) => &mut row.ui,
            None => &mut self.root,
        }
    }

    /// Under the last row
    fn below(&mut self) -> &mut Ui {
        self.end_row();
        self.used = true;
        &mut self.root
    }

    /// The row for vonal's controls, which count its columns
    fn with_row<R>(&mut self, add: impl FnOnce(&mut RowUi) -> R) -> R {
        let (focused_col, enter_pressed) = self
            .list
            .as_ref()
            .map_or((-1, false), |list| (list.state.col, list.state.activate));
        self.used = true;
        match &mut self.row {
            Some(row) => {
                let mut row_ui = RowUi {
                    ui: &mut row.ui,
                    col: row.col,
                    focused: row.focused,
                    focused_col,
                    enter_pressed,
                };
                let result = add(&mut row_ui);
                row.col = row_ui.col;
                result
            }
            None => add(&mut RowUi {
                ui: &mut self.root,
                col: 0,
                focused: false,
                focused_col: -1,
                enter_pressed: false,
            }),
        }
    }

    pub fn space(&mut self, points: f32) {
        self.below().add_space(clean(points, 0.0, MAX_CANVAS_HEIGHT));
    }

    pub fn separator(&mut self) {
        self.below().separator();
    }

    pub fn section_title(&mut self, text: &str) {
        list::section_title(self.below(), text);
    }

    pub fn label(&mut self, text: &str) {
        self.with_row(|row| row.label(text));
    }

    pub fn styled_label(&mut self, text: &str, style: &TextStyle) {
        let mut text = RichText::new(text).color(match style.color {
            Some(color) => to_color(color),
            None => Color32::from_gray(200),
        });
        if let Some(size) = style.size {
            text = text.size(clean(size, 4.0, 200.0));
        }
        if style.monospace {
            text = text.monospace();
        }
        if style.strong {
            text = text.strong();
        }
        self.ui().add(Label::new(text).wrap(style.wrap));
    }

    pub fn item(&mut self, title: &str, description: &str, emphasis: Emphasis) -> bool {
        self.with_row(|row| {
            let clicked = row.item_action(title, emphasis).activated;
            if !description.is_empty() {
                row.hint(description);
            }
            clicked
        })
    }

    pub fn check_item(&mut self, title: &str, checked: bool, emphasis: Emphasis) -> bool {
        self.with_row(|row| row.check_action(title, checked, emphasis).activated)
    }

    pub fn hint(&mut self, text: &str) {
        self.with_row(|row| row.hint(text));
    }

    /// An icon of the icon theme. Paths aren't shown: a plugin can't read
    /// the user's files, so it can't have them shown either.
    pub fn icon(&mut self, names: Option<&str>) {
        let names = names.map(|names| {
            names
                .split(',')
                .map(str::trim)
                .filter(|name| !name.contains('/') && !name.starts_with('~'))
                .collect::<Vec<_>>()
                .join(",")
        });
        self.with_row(|row| row.icon(names.as_deref()));
    }

    pub fn primary_action(&mut self, text: &str) -> bool {
        self.with_row(|row| row.primary_action(text).activated)
    }

    pub fn secondary_action(&mut self, text: &str) -> bool {
        self.with_row(|row| row.secondary_action(text).activated)
    }

    pub fn accent_action(&mut self, text: &str) -> bool {
        self.with_row(|row| row.accent_action(text).activated)
    }

    pub fn choice(&mut self, text: &str, selected: bool) -> bool {
        self.with_row(|row| row.choice(text, selected).activated)
    }

    pub fn filled_action(&mut self, text: &str) -> bool {
        self.with_row(|row| row.filled_action(text).activated)
    }

    pub fn setting_label(&mut self, text: &str) {
        self.with_row(|row| row.setting_label(text));
    }

    pub fn select(&mut self, options: &[String], selected: u32) -> Option<u32> {
        let options: Vec<(&str, u32)> = options
            .iter()
            .enumerate()
            .map(|(i, option)| (option.as_str(), i as u32))
            .collect();
        let mut value = selected;
        self.with_row(|row| row.select(&mut value, &options))
            .then_some(value)
    }

    pub fn segmented(&mut self, options: &[String], selected: &[bool]) -> Option<u32> {
        let names: Vec<&str> = options.iter().map(String::as_str).collect();
        let selected: Vec<bool> = (0..names.len())
            .map(|i| selected.get(i).copied().unwrap_or(false))
            .collect();
        self.with_row(|row| row.segmented(&names, &selected))
            .map(|i| i as u32)
    }

    pub fn toggles(&mut self, options: &[Toggle]) -> Option<u32> {
        let mut on: Vec<bool> = options.iter().map(|option| option.on).collect();
        self.with_row(|row| {
            let mut toggles: Vec<(&str, &mut bool)> = options
                .iter()
                .map(|option| option.name.as_str())
                .zip(on.iter_mut())
                .collect();
            row.toggles(&mut toggles)
        });
        options
            .iter()
            .zip(&on)
            .position(|(option, on)| option.on != *on)
            .map(|i| i as u32)
    }

    pub fn text_input(&mut self, id: &str, text: String, hint: &str, width: f32) -> TextInputResponse {
        let edit_id = Id::new(("plugin_text_input", self.plugin.as_str(), id));
        let ui = self.ui();
        let width = width_in(ui, width);
        let mut text = text;
        let response = ui.add(
            TextEdit::singleline(&mut text)
                .id(edit_id)
                .hint_text(hint)
                .desired_width(width),
        );
        let focused = response.has_focus();
        if focused {
            theme::keep_focus(ui.ctx(), edit_id);
        }
        TextInputResponse {
            text,
            changed: response.changed(),
            submitted: response.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter)),
            focused,
        }
    }

    pub fn show_image(&mut self, texture: &TextureHandle, width: f32, height: f32) -> bool {
        let ui = self.ui();
        let [pixels_x, pixels_y] = texture.size();
        let natural = vec2(pixels_x.max(1) as f32, pixels_y.max(1) as f32);
        let (width, height) = (clean(width, 0.0, MAX_COORDINATE), clean(height, 0.0, MAX_COORDINATE));
        let mut size = match (width > 0.0, height > 0.0) {
            (true, true) => vec2(width, height),
            (true, false) => vec2(width, width * natural.y / natural.x),
            (false, true) => vec2(height * natural.x / natural.y, height),
            (false, false) => natural,
        };
        // not wider than the window
        let available = (ui.available_width() - RIGHT_PADDING).max(1.0);
        if size.x > available {
            size *= available / size.x;
        }
        ui.add(egui::Image::new(texture.id(), size).sense(Sense::click()))
            .clicked()
    }

    pub fn canvas(&mut self, width: f32, height: f32) -> CanvasInput {
        let ui = self.ui();
        let width = width_in(ui, width);
        let height = clean(height, 1.0, MAX_CANVAS_HEIGHT);
        let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click_and_drag());
        let (scroll, zoom) = if response.hovered() {
            ui.input(|input| (input.scroll_delta, input.zoom_delta()))
        } else {
            (Vec2::ZERO, 1.0)
        };
        self.canvas = Some(rect);
        CanvasInput {
            size: point(rect.size()),
            hover: response.hover_pos().map(|at| point(at - rect.min)),
            clicked: response.clicked(),
            double_clicked: response.double_clicked(),
            secondary_clicked: response.secondary_clicked(),
            drag_started: response.drag_started(),
            dragging: response.dragged(),
            drag_stopped: response.drag_released(),
            drag_delta: point(response.drag_delta()),
            scroll: point(scroll),
            zoom,
        }
    }

    pub fn draw(&mut self, shapes: &[Shape]) -> Result<(), String> {
        let rect = self
            .canvas
            .ok_or("draw needs a canvas: call canvas first, in the same frame")?;
        // cut at the canvas
        let painter = self.root.painter_at(rect);
        let at = |point: &Point| -> Option<Pos2> {
            let valid = |v: f32| v.is_finite() && v.abs() <= MAX_COORDINATE;
            (valid(point.x) && valid(point.y)).then(|| rect.min + vec2(point.x, point.y))
        };
        for shape in shapes {
            match shape {
                Shape::Line(line) => {
                    if let (Some(from), Some(to)) = (at(&line.from), at(&line.to)) {
                        painter.line_segment([from, to], to_stroke(&line.stroke));
                    }
                }
                Shape::Path(path) => {
                    let points: Option<Vec<Pos2>> = path.points.iter().map(at).collect();
                    let Some(points) = points.filter(|points| points.len() >= 2) else {
                        continue;
                    };
                    let stroke = to_stroke(&path.stroke);
                    painter.add(if path.closed {
                        egui::Shape::closed_line(points, stroke)
                    } else {
                        egui::Shape::line(points, stroke)
                    });
                }
                Shape::Rect(shape) => {
                    if let (Some(min), Some(max)) = (at(&shape.min), at(&shape.max)) {
                        painter.rect(
                            Rect::from_two_pos(min, max),
                            Rounding::same(clean(shape.rounding, 0.0, MAX_COORDINATE)),
                            shape.fill.map_or(Color32::TRANSPARENT, to_color),
                            shape.stroke.as_ref().map_or(Stroke::NONE, to_stroke),
                        );
                    }
                }
                Shape::Circle(circle) => {
                    if let Some(center) = at(&circle.center) {
                        painter.circle(
                            center,
                            clean(circle.radius, 0.0, MAX_COORDINATE),
                            circle.fill.map_or(Color32::TRANSPARENT, to_color),
                            circle.stroke.as_ref().map_or(Stroke::NONE, to_stroke),
                        );
                    }
                }
                Shape::Text(text) => {
                    if let Some(position) = at(&text.position) {
                        let size = clean(text.size, 4.0, 200.0);
                        let font = if text.monospace {
                            FontId::monospace(size)
                        } else {
                            FontId::proportional(size)
                        };
                        painter.text(position, to_align(text.anchor), &text.text, font, to_color(text.color));
                    }
                }
            }
        }
        Ok(())
    }
}

/// A picture of a plugin, its texture is made when it's shown first
pub struct Image {
    pixels: Option<ColorImage>,
    size: [usize; 2],
    texture: Option<TextureHandle>,
}

impl Image {
    pub fn from_rgba(width: u32, height: u32, pixels: &[u8]) -> Result<Self, String> {
        check_size(width, height)?;
        let expected = width as usize * height as usize * 4;
        if pixels.len() != expected {
            return Err(format!(
                "a {width}×{height} image has {expected} bytes, not {}",
                pixels.len()
            ));
        }
        let size = [width as usize, height as usize];
        Ok(Self {
            pixels: Some(ColorImage::from_rgba_unmultiplied(size, pixels)),
            size,
            texture: None,
        })
    }

    pub fn from_png(png: &[u8]) -> Result<Self, String> {
        let error = |error: png::DecodingError| format!("not a PNG image: {error}");
        let mut decoder = png::Decoder::new(std::io::Cursor::new(png));
        decoder.set_transformations(png::Transformations::normalize_to_color8());
        let mut reader = decoder.read_info().map_err(error)?;
        let (width, height) = (reader.info().width, reader.info().height);
        check_size(width, height)?;
        let mut buffer = vec![0; reader.output_buffer_size()];
        let info = reader.next_frame(&mut buffer).map_err(error)?;
        let data = &buffer[..info.buffer_size()];
        let rgba: Vec<u8> = match info.color_type {
            png::ColorType::Rgba => data.to_vec(),
            png::ColorType::Rgb => data
                .chunks_exact(3)
                .flat_map(|p| [p[0], p[1], p[2], 255])
                .collect(),
            png::ColorType::GrayscaleAlpha => data
                .chunks_exact(2)
                .flat_map(|p| [p[0], p[0], p[0], p[1]])
                .collect(),
            png::ColorType::Grayscale => data.iter().flat_map(|&g| [g, g, g, 255]).collect(),
            png::ColorType::Indexed => return Err("an indexed PNG which couldn't be expanded".into()),
        };
        Self::from_rgba(info.width, info.height, &rgba)
    }

    pub fn size(&self) -> [usize; 2] {
        self.size
    }

    pub fn pixel_count(&self) -> usize {
        self.size[0] * self.size[1]
    }

    /// Made in the first frame it's shown
    pub fn texture(&mut self, ctx: &egui::Context) -> &TextureHandle {
        let pixels = self.pixels.take();
        let size = self.size;
        self.texture.get_or_insert_with(|| {
            let pixels = pixels.unwrap_or_else(|| ColorImage::new(size, Color32::TRANSPARENT));
            ctx.load_texture("plugin image", pixels, TextureOptions::LINEAR)
        })
    }
}

fn check_size(width: u32, height: u32) -> Result<(), String> {
    if width == 0 || height == 0 || width > MAX_IMAGE_SIDE || height > MAX_IMAGE_SIDE {
        return Err(format!(
            "an image can be 1 to {MAX_IMAGE_SIDE} pixels wide and high, not {width}×{height}"
        ));
    }
    Ok(())
}

/// A width of `ui`, 0 fills it
fn width_in(ui: &Ui, width: f32) -> f32 {
    let available = (ui.available_width() - RIGHT_PADDING).max(1.0);
    if width.is_finite() && width > 0.0 {
        width.min(available)
    } else {
        available
    }
}

/// A number which egui can work with
fn clean(value: f32, min: f32, max: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        min
    }
}

fn point(vec: Vec2) -> Point {
    Point { x: vec.x, y: vec.y }
}

fn to_color(color: Color) -> Color32 {
    Color32::from_rgba_unmultiplied(color.r, color.g, color.b, color.a)
}

fn to_stroke(stroke: &ui::Stroke) -> Stroke {
    Stroke::new(clean(stroke.width, 0.0, 100.0), to_color(stroke.color))
}

fn to_emphasis(emphasis: ui::Emphasis) -> Emphasis {
    match emphasis {
        ui::Emphasis::Normal => Emphasis::Normal,
        ui::Emphasis::Active => Emphasis::Active,
        ui::Emphasis::Urgent => Emphasis::Urgent,
    }
}

fn to_align(anchor: Anchor) -> Align2 {
    match anchor {
        Anchor::TopLeft => Align2::LEFT_TOP,
        Anchor::Top => Align2::CENTER_TOP,
        Anchor::TopRight => Align2::RIGHT_TOP,
        Anchor::Left => Align2::LEFT_CENTER,
        Anchor::Center => Align2::CENTER_CENTER,
        Anchor::Right => Align2::RIGHT_CENTER,
        Anchor::BottomLeft => Align2::LEFT_BOTTOM,
        Anchor::Bottom => Align2::CENTER_BOTTOM,
        Anchor::BottomRight => Align2::RIGHT_BOTTOM,
    }
}

thread_local! {
    /// The frame which is built while a plugin's `search` runs. It isn't in
    /// the store, which has to be `Send`, as egui's `Ui` isn't: plugins are
    /// only called from the event loop, see `engine::Runtime::watch`.
    static FRAME: RefCell<Option<Frame>> = const { RefCell::new(None) };
}

/// The plugin's `ui` calls build `frame` until `end`
pub fn begin(frame: Frame) {
    FRAME.with(|current| *current.borrow_mut() = Some(frame));
}

pub fn end() -> Option<Frame> {
    FRAME.with(|current| current.borrow_mut().take())
}

fn with_frame<R>(build: impl FnOnce(&mut Frame) -> R) -> wasmtime::Result<R> {
    FRAME.with(|current| match current.borrow_mut().as_mut() {
        Some(frame) => Ok(build(frame)),
        None => Err(wasmtime::format_err!("the ui can only be built in search")),
    })
}

impl ui::Host for HostState {
    fn row(&mut self) -> wasmtime::Result<()> {
        with_frame(|frame| frame.row(true))
    }

    fn passive_row(&mut self) -> wasmtime::Result<()> {
        with_frame(|frame| frame.row(false))
    }

    fn end_row(&mut self) -> wasmtime::Result<()> {
        with_frame(|frame| frame.end_row())
    }

    fn start_unselected(&mut self) -> wasmtime::Result<()> {
        with_frame(|frame| frame.start_unselected())
    }

    fn space(&mut self, points: f32) -> wasmtime::Result<()> {
        with_frame(|frame| frame.space(points))
    }

    fn separator(&mut self) -> wasmtime::Result<()> {
        with_frame(|frame| frame.separator())
    }

    fn section_title(&mut self, text: String) -> wasmtime::Result<()> {
        with_frame(|frame| frame.section_title(&text))
    }

    fn label(&mut self, text: String) -> wasmtime::Result<()> {
        with_frame(|frame| frame.label(&text))
    }

    fn styled_label(&mut self, text: String, style: TextStyle) -> wasmtime::Result<()> {
        with_frame(|frame| frame.styled_label(&text, &style))
    }

    fn item(&mut self, title: String, description: String, emphasis: ui::Emphasis) -> wasmtime::Result<bool> {
        with_frame(|frame| frame.item(&title, &description, to_emphasis(emphasis)))
    }

    fn check_item(&mut self, title: String, checked: bool, emphasis: ui::Emphasis) -> wasmtime::Result<bool> {
        with_frame(|frame| frame.check_item(&title, checked, to_emphasis(emphasis)))
    }

    fn hint(&mut self, text: String) -> wasmtime::Result<()> {
        with_frame(|frame| frame.hint(&text))
    }

    fn icon(&mut self, names: Option<String>) -> wasmtime::Result<()> {
        with_frame(|frame| frame.icon(names.as_deref()))
    }

    fn primary_action(&mut self, text: String) -> wasmtime::Result<bool> {
        with_frame(|frame| frame.primary_action(&text))
    }

    fn secondary_action(&mut self, text: String) -> wasmtime::Result<bool> {
        with_frame(|frame| frame.secondary_action(&text))
    }

    fn accent_action(&mut self, text: String) -> wasmtime::Result<bool> {
        with_frame(|frame| frame.accent_action(&text))
    }

    fn choice(&mut self, text: String, selected: bool) -> wasmtime::Result<bool> {
        with_frame(|frame| frame.choice(&text, selected))
    }

    fn filled_action(&mut self, text: String) -> wasmtime::Result<bool> {
        with_frame(|frame| frame.filled_action(&text))
    }

    fn setting_label(&mut self, text: String) -> wasmtime::Result<()> {
        with_frame(|frame| frame.setting_label(&text))
    }

    fn select(&mut self, options: Vec<String>, selected: u32) -> wasmtime::Result<Option<u32>> {
        with_frame(|frame| frame.select(&options, selected))
    }

    fn segmented(&mut self, options: Vec<String>, selected: Vec<bool>) -> wasmtime::Result<Option<u32>> {
        with_frame(|frame| frame.segmented(&options, &selected))
    }

    fn toggles(&mut self, options: Vec<Toggle>) -> wasmtime::Result<Option<u32>> {
        with_frame(|frame| frame.toggles(&options))
    }

    fn text_input(
        &mut self,
        id: String,
        text: String,
        hint: String,
        width: f32,
    ) -> wasmtime::Result<TextInputResponse> {
        with_frame(|frame| frame.text_input(&id, text, &hint, width))
    }

    fn show_image(&mut self, image: Resource<Image>, width: f32, height: f32) -> wasmtime::Result<bool> {
        let ctx = with_frame(|frame| frame.ctx().clone())?;
        let texture = self.table.get_mut(&image)?.texture(&ctx).clone();
        with_frame(|frame| frame.show_image(&texture, width, height))
    }

    fn canvas(&mut self, width: f32, height: f32) -> wasmtime::Result<CanvasInput> {
        with_frame(|frame| frame.canvas(width, height))
    }

    fn draw(&mut self, shapes: Vec<Shape>) -> wasmtime::Result<()> {
        with_frame(|frame| frame.draw(&shapes))?.map_err(|error| wasmtime::format_err!("{error}"))
    }
}

impl HostState {
    fn add_image(&mut self, image: Result<Image, String>) -> wasmtime::Result<Result<Resource<Image>, String>> {
        let image = match image {
            Ok(image) => image,
            Err(error) => return Ok(Err(error)),
        };
        if self.image_pixels + image.pixel_count() > MAX_IMAGE_PIXELS {
            return Ok(Err(format!(
                "the plugin's images would have more than {MAX_IMAGE_PIXELS} pixels, drop the ones which aren't needed"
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::plugin_host::bindings::vonal::plugin::ui::{CircleShape, PathShape, TextShape};

    fn color() -> Color {
        Color { r: 1, g: 2, b: 3, a: 255 }
    }

    /// Builds a frame in a test UI, with Enter pressed when `enter`
    fn build(enter: bool, mut build: impl FnMut(&mut Frame)) -> Built {
        let mut built = None;
        egui::__run_test_ui(|ui| {
            if enter {
                // the list reads its state from the context
                let mut state = ListState::new(1);
                state.activate = true;
                state.store(ui.ctx());
            }
            let mut frame = Frame::new(ui, "test");
            build(&mut frame);
            built = Some(frame.finish(ui));
        });
        built.unwrap()
    }

    #[test]
    fn rows_are_counted_for_the_keyboard() {
        let built = build(false, |frame| {
            frame.section_title("Results");
            for i in 0..3 {
                frame.row(true);
                frame.icon(Some("folder"));
                frame.item(&format!("{i}"), "description", Emphasis::Normal);
            }
            frame.row(false);
            frame.label("not for the keyboard");
        });
        assert_eq!(built.keyboard_rows, 3);
    }

    #[test]
    fn enter_clicks_the_focused_button() {
        let mut clicked = vec![];
        build(true, |frame| {
            for i in 0..3 {
                frame.row(true);
                if frame.primary_action(&format!("{i}")) {
                    clicked.push(i);
                }
            }
        });
        // row 1, column 0 is focused
        assert_eq!(clicked, vec![1]);
    }

    #[test]
    fn controls_give_what_changed() {
        build(true, |frame| {
            frame.row(true);
            frame.row(true);
            // the focused column is 0: the first option
            assert_eq!(frame.select(&["a".into(), "b".into()], 1), Some(0));
        });
        build(true, |frame| {
            frame.row(true);
            frame.row(true);
            let toggles = [
                Toggle { name: "x".into(), on: false },
                Toggle { name: "y".into(), on: true },
            ];
            assert_eq!(frame.toggles(&toggles), Some(0));
        });
        build(true, |frame| {
            frame.row(true);
            frame.row(true);
            // more options than selections is fine
            assert_eq!(frame.segmented(&["a".into(), "b".into()], &[]), Some(0));
        });
    }

    #[test]
    fn a_passive_row_is_not_clicked_by_enter() {
        build(true, |frame| {
            frame.row(true);
            frame.row(false);
            assert!(!frame.primary_action("passive"));
        });
    }

    #[test]
    fn draws_on_a_canvas_only() {
        build(false, |frame| {
            assert!(frame.draw(&[]).is_err());
            let input = frame.canvas(100.0, 50.0);
            assert_eq!(input.size.y, 50.0);
            assert!(input.size.x <= 100.0);
            assert_eq!(input.zoom, 1.0);
            let stroke = ui::Stroke { width: 2.0, color: color() };
            let bad = Point { x: f32::NAN, y: f32::INFINITY };
            let shapes = [
                Shape::Path(PathShape {
                    points: vec![Point { x: 0.0, y: 0.0 }, Point { x: 10.0, y: 10.0 }, bad],
                    stroke,
                    closed: false,
                }),
                Shape::Circle(CircleShape {
                    center: Point { x: 5.0, y: 5.0 },
                    radius: f32::NAN,
                    fill: Some(color()),
                    stroke: None,
                }),
                Shape::Text(TextShape {
                    position: Point { x: 1.0, y: 1.0 },
                    anchor: Anchor::Center,
                    text: "hi".into(),
                    size: -3.0,
                    color: color(),
                    monospace: true,
                }),
            ];
            // bad numbers are skipped or clamped, they don't panic
            assert!(frame.draw(&shapes).is_ok());
        });
    }

    #[test]
    fn bad_sizes_are_clamped() {
        build(false, |frame| {
            let input = frame.canvas(f32::NAN, f32::INFINITY);
            assert!(input.size.x >= 1.0 && input.size.y >= 1.0);
            frame.space(f32::NAN);
            frame.styled_label(
                "x",
                &TextStyle {
                    size: Some(f32::NEG_INFINITY),
                    color: None,
                    monospace: false,
                    strong: true,
                    wrap: true,
                },
            );
        });
    }

    #[test]
    fn images_from_rgba_and_png() {
        assert!(Image::from_rgba(2, 1, &[0; 8]).is_ok());
        assert!(Image::from_rgba(2, 1, &[0; 7]).is_err());
        assert!(Image::from_rgba(0, 1, &[]).is_err());
        assert!(Image::from_rgba(MAX_IMAGE_SIDE + 1, 1, &[]).is_err());

        let mut png = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut png, 2, 1);
            encoder.set_color(png::ColorType::Rgb);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            writer.write_image_data(&[255, 0, 0, 0, 255, 0]).unwrap();
        }
        let image = Image::from_png(&png).unwrap();
        assert_eq!(image.size(), [2, 1]);
        assert_eq!(
            image.pixels.as_ref().unwrap().pixels[1],
            Color32::from_rgb(0, 255, 0)
        );
        assert!(Image::from_png(b"not a png").is_err());
    }
}
