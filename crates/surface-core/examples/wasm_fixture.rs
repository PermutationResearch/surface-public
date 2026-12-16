//! Binary fixture for scripts/wasm-parity.mjs: length-prefixed stamps and native RGBA.
use std::io::{self, Write};
use surface_core::{
    collect_stamps, encode_stamps, layout, paint, Node, Surface, Widget, ACCENT, PAPER,
};

fn main() -> io::Result<()> {
    let mut s = Surface::new(144., 72.);
    s.nodes[0].style.background = Some(PAPER);
    let mut b = Node::new(Widget::Button("Surface".into()));
    b.style.background = Some(ACCENT);
    b.style.color = PAPER;
    s.add(0, b);
    layout(&mut s);
    let mut out = io::stdout().lock();
    for alpha in [1., 0.5, 0.] {
        let stamps = encode_stamps(144, 72, &collect_stamps(&s, alpha));
        out.write_all(&(stamps.len() as u32).to_le_bytes())?;
        out.write_all(&stamps)?;
        out.write_all(&paint(&s, alpha).pixels)?;
    }
    Ok(())
}
