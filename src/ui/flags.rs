//! Offline round flags from GlobalArt, ltd. The upstream MIT notice ships in
//! `assets/flags/LICENSE` and `round-flags-main/LICENSE`.
//! Every tile is 128 px, the same size as Iran's, so badges stay crisp.
//! Iran is the exception: its tile is the Lion and Sun flag, rendered from a
//! public-domain Wikimedia vector by `assets/flags/make_iran.py`.
use egui::{pos2, vec2, Color32, ColorImage, Id, Painter, Rect, TextureHandle, TextureOptions};

const CODES: &[&str] = include!("../../assets/flags/codes.rs");
const ATLAS: &[u8] = include_bytes!("../../assets/flags/atlas.png");
/// Iran's own tile, rendered by `make_iran.py`: the Lion and Sun flag instead
/// of the pack's post-1979 design.
const IRAN: &[u8] = include_bytes!("../../assets/flags/iran.png");
const SIDE: usize = 128;
const COLS: usize = 16;

fn lookup(code: &str) -> Option<usize> {
    CODES.binary_search(&code.trim().to_ascii_lowercase().as_str()).ok()
}

fn decode() -> Option<ColorImage> {
    let image = image::load_from_memory_with_format(ATLAS, image::ImageFormat::Png).ok()?.into_rgba8();
    let size = [image.width() as usize, image.height() as usize];
    (size == [COLS * SIDE, CODES.len().div_ceil(COLS) * SIDE])
        .then(|| ColorImage::from_rgba_unmultiplied(size, image.as_raw()))
}

/// Whether a flag exists for *code*, so callers can skip the space it would
/// occupy instead of leaving a blank square in front of their text.
pub fn known(code: &str) -> bool {
    lookup(code).is_some()
}

/// Paint the named flag centered in `rect`. Returns false without drawing on a lookup or decode miss.
pub fn paint(painter: &Painter, rect: Rect, code: &str) -> bool {
    let Some(index) = lookup(code) else { return false };
    // The pack's Iranian tile is the post-1979 flag. Iran is shown with the
    // Lion and Sun instead, from its own tile in the same circular crop.
    if CODES[index] == "ir" {
        return iran(painter, rect);
    }
    let ctx = painter.ctx();
    let key = Id::new("ui::flags::atlas");
    let handle = ctx.data(|data| data.get_temp::<TextureHandle>(key)).or_else(|| {
        let texture = ctx.load_texture("round-flags", decode()?, TextureOptions::LINEAR);
        ctx.data_mut(|data| data.insert_temp(key, texture.clone()));
        Some(texture)
    });
    let Some(handle) = handle else { return false };
    let size = handle.size_vec2();
    let x = ((index % COLS) * SIDE) as f32;
    let y = ((index / COLS) * SIDE) as f32;
    // Sample inside the tile's edge texels to avoid bleeding from adjacent flags.
    let uv = Rect::from_min_max(pos2((x + 0.5) / size.x, (y + 0.5) / size.y),
        pos2((x + SIDE as f32 - 0.5) / size.x, (y + SIDE as f32 - 0.5) / size.y));
    let side = rect.width().min(rect.height());
    painter.image(handle.id(), Rect::from_center_size(rect.center(), vec2(side, side)), uv, Color32::WHITE);
    true
}

fn iran(painter: &Painter, rect: Rect) -> bool {
    let ctx = painter.ctx();
    let key = Id::new("ui::flags::iran");
    let handle = ctx.data(|data| data.get_temp::<TextureHandle>(key)).or_else(|| {
        let image = image::load_from_memory_with_format(IRAN, image::ImageFormat::Png)
            .ok()?
            .into_rgba8();
        let size = [image.width() as usize, image.height() as usize];
        let texture = ctx.load_texture(
            "iran-flag",
            ColorImage::from_rgba_unmultiplied(size, image.as_raw()),
            TextureOptions::LINEAR,
        );
        ctx.data_mut(|data| data.insert_temp(key, texture.clone()));
        Some(texture)
    });
    let Some(handle) = handle else { return false };
    let side = rect.width().min(rect.height());
    painter.image(
        handle.id(),
        Rect::from_center_size(rect.center(), vec2(side, side)),
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        Color32::WHITE,
    );
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lookup_uses_source_stems() {
        assert!(CODES.windows(2).all(|pair| pair[0] < pair[1]));
        for (i, code) in CODES.iter().enumerate() {
            assert_eq!(lookup(code), Some(i));
        }
        assert_eq!(lookup(" GB-sCt ").map(|i| CODES[i]), Some("gb-sct"));
        assert_eq!(lookup("zz"), None);
        assert_eq!(lookup(""), None);
    }

    #[test]
    fn decodes_japanese_flag_at_expected_tile() {
        let atlas = decode().unwrap();
        let i = lookup("jp").unwrap();
        let x = (i % COLS) * SIDE;
        let y = (i / COLS) * SIDE;
        assert_eq!(atlas[(x, y)].a(), 0);
        let center = atlas[(x + SIDE / 2, y + SIDE / 2)];
        assert!(center.r() > 150 && center.g() < 100 && center.a() == 255);
    }
}
