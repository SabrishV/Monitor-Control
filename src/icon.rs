// The app icon ("Dual"), drawn in code so no image files need to ship with the
// binary: a dark rounded tile with a white monitor whose screen is split into
// blue and amber halves, one per laptop sharing it.

type Rgb = [u8; 3];

const TILE: Rgb = [44, 44, 42];
const WHITE: Rgb = [255, 255, 255];
const BLUE: Rgb = [55, 138, 221];
const AMBER: Rgb = [239, 159, 39];

struct RoundRect {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    r: f32,
}

impl RoundRect {
    fn contains(&self, x: f32, y: f32) -> bool {
        let Self { x0, y0, x1, y1, r } = *self;
        if x < x0 || x > x1 || y < y0 || y > y1 {
            return false;
        }
        let cx = x.clamp(x0 + r, x1 - r);
        let cy = y.clamp(y0 + r, y1 - r);
        (x - cx).powi(2) + (y - cy).powi(2) <= r * r
    }
}

const fn rr(x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> RoundRect {
    RoundRect { x0, y0, x1, y1, r }
}

/// Layers on a 32×32 design grid, painted in order.
fn layers() -> [(RoundRect, Rgb); 6] {
    [
        (rr(1.0, 1.0, 31.0, 31.0, 7.0), TILE),    // tile
        (rr(5.5, 7.0, 26.5, 22.0, 2.0), WHITE),   // bezel
        (rr(7.5, 9.0, 16.0, 20.0, 0.0), BLUE),    // left half of the screen
        (rr(16.0, 9.0, 24.5, 20.0, 0.0), AMBER),  // right half
        (rr(14.5, 22.0, 17.5, 24.5, 0.0), WHITE), // neck
        (rr(10.5, 24.0, 21.5, 26.0, 1.0), WHITE), // base
    ]
}

/// Straight (non-premultiplied) RGBA, row-major, `size × size`.
pub fn rgba(size: u32) -> Vec<u8> {
    const SS: u32 = 4; // 4×4 supersampling for smooth edges
    let layers = layers();
    let scale = 32.0 / size as f32;
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for py in 0..size {
        for px in 0..size {
            let (mut r, mut g, mut b, mut a) = (0.0f32, 0.0, 0.0, 0.0);
            for sy in 0..SS {
                for sx in 0..SS {
                    let x = (px as f32 + (sx as f32 + 0.5) / SS as f32) * scale;
                    let y = (py as f32 + (sy as f32 + 0.5) / SS as f32) * scale;
                    if let Some((_, c)) = layers.iter().rev().find(|(s, _)| s.contains(x, y)) {
                        r += c[0] as f32;
                        g += c[1] as f32;
                        b += c[2] as f32;
                        a += 1.0;
                    }
                }
            }
            if a > 0.0 {
                out.extend([(r / a) as u8, (g / a) as u8, (b / a) as u8, (a / (SS * SS) as f32 * 255.0) as u8]);
            } else {
                out.extend([0, 0, 0, 0]);
            }
        }
    }
    out
}

/// ARGB32 in network byte order, as the StatusNotifierItem spec wants.
#[cfg(target_os = "linux")]
pub fn argb(size: u32) -> Vec<u8> {
    rgba(size).chunks_exact(4).flat_map(|p| [p[3], p[0], p[1], p[2]]).collect()
}

/// The same icon as an SVG, for the Ubuntu app launcher and dock.
#[cfg(target_os = "linux")]
pub fn svg() -> String {
    let hex = |c: Rgb| format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]);
    let mut out = String::from(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 32 32\" width=\"256\" height=\"256\">\n",
    );
    for (r, color) in layers() {
        out += &format!(
            "  <rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"{}\" fill=\"{}\"/>\n",
            r.x0,
            r.y0,
            r.x1 - r.x0,
            r.y1 - r.y0,
            r.r,
            hex(color)
        );
    }
    out + "</svg>\n"
}
