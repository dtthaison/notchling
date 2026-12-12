mod browse;
mod code_block;
mod focus_cycle;
mod gallery;
mod icons;
mod menu;
mod parts;
mod resize;
mod scrollbar;
mod scrollbar_track;
mod sheet_layout;
mod spin_layer;
mod spin_native;
mod text_editor;
mod tool_images;
mod widgets;

pub use crate::tool_mark::ToolMark;
pub use browse::{BrowseContent, BrowseList, BrowseRow, BrowseSheet};
pub use code_block::{code_block, code_line, code_size};
pub use focus_cycle::FocusCycle;
pub use gallery::KitGallery;
pub use icons::{icon, icon_in, spinner, spinner_in, KitAssets};
pub use menu::{
    menu_note, menu_panel, menu_panel_wide, menu_row, menu_rule, menu_section, MenuItem,
};
pub use parts::{parts_button, parts_on, parts_tip, set_parts, toggle_parts, KitPart, RegionScope};
pub use resize::{panel_edge, resize_edges, TopBorder};
pub use scrollbar::{scrollable, scrollable_list, PinScrollbars, Scrollable, ThumbAt, ThumbRecord};
pub use sheet_layout::{
    list_row, list_row_with, sheet_columns, sidebar_entry, sidebar_heading, sidebar_item, SheetPart,
};
pub use spin_layer::{drop_spinner_host, host_spinners, spin_host, SpinLayer, SpinSlot, SpinSlots};
pub use spin_native::{
    diff as spin_diff, spin_period, spin_phase, Diff as SpinDiff, SpinGate, SpinSink,
};
pub use text_editor::actions as edit;
pub use text_editor::{TextEditor, TextEditorEvent};
pub use tool_images::{first_installed, set_tool_image};
pub use widgets::{
    account_line, avatar, brand_image, brand_mark, button, button_with, card, compact_button,
    compact_button_with, editor_field, field, icon_button, icon_button_small, label, node_line,
    option_row, option_row_plain, phone_mark, session_row, session_row_marked, status_pill,
    tool_icon,
};

use gpui::{px, FontWeight, Hsla, Rgba, Styled, Window, WindowAppearance};

use crate::part::Look;
use crate::{Appearance, Color, Ink, TypeRole, Weight};

pub const SYSTEM_FONT: &str = ".SystemUIFont";
pub const MONO_FONT: &str = "Menlo";

pub fn rgba(color: Color) -> Rgba {
    let [r, g, b, a] = color.channels();
    Rgba { r, g, b, a }
}

pub fn hsla(color: Color) -> Hsla {
    rgba(color).into()
}

pub fn font_weight(weight: Weight) -> FontWeight {
    match weight {
        Weight::Regular => FontWeight::NORMAL,
        Weight::Medium => FontWeight::MEDIUM,
        Weight::Semibold => FontWeight::SEMIBOLD,
        Weight::Bold => FontWeight::BOLD,
    }
}

pub fn appearance_of(appearance: WindowAppearance) -> Appearance {
    match appearance {
        WindowAppearance::Dark | WindowAppearance::VibrantDark => Appearance::Dark,
        WindowAppearance::Light | WindowAppearance::VibrantLight => Appearance::Light,
    }
}

pub fn window_appearance(window: &Window) -> Appearance {
    crate::preference().resolve(appearance_of(window.appearance()))
}

pub trait KitStyled: Styled + Sized {
    fn kit_type(self, role: TypeRole) -> Self {
        let spec = role.spec();
        let family = if spec.mono { MONO_FONT } else { SYSTEM_FONT };
        self.font_family(family)
            .text_size(px(spec.size))
            .font_weight(font_weight(spec.weight))
    }

    fn ink(self, ink: Ink, appearance: Appearance) -> Self {
        self.text_color(hsla(ink.color(appearance)))
    }

    fn fill(self, ink: Ink, appearance: Appearance) -> Self {
        self.bg(hsla(ink.color(appearance)))
    }

    fn elide(self) -> Self {
        self.overflow_hidden().text_ellipsis().line_clamp(1)
    }

    fn focus_ring(self, a: Appearance) -> Self {
        self.shadow(focus_shadows(a))
    }

    fn look(mut self, look: &Look) -> Self {
        if let Some(fill) = look.fill {
            self = self.bg(hsla(fill));
        }
        if let Some(edge) = look.edge() {
            self = self.border(px(edge.width)).border_color(hsla(edge.color));
        }
        self.text_color(hsla(look.text)).opacity(look.opacity)
    }
}

impl<T: Styled> KitStyled for T {}

fn focus_shadows(a: Appearance) -> Vec<gpui::BoxShadow> {
    [(Ink::Accent, 3.0), (Ink::Window, 1.0)]
        .into_iter()
        .map(|(ink, width)| gpui::BoxShadow {
            color: hsla(ink.color(a)),
            offset: Default::default(),
            blur_radius: px(0.0),
            spread_radius: px(width),
        })
        .collect()
}

#[cfg(test)]
mod focus_tests {
    use super::*;

    #[test]
    fn focus_paints_contrasting_bands_outside_the_button() {
        for a in [Appearance::Light, Appearance::Dark] {
            let shadows = focus_shadows(a);
            assert_ne!(shadows[0].color, shadows[1].color);
            assert!(shadows[0].spread_radius > px(0.0));
            assert!(shadows[0].spread_radius > shadows[1].spread_radius);
            assert_eq!(shadows[0].color, hsla(Ink::Accent.color(a)));
        }
    }
}
