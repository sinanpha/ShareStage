use std::env;
use std::fs;
use std::path::PathBuf;
use tiny_skia::{Color, FillRule, Paint, PathBuilder, Pixmap, Transform};

const KAPPA: f32 = 0.552_284_8;

fn fill_rounded_rect(pm: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, r: f32, rgba: [u8; 4]) {
    let rad = r.min(w * 0.5).min(h * 0.5).max(0.0);
    let mut pb = PathBuilder::new();
    if rad <= 0.01 {
        if let Some(rect) = tiny_skia::Rect::from_xywh(x, y, w, h) {
            pb.push_rect(rect);
        }
    } else {
        let k = rad * KAPPA;
        let x2 = x + w;
        let y2 = y + h;
        pb.move_to(x + rad, y);
        pb.line_to(x2 - rad, y);
        pb.cubic_to(x2 - rad + k, y, x2, y + rad - k, x2, y + rad);
        pb.line_to(x2, y2 - rad);
        pb.cubic_to(x2, y2 - rad + k, x2 - rad + k, y2, x2 - rad, y2);
        pb.line_to(x + rad, y2);
        pb.cubic_to(x + rad - k, y2, x, y2 - rad + k, x, y2 - rad);
        pb.line_to(x, y + rad);
        pb.cubic_to(x, y + rad - k, x + rad - k, y, x + rad, y);
        pb.close();
    }
    let Some(path) = pb.finish() else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color(Color::from_rgba8(rgba[0], rgba[1], rgba[2], rgba[3]));
    paint.anti_alias = true;
    pm.fill_path(
        &path,
        &paint,
        FillRule::Winding,
        Transform::identity(),
        None,
    );
}

fn render_split_stage_icon(size: u32) -> Pixmap {
    let szf = size as f32;
    let mut pm = Pixmap::new(size, size).expect("allocate icon pixmap");
    let bg_accent = [0x00, 0x67, 0xC0, 0xFF];
    let fg_white = [0xFF, 0xFF, 0xFF, 0xFF];

    let rad = (szf * 0.22).max(2.0);
    fill_rounded_rect(&mut pm, 0.0, 0.0, szf, szf, rad, bg_accent);

    let pad = (szf * 0.22).round().max(2.0);
    let inner = (szf - pad * 2.0).max(4.0);
    let gap = (szf * 0.09).round().max(1.0);
    let left_w = ((inner - gap) * 0.55).max(2.0);
    let right_x = pad + left_w + gap;
    let right_w = (pad + inner - right_x).max(2.0);
    let inner_rad = (szf * 0.075).max(1.0);

    fill_rounded_rect(&mut pm, pad, pad, left_w, inner, inner_rad, fg_white);
    fill_rounded_rect(&mut pm, right_x, pad, right_w, inner, inner_rad, fg_white);
    pm
}

fn encode_bmp_ico_entry(pm: &Pixmap) -> Vec<u8> {
    let w = pm.width();
    let h = pm.height();
    let xor_size = (w * h * 4) as usize;
    let mask_stride = (w as usize).div_ceil(32) * 4;
    let and_size = mask_stride * (h as usize);

    let mut out = Vec::with_capacity(40 + xor_size + and_size);
    // BITMAPINFOHEADER (40 bytes)
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(w as i32).to_le_bytes());
    out.extend_from_slice(&((h * 2) as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // biPlanes
    out.extend_from_slice(&32u16.to_le_bytes()); // biBitCount
    out.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    out.extend_from_slice(&((xor_size + and_size) as u32).to_le_bytes());
    out.extend_from_slice(&0i32.to_le_bytes());
    out.extend_from_slice(&0i32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());

    let data = pm.data();
    // Bottom-up BGRA un-premultiplied pixels.
    for y in (0..h as usize).rev() {
        for x in 0..w as usize {
            let idx = (y * w as usize + x) * 4;
            let pr = data[idx];
            let pg = data[idx + 1];
            let pb = data[idx + 2];
            let a = data[idx + 3];
            let (r, g, b) = if a == 0 {
                (0, 0, 0)
            } else if a == 255 {
                (pr, pg, pb)
            } else {
                let a32 = a as u32;
                (
                    ((pr as u32 * 255) / a32).min(255) as u8,
                    ((pg as u32 * 255) / a32).min(255) as u8,
                    ((pb as u32 * 255) / a32).min(255) as u8,
                )
            };
            out.extend_from_slice(&[b, g, r, a]);
        }
    }

    // Bottom-up 1-bpp AND mask.
    for y in (0..h as usize).rev() {
        let mut row = vec![0u8; mask_stride];
        for x in 0..w as usize {
            let idx = (y * w as usize + x) * 4;
            if data[idx + 3] == 0 {
                row[x / 8] |= 1 << (7 - (x % 8));
            }
        }
        out.extend_from_slice(&row);
    }

    out
}

fn build_ico_bytes(sizes: &[u32]) -> Vec<u8> {
    let entries: Vec<(u32, Vec<u8>)> = sizes
        .iter()
        .map(|&sz| {
            let pm = render_split_stage_icon(sz);
            (sz, encode_bmp_ico_entry(&pm))
        })
        .collect();

    let count = entries.len() as u16;
    let mut ico = Vec::new();
    // ICONDIR
    ico.extend_from_slice(&0u16.to_le_bytes());
    ico.extend_from_slice(&1u16.to_le_bytes());
    ico.extend_from_slice(&count.to_le_bytes());

    let mut offset = 6 + (entries.len() * 16);
    for (sz, bytes) in &entries {
        let dim = if *sz >= 256 { 0u8 } else { *sz as u8 };
        ico.push(dim);
        ico.push(dim);
        ico.push(0); // bColorCount
        ico.push(0); // bReserved
        ico.extend_from_slice(&1u16.to_le_bytes()); // wPlanes
        ico.extend_from_slice(&32u16.to_le_bytes()); // wBitCount
        ico.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        ico.extend_from_slice(&(offset as u32).to_le_bytes());
        offset += bytes.len();
    }

    for (_, bytes) in entries {
        ico.extend_from_slice(&bytes);
    }
    ico
}

fn main() {
    println!("cargo:rerun-if-changed=app.manifest");
    println!("cargo:rerun-if-changed=build.rs");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR missing"));
    let ico_path = out_dir.join("sharestage.ico");
    let ico_bytes = build_ico_bytes(&[32, 16]);
    fs::write(&ico_path, ico_bytes).expect("write generated sharestage.ico");

    let mut res = winresource::WindowsResource::new();
    res.set_icon(ico_path.to_str().expect("UTF-8 icon path"));
    res.set_manifest_file("app.manifest");
    res.set("ProductName", "ShareStage");
    res.set(
        "FileDescription",
        "ShareStage Privacy-First Presentation Stage",
    );
    res.compile().expect("compile Windows resources");
}
