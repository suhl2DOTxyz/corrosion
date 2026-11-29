//! Main menu and pause menu.

use bevy::prelude::*;
use bevy::ui_widgets::Activate;

use crate::ui::{backdrop, menu_button, panel, text, theme};
use crate::{AppState, InGameMenu};

pub struct MenuPlugin;

impl Plugin for MenuPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(AppState::MainMenu), spawn_main_menu)
            .add_systems(OnEnter(InGameMenu::Paused), spawn_pause_menu)
            .add_systems(Update, toggle_pause.run_if(in_state(AppState::InGame)));
    }
}

/// Camera used while no game camera exists, so UI has something to render with.
#[derive(Component)]
pub struct MenuCamera;

fn spawn_main_menu(mut commands: Commands) {
    commands.spawn((Camera3d::default(), MenuCamera, DespawnOnExit(AppState::MainMenu)));
    commands
        .spawn((
            Node {
                width: percent(100),
                height: percent(100),
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::Center,
                padding: UiRect::left(px(120)),
                ..default()
            },
            BackgroundColor(Color::srgb(0.055, 0.052, 0.05)),
            DespawnOnExit(AppState::MainMenu),
        ))
        .with_children(|root| {
            root.spawn(text("CORROSION", 84.0, theme::ACCENT));
            root.spawn((
                text("SURVIVE  ·  GATHER  ·  BUILD  ·  ENDURE", 16.0, theme::TEXT_DIM),
                Node { margin: UiRect::bottom(px(48)), ..default() },
            ));
            root.spawn(menu_button("Play")).observe(
                |_: On<Activate>, mut next: ResMut<NextState<AppState>>| {
                    next.set(AppState::InGame);
                },
            );
            root.spawn(menu_button("Quit")).observe(|_: On<Activate>, mut exit: MessageWriter<AppExit>| {
                exit.write(AppExit::Success);
            });
            root.spawn((
                text(format!("v{}  ·  native Linux build", corrosion_shared::GAME_VERSION), 13.0, theme::TEXT_DIM),
                Node { position_type: PositionType::Absolute, bottom: px(18), left: px(24), ..default() },
            ));
        });
}

fn toggle_pause(
    keys: Res<ButtonInput<KeyCode>>,
    state: Res<State<InGameMenu>>,
    mut next: ResMut<NextState<InGameMenu>>,
) {
    if keys.just_pressed(KeyCode::Escape) {
        next.set(match state.get() {
            InGameMenu::None => InGameMenu::Paused,
            _ => InGameMenu::None,
        });
    }
}

fn spawn_pause_menu(mut commands: Commands) {
    commands.spawn((backdrop(), DespawnOnExit(InGameMenu::Paused))).with_children(|root| {
        root.spawn(panel()).with_children(|p| {
            p.spawn((text("PAUSED", 34.0, theme::ACCENT), Node { margin: UiRect::bottom(px(18)), ..default() }));
            p.spawn(menu_button("Resume")).observe(|_: On<Activate>, mut next: ResMut<NextState<InGameMenu>>| {
                next.set(InGameMenu::None);
            });
            p.spawn(menu_button("Quit to main menu")).observe(
                |_: On<Activate>, mut next: ResMut<NextState<AppState>>| {
                    next.set(AppState::MainMenu);
                },
            );
            p.spawn(menu_button("Quit game")).observe(|_: On<Activate>, mut exit: MessageWriter<AppExit>| {
                exit.write(AppExit::Success);
            });
        });
    });
}
