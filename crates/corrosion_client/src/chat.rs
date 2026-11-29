//! Chat input: Enter opens a text line, Enter sends, Escape cancels.

use bevy::input_focus::InputFocus;
use bevy::prelude::*;
use bevy::text::{EditableText, TextCursorStyle};
use bevy::ui_widgets::TextInput;
use bevy_renet::RenetClient;
use corrosion_network::ClientMessage;

use crate::net::send;
use crate::ui::theme;
use crate::{AppState, InGameMenu};

pub struct ChatPlugin;

impl Plugin for ChatPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, open_chat.run_if(in_state(InGameMenu::None)).run_if(in_state(AppState::InGame)))
            .add_systems(OnEnter(InGameMenu::Chat), spawn_chat_input)
            .add_systems(Update, submit_chat.run_if(in_state(InGameMenu::Chat)));
    }
}

#[derive(Component)]
struct ChatInput;

fn open_chat(keys: Res<ButtonInput<KeyCode>>, mut next: ResMut<NextState<InGameMenu>>) {
    if keys.just_pressed(KeyCode::Enter) || keys.just_pressed(KeyCode::Slash) {
        next.set(InGameMenu::Chat);
    }
}

fn spawn_chat_input(mut commands: Commands, mut focus: ResMut<InputFocus>, keys: Res<ButtonInput<KeyCode>>) {
    let initial = if keys.just_pressed(KeyCode::Slash) { "/" } else { "" };
    let input = commands
        .spawn((
            TextInput,
            EditableText { max_characters: Some(200), allow_newlines: false, ..EditableText::new(initial) },
            TextLayout::no_wrap(),
            TextFont { font_size: FontSize::Px(16.0), ..default() },
            TextColor(theme::TEXT),
            TextCursorStyle::default(),
            Node {
                position_type: PositionType::Absolute,
                left: px(20),
                bottom: px(90),
                width: px(520),
                height: px(30),
                padding: UiRect::axes(px(8), px(5)),
                border: UiRect::bottom(px(2)),
                ..default()
            },
            BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.6)),
            BorderColor::all(theme::ACCENT),
            ChatInput,
            DespawnOnExit(InGameMenu::Chat),
        ))
        .id();
    focus.set(input, bevy::input_focus::FocusCause::Navigated);
}

fn submit_chat(
    keys: Res<ButtonInput<KeyCode>>,
    input: Query<&EditableText, With<ChatInput>>,
    client: Option<ResMut<RenetClient>>,
    mut next: ResMut<NextState<InGameMenu>>,
    mut focus: ResMut<InputFocus>,
) {
    if keys.just_pressed(KeyCode::Enter) {
        if let (Ok(text), Some(mut c)) = (input.single(), client) {
            let msg = text.value().to_string();
            if !msg.trim().is_empty() {
                send(&mut c, &ClientMessage::Chat(msg.trim().to_string()));
            }
        }
        focus.clear();
        next.set(InGameMenu::None);
    }
}
