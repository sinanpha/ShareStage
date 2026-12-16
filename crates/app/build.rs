use std::env;
use std::fs;
use std::path::PathBuf;
use tiny_skia::Pixmap;

// The same artwork the running app draws (tray, window icons, title bar).
#[allow(dead_code)]
#[path = "../ui-hud/src/logo.rs"]
mod logo;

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
            let pm = logo::render_logo(sz).expect("render logo");
            // Large entries are stored as PNG (smaller file; supported since Vista).
            let bytes = if sz >= 256 {
                pm.encode_png().expect("encode logo PNG")
            } else {
                encode_bmp_ico_entry(&pm)
            };
            (sz, bytes)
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
    println!("cargo:rerun-if-changed=../ui-hud/src/logo.rs");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR missing"));
    let ico_path = out_dir.join("sharestage.ico");
    let ico_bytes = build_ico_bytes(&[16, 20, 24, 32, 40, 48, 64, 256]);
    fs::write(&ico_path, ico_bytes).expect("write generated sharestage.ico");

    let mut res = winresource::WindowsResource::new();
    // Resource id 1: the Stage/HDMI windows load their class icon from it.
    res.set_icon_with_id(ico_path.to_str().expect("UTF-8 icon path"), "1");
    res.set_manifest_file("app.manifest");
    res.set("ProductName", "ShareStage");
    res.set(
        "FileDescription",
        "ShareStage Privacy-First Presentation Stage",
    );
    res.compile().expect("compile Windows resources");
}
