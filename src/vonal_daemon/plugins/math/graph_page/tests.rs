use egui::{pos2, vec2, Context, Event, PointerButton, Pos2, RawInput, Rect, Vec2};

use super::*;
use crate::plugins::math::{equation::Equation, image::Shape, samples::Graph};

struct TestWindow {
    ctx: Context,
    size: Vec2,
    config: GraphConfig,
}

impl TestWindow {
    fn new(size: Vec2) -> Self {
        Self {
            ctx: Context::default(),
            size,
            config: GraphConfig {
                height: 300.0,
                ..Default::default()
            },
        }
    }

    fn show_frame(&self, page: &mut GraphPage, events: Vec<Event>) -> Option<SamplingRequest> {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            events,
            ..Default::default()
        };
        let mut request = None;
        let _ = self.ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                request = page.show(ui, &self.config, &mut ImageSettings::default());
            });
        });
        request
    }
}

fn graph_page(equation: &str, line: Vec<[f64; 2]>, area: Area) -> GraphPage {
    GraphPage::new(GraphResult {
        equation: Equation::parse(equation).unwrap(),
        graphs: vec![Graph {
            lines: vec![line],
            ..Default::default()
        }],
        sampled_area: area,
        home_area: area,
        error: None,
        purpose: SamplingPurpose::NewEquation,
        formulas: None,
    })
}

fn open_image_mode(page: &mut GraphPage) {
    page.image_mode = Some(ImageMode::new(
        page.result.graphs.clone(),
        page.result.sampled_area,
        page.result.sampled_area,
        1000.0 / 300.0,
        String::new(),
        ImageSettings::default(),
    ));
}

fn image_mode(page: &GraphPage) -> &ImageMode {
    page.image_mode.as_ref().unwrap()
}

fn primary_button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    }
}

#[test]
fn circles_are_round_next_to_functions() {
    use EquationKind::*;
    assert!(needs_round_circles(&[Implicit]));
    assert!(needs_round_circles(&[YOfX, YOfX, Implicit]));
    assert!(!needs_round_circles(&[YOfX]));
    assert!(!needs_round_circles(&[YOfX, XOfY]));
}

fn zoom_and_scroll_many_times(equation: &str, zoom: f32) {
    let window = TestWindow::new(vec2(800.0, 600.0));
    let area = Area { x: [-10.0, 10.0], y: [-10.0, 10.0] };
    let mut page = graph_page(equation, vec![[0.1, -2.3], [1.0, 0.0], [10.0, 2.3]], area);
    for _ in 0..1500 {
        let events = vec![
            Event::PointerMoved(pos2(400.0, 150.0)),
            Event::Zoom(zoom),
            Event::Scroll(vec2(7.0, 10.0)),
        ];
        window.show_frame(&mut page, events);
    }
}

#[test]
fn zooming_out_far_doesnt_crash() {
    zoom_and_scroll_many_times("y == log(x)", 0.5);
    zoom_and_scroll_many_times("x**2 + y**2 == 25", 0.5);
}

#[test]
fn zooming_in_far_doesnt_crash() {
    zoom_and_scroll_many_times("y == log(x)", 2.0);
    zoom_and_scroll_many_times("x**2 + y**2 == 25", 2.0);
}

#[test]
fn view_can_be_reset_after_moving() {
    let window = TestWindow::new(vec2(800.0, 600.0));
    let area = Area { x: [-10.0, 10.0], y: [-10.0, 10.0] };
    let mut page = graph_page("y == x", vec![[-10.0, -10.0], [10.0, 10.0]], area);
    let pointer_on_plot = || Event::PointerMoved(pos2(400.0, 320.0));
    for _ in 0..3 {
        window.show_frame(&mut page, vec![pointer_on_plot()]);
    }
    assert!(!page.is_view_moved);

    window.show_frame(&mut page, vec![pointer_on_plot(), Event::Zoom(2.0)]);
    window.show_frame(&mut page, vec![pointer_on_plot()]);
    assert!(page.is_view_moved);

    page.should_reset_plot = true;
    window.show_frame(&mut page, vec![pointer_on_plot()]);
    window.show_frame(&mut page, vec![pointer_on_plot()]);
    assert!(!page.is_view_moved);
}

#[test]
fn dragging_the_preview_moves_the_image_and_samples_again() {
    let window = TestWindow::new(vec2(1200.0, 600.0));
    let area = Area { x: [-10.0, 10.0], y: [-2.0, 2.0] };
    let mut page = graph_page("y == sin(x)", vec![[-10.0, -1.0], [10.0, 1.0]], area);
    open_image_mode(&mut page);

    let start = pos2(200.0, 150.0);
    assert!(window.show_frame(&mut page, vec![Event::PointerMoved(start)]).is_none());
    assert!(image_mode(&page).preview_rect.contains(start));
    let camera_before = image_mode(&page).camera();
    window.show_frame(&mut page, vec![primary_button(start, true)]);
    for x in [190.0, 150.0, 100.0, 50.0] {
        window.show_frame(&mut page, vec![Event::PointerMoved(pos2(x, 150.0))]);
    }
    let camera_after = image_mode(&page).camera();
    assert!(camera_after.center[0] > camera_before.center[0] + 1.0);
    assert_eq!(camera_after.units_per_point, camera_before.units_per_point);

    let request = window
        .show_frame(&mut page, vec![primary_button(pos2(50.0, 150.0), false)])
        .or_else(|| window.show_frame(&mut page, vec![]))
        .expect("the moved image needs new samples");
    assert!(request.area.x[1] > 11.0);
}

#[test]
fn dragging_the_corner_gives_a_custom_shape() {
    let window = TestWindow::new(vec2(1200.0, 600.0));
    let area = Area { x: [-3.0, 3.0], y: [-3.0, 3.0] };
    let mut page = graph_page("x**2 + y**2 == 4", vec![], area);
    open_image_mode(&mut page);
    window.show_frame(&mut page, vec![]);
    let rect_before = image_mode(&page).preview_rect;
    let area_before = image_mode(&page).visible_area();

    let corner = rect_before.max;
    let to = pos2(rect_before.min.x + rect_before.height() - 20.0, corner.y - 20.0);
    window.show_frame(&mut page, vec![Event::PointerMoved(corner)]);
    window.show_frame(&mut page, vec![primary_button(corner, true)]);
    for t in [0.1, 0.5, 1.0] {
        window.show_frame(&mut page, vec![Event::PointerMoved(corner + (to - corner) * t)]);
    }
    window.show_frame(&mut page, vec![primary_button(to, false)]);
    window.show_frame(&mut page, vec![]);

    let mode = image_mode(&page);
    match mode.settings.shape {
        Shape::Custom { aspect } => assert!((aspect - 1.0).abs() < 0.05, "{aspect}"),
        shape => panic!("not custom: {shape:?}"),
    }
    let [width, height] = mode.settings.size_in_pixels();
    assert!((width as i32 - height as i32).abs() < 100, "{width}x{height}");
    let rect_after = mode.preview_rect;
    assert!((rect_after.max - to).length() < 1.0, "{rect_after:?} {to:?}");

    let width_of = |area: Area| area.x[1] - area.x[0];
    let area_after = mode.visible_area();
    let units_per_screen_point = |area: Area, rect: Rect| width_of(area) / rect.width() as f64;
    let rescale = units_per_screen_point(area_after, rect_after) / units_per_screen_point(area_before, rect_before);
    assert!((rescale - 1.0).abs() < 0.03, "{rescale}");
    let [units_x, units_y] = mode.camera().units_per_point;
    assert_eq!(units_x, units_y);
    assert!(width_of(area_after) < 0.7 * width_of(area_before));
    assert!((area_after.x[0] - area_before.x[0]).abs() < 0.05 * width_of(area_before));
}
