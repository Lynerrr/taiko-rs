use crate::{hit::Canvas, menu, render, style};

struct ResetGrid;

impl Drop for ResetGrid {
    fn drop(&mut self) {
        render::set_art_grid(None);
        render::set_text_grid(None);
    }
}

fn whole(value: f32) -> bool {
    (value - value.round()).abs() < 0.001
}

fn assert_aligned(c: &Canvas, scale: f32) {
    for shape in &c.shapes {
        assert!(whole((shape.center[0] - shape.half[0]) * scale));
        assert!(whole((shape.center[1] - shape.half[1]) * scale));
        assert!(whole(shape.half[0] * 2.0 * scale));
        assert!(whole(shape.half[1] * 2.0 * scale));
    }
}

#[test]
fn menu_icons_share_whole_pixel_edges_without_rounding_text() {
    let _reset = ResetGrid;
    render::set_text_grid(None);
    for scale in [1.0, 1.5, 2.25, 3.0, 4.5] {
        render::set_art_grid(Some(scale));
        assert_eq!(render::snap_to_grid(10.3), 10.3);
        for item in menu::ITEMS {
            for radius in [13.3, 24.7, 31.25] {
                let mut c = Canvas::default();
                menu::note(&mut c, item, 90.3, 61.7, radius);
                assert!(!c.shapes.is_empty());
                assert_aligned(&c, scale);
                let mut c = Canvas::default();
                style::icon(&mut c, item.icon_art(), [45.3, 35.7], radius, 0xffffff, 1.0);
                assert_aligned(&c, scale);
            }
        }
        assert!(whole(render::snap_art_delta(-41.33) * scale));
    }
}

#[test]
fn art_in_a_centred_or_nested_space_lands_on_the_screens_pixel_grid() {
    let _reset = ResetGrid;
    render::set_text_grid(None);
    let scale = 2.25;
    render::set_art_grid(Some(scale));
    let before = render::snap_art_position([12.3, 14.7]);
    let mut c = Canvas {
        width: 1100.3,
        ..Default::default()
    };
    let outer = c.begin_space_in(720.0, render::TextSizes::SAME, 1223.7);
    let inner = c.begin_space_in(600.0, render::TextSizes::SAME, 913.1);
    menu::note(&mut c, menu::Item::Play, 100.3, 100.7, 23.3);
    c.end_space(inner);
    c.end_space(outer);
    assert_aligned(&c, scale);
    assert_eq!(render::snap_art_position([12.3, 14.7]), before);
    assert_eq!(render::snap_to_grid(10.3), 10.3);
}

#[test]
fn half_resolution_keeps_its_existing_art_grid_as_a_fallback() {
    let _reset = ResetGrid;
    render::set_art_grid(None);
    render::set_text_grid(Some(1.125));
    assert_eq!(render::art_pixel_size(1.3), render::pixel_size(1.3));
    let [x, y] = render::snap_art_position([10.3, 20.7]);
    assert_eq!(x, render::snap_to_grid(10.3));
    assert_eq!(y, render::snap_to_grid(20.7));
}
