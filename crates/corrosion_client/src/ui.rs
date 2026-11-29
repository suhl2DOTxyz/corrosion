//! Shared UI theme and widgets: dark weathered panels with rust accents.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::Pressed;
use bevy::ui_widgets::Button;

pub mod theme {
    use bevy::prelude::Color;

    pub const BACKDROP: Color = Color::srgba(0.03, 0.03, 0.035, 0.82);
    pub const PANEL: Color = Color::srgba(0.09, 0.09, 0.085, 0.92);
    pub const PANEL_BORDER: Color = Color::srgba(0.32, 0.29, 0.25, 0.6);
    pub const BUTTON: Color = Color::srgba(0.14, 0.135, 0.125, 0.95);
    pub const BUTTON_HOVER: Color = Color::srgba(0.24, 0.17, 0.12, 0.98);
    pub const BUTTON_PRESS: Color = Color::srgba(0.42, 0.2, 0.09, 1.0);
    pub const ACCENT: Color = Color::srgb(0.78, 0.36, 0.14);
    pub const ACCENT_DIM: Color = Color::srgb(0.5, 0.26, 0.12);
    pub const TEXT: Color = Color::srgb(0.88, 0.85, 0.8);
    pub const TEXT_DIM: Color = Color::srgb(0.58, 0.55, 0.5);
    pub const GOOD: Color = Color::srgb(0.45, 0.68, 0.32);
    pub const BAD: Color = Color::srgb(0.78, 0.22, 0.16);
}

pub struct UiThemePlugin;

impl Plugin for UiThemePlugin {
    fn build(&self, app: &mut App) {
        // Replace Bevy's built-in font with Barlow Semi Condensed (SIL OFL 1.1),
        // compiled into the binary so the game needs no external font files.
        let mut fonts = app.world_mut().resource_mut::<Assets<Font>>();
        let _ = fonts.insert(AssetId::default(), Font::from_bytes(FONT_REGULAR.to_vec()));
        let _ = fonts.insert(BOLD_FONT.id(), Font::from_bytes(FONT_BOLD.to_vec()));
        app.add_systems(Update, style_buttons);
    }
}

const FONT_REGULAR: &[u8] = include_bytes!("../../../assets/fonts/BarlowSemiCondensed-Medium.ttf");
const FONT_BOLD: &[u8] = include_bytes!("../../../assets/fonts/BarlowSemiCondensed-Bold.ttf");

/// Handle of the bold UI font (used for titles and headings).
pub const BOLD_FONT: Handle<Font> = bevy::asset::uuid_handle!("6d0f8a52-3c1e-4b57-9a2e-c0bba5e7d001");

/// Marker for buttons styled by the theme.
#[derive(Component, Default)]
pub struct ThemedButton {
    pub selected: bool,
}

/// A text node; sizes of 18 px and up use the bold face.
pub fn text(value: impl Into<String>, size: f32, color: Color) -> impl Bundle {
    let font = if size >= 18.0 { BOLD_FONT.into() } else { Default::default() };
    (Text::new(value), TextFont { font, font_size: FontSize::Px(size), ..default() }, TextColor(color))
}

/// A wide menu button with a label. Attach behaviour with `.observe(|_: On<Activate>| ...)`.
pub fn menu_button(label: &str) -> impl Bundle {
    (
        Button,
        ThemedButton::default(),
        Hovered::default(),
        Node {
            width: px(300),
            height: px(46),
            margin: UiRect::vertical(px(4)),
            padding: UiRect::horizontal(px(18)),
            justify_content: JustifyContent::FlexStart,
            align_items: AlignItems::Center,
            border: UiRect::left(px(3)),
            ..default()
        },
        BackgroundColor(theme::BUTTON),
        BorderColor::all(theme::ACCENT_DIM),
        children![text(label.to_uppercase(), 19.0, theme::TEXT)],
    )
}

/// A small square-ish button (for option selectors).
pub fn small_button(label: &str) -> impl Bundle {
    (
        Button,
        ThemedButton::default(),
        Hovered::default(),
        Node {
            min_width: px(36),
            height: px(32),
            padding: UiRect::horizontal(px(10)),
            margin: UiRect::horizontal(px(3)),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            border: UiRect::bottom(px(2)),
            ..default()
        },
        BackgroundColor(theme::BUTTON),
        BorderColor::all(theme::ACCENT_DIM),
        children![text(label, 16.0, theme::TEXT)],
    )
}

fn style_buttons(
    mut q: Query<(&Hovered, Has<Pressed>, &ThemedButton, &mut BackgroundColor, &mut BorderColor), With<Button>>,
) {
    for (hovered, pressed, themed, mut bg, mut border) in &mut q {
        let (b, e) = if pressed {
            (theme::BUTTON_PRESS, theme::ACCENT)
        } else if hovered.get() || themed.selected {
            (theme::BUTTON_HOVER, theme::ACCENT)
        } else {
            (theme::BUTTON, theme::ACCENT_DIM)
        };
        if bg.0 != b {
            bg.0 = b;
        }
        border.set_all(e);
    }
}

/// Full-screen dark backdrop container.
pub fn backdrop() -> impl Bundle {
    (
        Node {
            width: percent(100),
            height: percent(100),
            position_type: PositionType::Absolute,
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        },
        BackgroundColor(theme::BACKDROP),
        GlobalZIndex(50),
    )
}

/// A bordered panel with vertical layout.
pub fn panel() -> impl Bundle {
    (
        Node {
            flex_direction: FlexDirection::Column,
            padding: UiRect::all(px(24)),
            border: UiRect::all(px(1)),
            ..default()
        },
        BackgroundColor(theme::PANEL),
        BorderColor::all(theme::PANEL_BORDER),
    )
}
