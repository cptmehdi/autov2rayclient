//! Microsoft Fluent Emoji, embedded from the local upstream checkout.
use eframe::egui::{self, Color32, ColorImage, Id, Painter, Rect, TextureHandle};

#[derive(Clone, Copy, Hash)]
pub enum Emoji {
    Scan, Lock, Save, Cloud, Globe, Update, Chart, Rocket, Timer, Tv, Copy,
    Sun, Moon, Error, Warning, Success, Info,
}

macro_rules! png {
    ($dir:literal, $name:literal) => {
        include_bytes!(concat!("../../fluentui-emoji-main/assets/", $dir, "/3D/", $name, "_3d.png"))
    };
}

impl Emoji {
    fn bytes(self) -> &'static [u8] {
        match self {
            Self::Scan => png!("Magnifying glass tilted left", "magnifying_glass_tilted_left"),
            Self::Lock => png!("Locked", "locked"),
            Self::Save => png!("Floppy disk", "floppy_disk"),
            Self::Cloud => png!("Cloud", "cloud"),
            Self::Globe => png!("Globe with meridians", "globe_with_meridians"),
            Self::Update => png!("Down arrow", "down_arrow"),
            Self::Chart => png!("Chart increasing", "chart_increasing"),
            Self::Rocket => png!("Rocket", "rocket"),
            Self::Timer => png!("Stopwatch", "stopwatch"),
            Self::Tv => png!("Television", "television"),
            Self::Copy => png!("Clipboard", "clipboard"),
            Self::Sun => png!("Sun", "sun"),
            Self::Moon => png!("Crescent moon", "crescent_moon"),
            Self::Error => png!("Cross mark", "cross_mark"),
            Self::Warning => png!("Warning", "warning"),
            Self::Success => png!("Check mark button", "check_mark_button"),
            Self::Info => png!("Information", "information"),
        }
    }

    pub fn paint(self, painter: &Painter, rect: Rect) {
        let ctx = painter.ctx();
        let id = Id::new(("fluent-emoji", self));
        let texture = ctx.data(|data| data.get_temp::<TextureHandle>(id)).unwrap_or_else(|| {
            let icon = eframe::icon_data::from_png_bytes(self.bytes()).expect("embedded Fluent Emoji PNG");
            let image = ColorImage::from_rgba_unmultiplied([icon.width as usize, icon.height as usize], &icon.rgba);
            let handle = ctx.load_texture("fluent-emoji", image, egui::TextureOptions::LINEAR);
            ctx.data_mut(|data| data.insert_temp(id, handle.clone()));
            handle
        });
        painter.image(texture.id(), rect, Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
    }
}
