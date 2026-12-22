//! Program logos: the icon of a file (or a Store logo PNG) as a data: URL, plus its dominant colour.

use serde::Serialize;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

#[derive(Serialize, Clone)]
pub struct Icon {
    /// data:image/png;base64,…
    pub src: String,
    /// "#rrggbb" when the logo has a clear colour
    pub color: Option<String>,
}

static CACHE: Mutex<Option<HashMap<String, Option<Icon>>>> = Mutex::new(None);
pub const SIZE: i32 = 48;

/// Icons for (key, source) pairs; source is "path[,index]" (exe, dll, ico) or a .png path. Cached for the session.
pub fn icons(sources: Vec<(String, String)>) -> HashMap<String, Icon> {
    let mut out = HashMap::new();
    for (key, src) in sources {
        let hit = CACHE.lock().unwrap().get_or_insert_with(HashMap::new).get(&src).cloned();
        let icon = match hit {
            Some(i) => i,
            None => {
                let i = load(&src);
                CACHE.lock().unwrap().get_or_insert_with(HashMap::new).insert(src, i.clone());
                i
            }
        };
        if let Some(i) = icon {
            out.insert(key, i);
        }
    }
    out
}

fn load(src: &str) -> Option<Icon> {
    let (w, h, rgba) = if src.to_lowercase().ends_with(".png") {
        decode_png(&std::fs::read(scaled(src)?).ok()?)?
    } else {
        let (file, index) = match src.rsplit_once(',') {
            Some((f, i)) if i.trim().parse::<i32>().is_ok() => (f, i.trim().parse().unwrap()),
            _ => (src, 0),
        };
        let file = file.trim().trim_matches('"');
        if !Path::new(file).is_file() {
            return None;
        }
        extract(file, index)?
    };
    icon(w, h, rgba)
}

fn icon(w: u32, h: u32, rgba: Vec<u8>) -> Option<Icon> {
    let png = encode_png(w, h, &rgba)?;
    Some(Icon { src: format!("data:image/png;base64,{}", base64(&png)), color: dominant(&rgba) })
}

/// Logo of a SIZE × SIZE bitmap given by the shell; frees it.
pub fn from_bitmap(bmp: windows::Win32::Graphics::Gdi::HBITMAP) -> Option<Icon> {
    let px = unsafe {
        let px = pixels(bmp);
        let _ = windows::Win32::Graphics::Gdi::DeleteObject(bmp.into());
        px
    };
    icon(SIZE as u32, SIZE as u32, px?)
}

/// RGBA of a SIZE × SIZE bitmap.
unsafe fn pixels(bmp: windows::Win32::Graphics::Gdi::HBITMAP) -> Option<Vec<u8>> {
    use windows::Win32::Graphics::Gdi::*;
    let mut bmi = BITMAPINFO::default();
    bmi.bmiHeader = BITMAPINFOHEADER {
        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: SIZE,
        biHeight: -SIZE,
        biPlanes: 1,
        biBitCount: 32,
        ..Default::default()
    };
    let mut px = vec![0u8; (SIZE * SIZE * 4) as usize];
    let dc = GetDC(None);
    let lines = GetDIBits(dc, bmp, 0, SIZE as u32, Some(px.as_mut_ptr() as _), &mut bmi, DIB_RGB_COLORS);
    ReleaseDC(None, dc);
    if lines != SIZE {
        return None;
    }
    // BGRA → RGBA; old icons have no alpha channel: treat them as opaque
    let no_alpha = px.chunks(4).all(|c| c[3] == 0);
    for c in px.chunks_mut(4) {
        c.swap(0, 2);
        if no_alpha {
            c[3] = 255;
        }
    }
    Some(px)
}

/// Store logos are often only shipped as "Logo.scale-200.png" next to the declared "Logo.png": take the largest scale.
fn scaled(path: &str) -> Option<std::path::PathBuf> {
    let p = Path::new(path);
    if p.is_file() {
        return Some(p.to_path_buf());
    }
    let stem = p.file_stem()?.to_string_lossy().to_lowercase() + ".";
    let ok = |n: &str| n.starts_with(&stem) && n.ends_with(".png") && n.contains("scale-") && !n.contains("contrast");
    std::fs::read_dir(p.parent()?).ok()?.flatten().map(|e| e.path())
        .filter(|f| f.file_name().is_some_and(|n| ok(&n.to_string_lossy().to_lowercase())))
        .max_by_key(|f| f.to_string_lossy().rsplit("scale-").next().and_then(|x| x.trim_end_matches(".png").parse::<u32>().ok()).unwrap_or(0))
}

/// %XX escapes of a file URI.
pub fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Some(v) = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn decode_png(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
    dec.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
    let mut r = dec.read_info().ok()?;
    let mut buf = vec![0; r.output_buffer_size()?];
    let info = r.next_frame(&mut buf).ok()?;
    let px = &buf[..info.buffer_size()];
    let rgba = match info.color_type {
        png::ColorType::Rgba => px.to_vec(),
        png::ColorType::GrayscaleAlpha => px.chunks(2).flat_map(|c| [c[0], c[0], c[0], c[1]]).collect(),
        _ => return None,
    };
    Some((info.width, info.height, rgba))
}

fn encode_png(w: u32, h: u32, rgba: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, w, h);
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    e.write_header().ok()?.write_image_data(rgba).ok()?;
    Some(out)
}

/// The icon at `index` of a file, rendered to RGBA.
fn extract(file: &str, index: i32) -> Option<(u32, u32, Vec<u8>)> {
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::UI::WindowsAndMessaging::*;
    let mut name = [0u16; 260];
    let wide: Vec<u16> = file.encode_utf16().collect();
    if wide.len() >= 260 {
        return None;
    }
    name[..wide.len()].copy_from_slice(&wide);
    let mut icon = [HICON::default()];
    unsafe {
        let n = PrivateExtractIconsW(&name, index, SIZE, SIZE, Some(&mut icon), None, 0);
        if n == 0 || n == u32::MAX || icon[0].is_invalid() {
            return None;
        }
        let mut info = ICONINFO::default();
        let ok = GetIconInfo(icon[0], &mut info).is_ok();
        let mut rgba = None;
        if ok && !info.hbmColor.is_invalid() {
            rgba = pixels(info.hbmColor).map(|px| (SIZE as u32, SIZE as u32, px));
        }
        if !info.hbmColor.is_invalid() {
            let _ = DeleteObject(info.hbmColor.into());
        }
        if !info.hbmMask.is_invalid() {
            let _ = DeleteObject(info.hbmMask.into());
        }
        let _ = DestroyIcon(icon[0]);
        rgba
    }
}

/// Most common saturated hue of the opaque pixels, averaged; None for grey or near-empty logos.
fn dominant(rgba: &[u8]) -> Option<String> {
    let mut bins = [(0u32, 0u64, 0u64, 0u64); 12];
    let mut opaque = 0u32;
    for c in rgba.chunks(4) {
        if c[3] < 200 {
            continue;
        }
        opaque += 1;
        let (r, g, b) = (c[0] as f32 / 255., c[1] as f32 / 255., c[2] as f32 / 255.);
        let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
        if mx - mn < 0.25 || mx < 0.2 {
            continue; // grey, black, white
        }
        let d = mx - mn;
        let h = if mx == r { ((g - b) / d).rem_euclid(6.) } else if mx == g { (b - r) / d + 2. } else { (r - g) / d + 4. } * 60.;
        let bin = &mut bins[(h / 30.) as usize % 12];
        bin.0 += 1;
        bin.1 += c[0] as u64;
        bin.2 += c[1] as u64;
        bin.3 += c[2] as u64;
    }
    let best = bins.iter().max_by_key(|b| b.0)?;
    if best.0 == 0 || (best.0 as f32) < opaque as f32 * 0.08 {
        return None;
    }
    let n = best.0 as u64;
    Some(format!("#{:02x}{:02x}{:02x}", best.1 / n, best.2 / n, best.3 / n))
}

fn base64(b: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            s.push(if i <= c.len() { T[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_rfc4648() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn dominant_ignores_grey() {
        let red: Vec<u8> = [220, 30, 40, 255].repeat(50);
        assert_eq!(dominant(&red).as_deref(), Some("#dc1e28"));
        assert_eq!(dominant(&[128, 128, 128, 255].repeat(50)), None);
    }

    #[test]
    fn extracts_a_system_icon() {
        let i = load(r"C:\Windows\explorer.exe").expect("explorer icon");
        assert!(i.src.starts_with("data:image/png;base64,"));
        assert_eq!(unescape("C:/Program%20Files/a"), "C:/Program Files/a");
    }
}
