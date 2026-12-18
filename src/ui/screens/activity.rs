//! Activity log screen.

use eframe::egui::{self, Vec2};

use crate::theme::{self, col};
use crate::ui::app::App;
use crate::ui::widgets;

#[derive(Default)]
pub struct ActivityState {
    pub follow: bool,
}

pub fn draw(app: &mut App, ui: &mut egui::Ui) {
    app.set_footer("Activity log");
    widgets::header_row(
        ui,
        "Activity",
        "Live output from the tunnel, scan and test workers",
    );
    // Leave room for the action row below the card, otherwise the log fills
    // the column and pushes Back/Clear under the footer.
    // Include the card's vertical margins, the row gap, and the compact buttons.
    let log_height = (ui.available_height() - 20.0 - 4.0
        - 2.0 * ui.spacing().item_spacing.y - 30.0).max(0.0);
    widgets::card_frame()
        .inner_margin(egui::Margin::same(10.0))
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("activity-log")
                .stick_to_bottom(true)
                .max_height(log_height)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    if app.log_lines.is_empty() {
                        widgets::muted(ui, "No output yet.", 8.8);
                    }
                    for line in app.log_lines.iter() {
                        ui.label(
                            egui::RichText::new(line)
                                .font(theme::mono(8.4))
                                .color(col("FG")),
                        );
                    }
                });
        });
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if widgets::button(ui, "← Back", widgets::Variant::Normal, true).clicked() {
            app.show_main_menu();
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if widgets::button(ui, "Clear", widgets::Variant::Normal, true).clicked() {
                app.log_lines.clear();
                crate::log::clear();
            }
        });
    });
    let _ = Vec2::ZERO;
}
