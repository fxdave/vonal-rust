use egui::Color32;

use super::{image::MAX_IMAGE_SIDE, *};
use crate::{
    plugins::plugin_host::bindings::vonal::plugin::{
        types::{Color, Point},
        ui::{Anchor, CircleShape, PathShape, TextShape},
    },
    theme::list::{Emphasis, ListState},
};

fn color() -> Color {
    Color { r: 1, g: 2, b: 3, a: 255 }
}

fn build(is_enter_pressed: bool, mut build: impl FnMut(&mut Frame)) -> Built {
    let mut built = None;
    egui::__run_test_ui(|ui| {
        if is_enter_pressed {
            let focused_row = 1;
            let mut state = ListState::new(focused_row);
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
            frame.start_row(true);
            frame.icon(Some("folder"));
            frame.item(&format!("{i}"), "description", Emphasis::Normal);
        }
        frame.start_row(false);
        frame.label("not for the keyboard");
    });
    assert_eq!(built.keyboard_rows, 3);
}

#[test]
fn enter_clicks_the_focused_button() {
    let mut clicked = vec![];
    build(true, |frame| {
        for i in 0..3 {
            frame.start_row(true);
            if frame.primary_action(&format!("{i}")) {
                clicked.push(i);
            }
        }
    });
    assert_eq!(clicked, vec![1]);
}

#[test]
fn controls_give_what_changed() {
    build(true, |frame| {
        frame.start_row(true);
        frame.start_row(true);
        assert_eq!(frame.select(&["a".into(), "b".into()], 1), Some(0));
    });
    build(true, |frame| {
        frame.start_row(true);
        frame.start_row(true);
        let toggles = [
            Toggle { name: "x".into(), on: false },
            Toggle { name: "y".into(), on: true },
        ];
        assert_eq!(frame.toggles(&toggles), Some(0));
    });
    build(true, |frame| {
        frame.start_row(true);
        frame.start_row(true);
        let too_few_selections = [];
        assert_eq!(frame.segmented(&["a".into(), "b".into()], &too_few_selections), Some(0));
    });
}

#[test]
fn a_passive_row_is_not_clicked_by_enter() {
    build(true, |frame| {
        frame.start_row(true);
        frame.start_row(false);
        assert!(!frame.primary_action("passive"));
    });
}

#[test]
fn draws_only_on_a_canvas_and_ignores_bad_numbers() {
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
