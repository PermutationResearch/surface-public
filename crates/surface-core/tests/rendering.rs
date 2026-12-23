use surface_core::*;

#[test]
fn colors_reject_non_ascii_and_invalid_hex() {
    assert_eq!(Color::parse("é0"), None);
    assert_eq!(Color::parse("##fff"), None);
    assert_eq!(Color::parse("#f80"), Some(Color::rgb(255, 136, 0)));
}

#[test]
fn text_measurement_reserves_the_same_insets_as_painting() {
    let mut s = Surface::new(30., 100.);
    let id = s.add(0, Node::new(Widget::Text("AB".into())));
    layout(&mut s);
    let expected = font::block_height("AB", 16., 22.) + 8.;
    assert_eq!(s.nodes[id].frame.h, expected);
}

#[test]
fn auto_height_row_fits_a_fixed_height_child() {
    let mut s = Surface::new(160., 120.);
    let mut row = Node::new(Widget::View);
    row.style.direction = Direction::Row;
    let r = s.add(0, row);
    let mut field = Node::new(Widget::View);
    field.style.height = AxisSize::Px(70.);
    field.style.width = AxisSize::Px(60.);
    s.add(r, field);
    layout(&mut s);
    assert_eq!(s.nodes[r].frame.h, 70.);
}

#[test]
fn button_fade_paints_background_once() {
    let mut s = Surface::new(100., 60.);
    let mut button = Node::new(Widget::Button("Go".into()));
    button.style.background = Some(ACCENT);
    s.add(0, button);
    layout(&mut s);
    assert_eq!(
        paint(&s, 0.5).pixel(1, 1),
        Some(ACCENT.scale_alpha(0.5).over(DESK))
    );
}

#[test]
fn invalid_png_chunks_return_errors() {
    let png = encode_png(&Frame::new(2, 2, PAPER));
    assert!(decode_png(&png[..png.len() - 12]).is_err());
    let mut corrupt = png;
    corrupt[29] ^= 1;
    assert!(decode_png(&corrupt).is_err());
}

#[test]
fn invalid_stamp_dimensions_counts_and_geometry_are_rejected() {
    assert!(decode_stamps(&encode_stamps(99999, 99999, &[])).is_err());
    let mut s = Surface::new(12., 12.);
    s.nodes[0].style.background = Some(PAPER);
    let mut bytes = encode_stamps(12, 12, &collect_stamps(&s, 1.));
    bytes[17..21].copy_from_slice(&f32::NAN.to_le_bytes());
    assert!(decode_stamps(&bytes).is_err());
    bytes[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(decode_stamps(&bytes).is_err());
}

#[test]
fn a_tall_button_has_its_caption_in_the_middle() {
    let mut s = Surface::new(200.0, 80.0);
    let mut button = Node::new(Widget::Button("HHH".into()));
    button.style.background = Some(ACCENT);
    button.style.color = PAPER;
    button.style.height = AxisSize::Px(80.0);
    s.add(0, button);
    layout(&mut s);
    let frame = paint(&s, 1.0);
    let inked = |y: &i32| (0..200).any(|x| frame.pixel(x, *y).unwrap() != ACCENT);
    let (top, bottom): (i32, i32) = (
        (0..80).find(inked).unwrap(),
        (0..80).rev().find(inked).unwrap(),
    );
    assert!(
        top.abs_diff(79 - bottom) <= 6,
        "{top} above, {} below",
        79 - bottom
    );
}

#[test]
fn a_png_is_made_smaller_as_it_is_read() {
    let mut frame = Frame::new(1000, 1204, PAPER);
    for (at, value) in frame.pixels.iter_mut().enumerate() {
        *value = (at / 4 % 1000 / 2 * 7 + at / 4000 / 2 * 3 + at % 4) as u8;
    }
    let small = surface_core::shrink_png(&encode_png(&frame), 400).unwrap();
    assert_eq!((small.width, small.height), (500, 602));
    // Each square of four has one colour here, so its average is that colour.
    let first = |x: i32, y: i32| frame.pixel(x * 2, y * 2);
    for (x, y) in [(0, 0), (499, 0), (123, 456), (499, 601)] {
        assert_eq!(small.pixel(x, y), first(x, y), "{x} {y}");
    }
    let same = surface_core::shrink_png(&encode_png(&frame), 1000).unwrap();
    assert_eq!(same.pixels, frame.pixels, "never made larger");
}
