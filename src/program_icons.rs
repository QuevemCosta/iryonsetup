//! Geração procedural de ícones anti-aliased (48×48 → exibidos em 24×24)
//! para os aplicativos da aba "Programas Essenciais", sem depender de arquivos externos.

use eframe::egui::{self, ColorImage};

/// Cria um `ColorImage` RGBA 48×48 anti-aliased para o `winget_id` informado.
pub fn load_program_icon(ctx: &egui::Context, winget_id: &str) -> egui::TextureHandle {
    let size = 48usize;
    let mut pixels = vec![0u8; size * size * 4];

    match winget_id {
        "Mozilla.Firefox" => draw_firefox(&mut pixels, size),
        "Google.Chrome" => draw_chrome(&mut pixels, size),
        "Vivaldi.Vivaldi" => draw_vivaldi(&mut pixels, size),
        "Microsoft.Office" => draw_office(&mut pixels, size),
        "PDFgear.PDFgear" => draw_pdfgear(&mut pixels, size),
        "RARLab.WinRAR" => draw_winrar(&mut pixels, size),
        _ => draw_fallback(&mut pixels, size),
    }

    let img = ColorImage::from_rgba_unmultiplied([size, size], &pixels);
    ctx.load_texture(
        format!("prog_icon_{winget_id}"),
        img,
        egui::TextureOptions::LINEAR,
    )
}

fn set_px(buf: &mut [u8], size: usize, x: usize, y: usize, r: u8, g: u8, b: u8, a: u8) {
    if x >= size || y >= size {
        return;
    }
    let idx = (y * size + x) * 4;
    let alpha = a as f32 / 255.0;
    let inv = 1.0 - alpha;
    buf[idx] = (r as f32 * alpha + buf[idx] as f32 * inv) as u8;
    buf[idx + 1] = (g as f32 * alpha + buf[idx + 1] as f32 * inv) as u8;
    buf[idx + 2] = (b as f32 * alpha + buf[idx + 2] as f32 * inv) as u8;
    buf[idx + 3] = buf[idx + 3].max(a);
}

fn aa_circle(dist: f32, radius: f32) -> u8 {
    let edge = (radius - dist).clamp(0.0, 1.5) / 1.5;
    (edge * 255.0) as u8
}

/// Mozilla Firefox: esfera roxa/azul envolvida por chama/raposa laranja.
fn draw_firefox(buf: &mut [u8], size: usize) {
    let c = size as f32 / 2.0;
    let r = size as f32 * 0.44;
    for y in 0..size {
        for x in 0..size {
            let dx = x as f32 + 0.5 - c;
            let dy = y as f32 + 0.5 - c;
            let d = (dx * dx + dy * dy).sqrt();
            let a = aa_circle(d, r);
            if a == 0 {
                continue;
            }
            // Globo interno azul/roxo
            if d < r * 0.52 && dx < r * 0.15 {
                set_px(buf, size, x, y, 99, 102, 241, a);
            } else {
                // Gradiente laranja -> roxo
                let t = ((dy / r + 1.0) * 0.5).clamp(0.0, 1.0);
                let red = (255.0 - 40.0 * t) as u8;
                let green = (145.0 - 85.0 * t) as u8;
                let blue = (20.0 + 110.0 * t) as u8;
                set_px(buf, size, x, y, red, green, blue, a);
            }
        }
    }
}

/// Google Chrome: círculo dividido em vermelho, verde, amarelo e núcleo azul.
fn draw_chrome(buf: &mut [u8], size: usize) {
    let c = size as f32 / 2.0;
    let r = size as f32 * 0.44;
    for y in 0..size {
        for x in 0..size {
            let dx = x as f32 + 0.5 - c;
            let dy = y as f32 + 0.5 - c;
            let d = (dx * dx + dy * dy).sqrt();
            let a = aa_circle(d, r);
            if a == 0 {
                continue;
            }
            if d < r * 0.34 {
                set_px(buf, size, x, y, 26, 115, 232, a);
            } else if d < r * 0.43 {
                set_px(buf, size, x, y, 255, 255, 255, a);
            } else {
                let angle = dy.atan2(dx).to_degrees();
                if (-150.0..-30.0).contains(&angle) {
                    set_px(buf, size, x, y, 234, 67, 53, a); // Vermelho
                } else if (-30.0..90.0).contains(&angle) {
                    set_px(buf, size, x, y, 251, 188, 5, a); // Amarelo
                } else {
                    set_px(buf, size, x, y, 52, 168, 83, a); // Verde
                }
            }
        }
    }
}

/// Vivaldi: círculo vermelho com "V" branco central.
fn draw_vivaldi(buf: &mut [u8], size: usize) {
    let c = size as f32 / 2.0;
    let r = size as f32 * 0.44;
    for y in 0..size {
        for x in 0..size {
            let dx = x as f32 + 0.5 - c;
            let dy = y as f32 + 0.5 - c;
            let d = (dx * dx + dy * dy).sqrt();
            let a = aa_circle(d, r);
            if a == 0 {
                continue;
            }
            // Desenha "V" branco
            let ny = dy / r;
            let nx = dx / r;
            let in_v = ny > -0.35
                && ny < 0.45
                && (((nx - (ny - 0.40) * 0.65).abs() < 0.14)
                    || ((nx + (ny - 0.40) * 0.65).abs() < 0.14));
            if in_v {
                set_px(buf, size, x, y, 255, 255, 255, a);
            } else {
                set_px(buf, size, x, y, 239, 57, 57, a);
            }
        }
    }
}

/// Microsoft 365 / Office: hexágono em tons de roxo/azul.
fn draw_office(buf: &mut [u8], size: usize) {
    let c = size as f32 / 2.0;
    let r = size as f32 * 0.42;
    for y in 0..size {
        for x in 0..size {
            let dx = (x as f32 + 0.5 - c).abs();
            let dy = (y as f32 + 0.5 - c).abs();
            // Distância hexagonal
            let hex = dx.max(dx * 0.5 + dy * 0.866);
            let a = aa_circle(hex, r);
            if a == 0 {
                continue;
            }
            let sx = x as f32 + 0.5 - c;
            let sy = y as f32 + 0.5 - c;
            if hex < r * 0.40 {
                set_px(buf, size, x, y, 240, 246, 255, a);
            } else if sx < 0.0 {
                set_px(buf, size, x, y, 79, 70, 229, a); // Índigo
            } else if sy < 0.0 {
                set_px(buf, size, x, y, 59, 130, 246, a); // Azul
            } else {
                set_px(buf, size, x, y, 139, 92, 246, a); // Roxo
            }
        }
    }
}

/// PDFgear: documento vermelho com faixa branca.
fn draw_pdfgear(buf: &mut [u8], size: usize) {
    let left = 9usize;
    let right = size - 9;
    let top = 6usize;
    let bottom = size - 6;
    for y in top..bottom {
        for x in left..right {
            // Canto superior direito dobrado
            if x > right - 9 && y < top + 9 && (x - (right - 9)) > (y - top) {
                continue;
            }
            if x > right - 9 && y < top + 9 {
                set_px(buf, size, x, y, 252, 165, 165, 255);
            } else if y > size / 2 - 4 && y < size / 2 + 5 && x > left + 4 && x < right - 4 {
                set_px(buf, size, x, y, 255, 255, 255, 255);
            } else {
                set_px(buf, size, x, y, 220, 38, 38, 255);
            }
        }
    }
}

/// WinRAR: 3 livros empilhados (roxo, azul, verde) com cinta dourada.
fn draw_winrar(buf: &mut [u8], size: usize) {
    let left = 8usize;
    let right = size - 8;
    for y in 8..(size - 8) {
        for x in left..right {
            let is_strap = x >= size / 2 - 4 && x <= size / 2 + 4;
            if is_strap {
                set_px(buf, size, x, y, 245, 158, 11, 255); // Cinta dourada
            } else if y < 18 {
                set_px(buf, size, x, y, 147, 51, 234, 255); // Roxo
            } else if y < 29 {
                set_px(buf, size, x, y, 37, 99, 235, 255); // Azul
            } else {
                set_px(buf, size, x, y, 22, 163, 74, 255); // Verde
            }
        }
    }
}

fn draw_fallback(buf: &mut [u8], size: usize) {
    let c = size as f32 / 2.0;
    let r = size as f32 * 0.42;
    for y in 0..size {
        for x in 0..size {
            let dx = x as f32 + 0.5 - c;
            let dy = y as f32 + 0.5 - c;
            let a = aa_circle((dx * dx + dy * dy).sqrt(), r);
            if a > 0 {
                set_px(buf, size, x, y, 14, 116, 144, a);
            }
        }
    }
}
