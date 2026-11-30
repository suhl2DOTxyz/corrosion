//! Main menu, connect screen, connecting screen, pause menu and death screen.

use bevy::input_focus::InputFocus;
use bevy::prelude::*;
use bevy::text::{EditableText, TextCursorStyle};
use bevy::ui_widgets::{Activate, TextInput};
use bevy_renet::RenetClient;
use corrosion_network::ClientMessage;

use crate::game_state::LocalState;
use crate::net::{ConnectTarget, MenuMessage, PendingConnect, Session};
use crate::settings::{ClientSettings, sanitize_name};
use crate::ui::{backdrop, menu_button, panel, text, theme};
use crate::{AppState, InGameMenu};

pub struct MenuPlugin;

impl Plugin for MenuPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<LastServerAddress>()
            .add_systems(OnEnter(AppState::MainMenu), spawn_main_menu)
            .add_systems(OnEnter(AppState::Connecting), spawn_connecting_screen)
            .add_systems(OnEnter(InGameMenu::Paused), spawn_pause_menu)
            .add_systems(OnEnter(InGameMenu::Dead), spawn_death_screen)
            .add_systems(Update, toggle_pause.run_if(in_state(AppState::InGame)))
            .add_systems(Update, submit_connect_on_enter.run_if(in_state(AppState::MainMenu)));
    }
}

/// PNG of the game icon, embedded so the menu never depends on asset files.
pub const ICON_PNG: &[u8] = include_bytes!("../../../assets/icon/corrosion-256.png");

pub fn decode_icon() -> Result<Image, String> {
    use bevy::asset::RenderAssetUsages;
    use bevy::image::{CompressedImageFormats, ImageSampler, ImageType};
    Image::from_buffer(ICON_PNG, ImageType::Extension("png"), CompressedImageFormats::NONE, true, ImageSampler::linear(), RenderAssetUsages::RENDER_WORLD)
        .map_err(|e| e.to_string())
}

/// Camera used while no game camera exists, so UI has something to render with.
#[derive(Component)]
pub struct MenuCamera;

#[derive(Resource)]
pub(crate) struct LastServerAddress(String);

impl Default for LastServerAddress {
    fn default() -> Self {
        Self(format!("127.0.0.1:{}", corrosion_network::DEFAULT_PORT))
    }
}

#[derive(Component)]
struct ConnectPanel;

#[derive(Component)]
pub(crate) struct AddressInput;

#[derive(Component)]
pub(crate) struct NameInput;

fn text_input(value: &str, width: f32) -> impl Bundle {
    (
        TextInput,
        EditableText { max_characters: Some(64), allow_newlines: false, ..EditableText::new(value) },
        TextLayout::no_wrap(),
        TextFont { font_size: FontSize::Px(18.0), ..default() },
        TextColor(theme::TEXT),
        TextCursorStyle::default(),
        Node {
            width: px(width),
            height: px(34),
            padding: UiRect::axes(px(10), px(6)),
            border: UiRect::bottom(px(2)),
            margin: UiRect::bottom(px(10)),
            ..default()
        },
        BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.45)),
        BorderColor::all(theme::ACCENT_DIM),
    )
}

fn spawn_main_menu(
    mut commands: Commands,
    message: Res<MenuMessage>,
    settings: Res<ClientSettings>,
    last: Res<LastServerAddress>,
    mut images: ResMut<Assets<Image>>,
    mut icon: Local<Option<Handle<Image>>>,
) {
    // The initial menu is spawned before any startup system runs, so decode here.
    if icon.is_none() {
        match decode_icon() {
            Ok(img) => *icon = Some(images.add(img)),
            Err(e) => warn!("Could not decode the game icon: {e}"),
        }
    }
    let icon = icon.clone();
    commands.spawn((Camera3d::default(), MenuCamera, DespawnOnExit(AppState::MainMenu)));
    commands
        .spawn((
            Node {
                width: percent(100),
                height: percent(100),
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::Center,
                padding: UiRect::left(px(120)),
                column_gap: px(80),
                ..default()
            },
            BackgroundColor(Color::srgb(0.055, 0.052, 0.05)),
            DespawnOnExit(AppState::MainMenu),
        ))
        .with_children(|root| {
            root.spawn(Node { flex_direction: FlexDirection::Column, ..default() }).with_children(|col| {
                if let Some(icon) = &icon {
                    col.spawn((ImageNode::new(icon.clone()), Node { width: px(120), height: px(120), margin: UiRect::bottom(px(8)), ..default() }));
                }
                col.spawn(text("CORROSION", 84.0, theme::ACCENT));
                col.spawn((
                    text("SURVIVE  ·  GATHER  ·  BUILD  ·  ENDURE", 16.0, theme::TEXT_DIM),
                    Node { margin: UiRect::bottom(px(48)), ..default() },
                ));
                col.spawn(menu_button("Play")).observe(|_: On<Activate>, mut commands: Commands, mut next: ResMut<NextState<AppState>>| {
                    commands.insert_resource(PendingConnect(ConnectTarget::SinglePlayer));
                    next.set(AppState::Connecting);
                });
                col.spawn(menu_button("Connect to server")).observe(|_: On<Activate>, mut panel: Query<&mut Node, With<ConnectPanel>>| {
                    for mut n in &mut panel {
                        n.display = if n.display == Display::None { Display::Flex } else { Display::None };
                    }
                });
                col.spawn(menu_button("Settings")).observe(
                    |_: On<Activate>, mut open: ResMut<crate::settings_menu::SettingsOpen>| {
                        open.0 = true;
                    },
                );
                col.spawn(menu_button("Quit")).observe(|_: On<Activate>, mut exit: MessageWriter<AppExit>| {
                    exit.write(AppExit::Success);
                });
                if let Some(msg) = &message.0 {
                    col.spawn((text(msg.clone(), 16.0, theme::BAD), Node { margin: UiRect::top(px(24)), max_width: px(520), ..default() }));
                }
            });

            // Direct-connect panel (hidden until "Connect to server" is pressed).
            root.spawn((
                ConnectPanel,
                Node {
                    // `corrosion --servers` opens straight into the server list.
                    display: if std::env::args().any(|a| a == "--servers") { Display::Flex } else { Display::None },
                    flex_direction: FlexDirection::Column,
                    padding: UiRect::all(px(24)),
                    border: UiRect::all(px(1)),
                    ..default()
                },
                BackgroundColor(theme::PANEL),
                BorderColor::all(theme::PANEL_BORDER),
            ))
                .with_children(|p| {
                    p.spawn((text("DIRECT CONNECT", 24.0, theme::ACCENT), Node { margin: UiRect::bottom(px(16)), ..default() }));
                    p.spawn(text("Player name", 14.0, theme::TEXT_DIM));
                    p.spawn((text_input(&settings.player.name, 320.0), NameInput));
                    p.spawn(text("Server address (host:port) or EOS join code", 14.0, theme::TEXT_DIM));
                    p.spawn((text_input(&last.0, 320.0), AddressInput));
                    p.spawn(menu_button("Connect")).observe(
                        |_: On<Activate>,
                         mut commands: Commands,
                         addr: Query<&EditableText, With<AddressInput>>,
                         name: Query<&EditableText, (With<NameInput>, Without<AddressInput>)>,
                         mut settings: ResMut<ClientSettings>,
                         mut last: ResMut<LastServerAddress>,
                         mut next: ResMut<NextState<AppState>>| {
                            start_remote(&mut commands, &addr, &name, &mut settings, &mut last, &mut next);
                        },
                    );
                    p.spawn((text("SERVERS ON YOUR NETWORK AND RECENT", 14.0, theme::TEXT_DIM), Node { margin: UiRect::top(px(18)), ..default() }));
                    p.spawn((
                        crate::browser::BrowserList,
                        Node { flex_direction: FlexDirection::Column, row_gap: px(4), margin: UiRect::top(px(6)), min_height: px(40), ..default() },
                    ))
                    .with_children(|l| {
                        l.spawn(text("Searching…", 14.0, theme::TEXT_DIM));
                    });
                });
        });
    commands.spawn((
        text(format!("v{}  ·  native Linux build  ·  AGPL-3.0", corrosion_shared::GAME_VERSION), 13.0, theme::TEXT_DIM),
        Node { position_type: PositionType::Absolute, bottom: px(18), left: px(24), ..default() },
        DespawnOnExit(AppState::MainMenu),
    ));
}

fn start_remote(
    commands: &mut Commands,
    addr: &Query<&EditableText, With<AddressInput>>,
    name: &Query<&EditableText, (With<NameInput>, Without<AddressInput>)>,
    settings: &mut ClientSettings,
    last: &mut LastServerAddress,
    next: &mut NextState<AppState>,
) {
    let Ok(a) = addr.single() else { return };
    let address = a.value().to_string().trim().to_string();
    connect_to(commands, address, name, settings, last, next);
}

/// Saves the typed player name and connects to `address` (also used by the server list).
pub(crate) fn connect_to(
    commands: &mut Commands,
    address: String,
    name: &Query<&EditableText, (With<NameInput>, Without<AddressInput>)>,
    settings: &mut ClientSettings,
    last: &mut LastServerAddress,
    next: &mut NextState<AppState>,
) {
    if address.is_empty() {
        return;
    }
    if let Ok(n) = name.single() {
        let new_name = sanitize_name(&n.value().to_string());
        if new_name != settings.player.name {
            settings.player.name = new_name;
            if let Err(e) = settings.save() {
                warn!("Could not save settings: {e}");
            }
        }
    }
    last.0 = address.clone();
    commands.insert_resource(PendingConnect(ConnectTarget::Remote(address)));
    next.set(AppState::Connecting);
}

/// Pressing Enter in the address field connects.
fn submit_connect_on_enter(
    keys: Res<ButtonInput<KeyCode>>,
    focus: Res<InputFocus>,
    mut commands: Commands,
    addr: Query<&EditableText, With<AddressInput>>,
    name: Query<&EditableText, (With<NameInput>, Without<AddressInput>)>,
    addr_entities: Query<Entity, With<AddressInput>>,
    mut settings: ResMut<ClientSettings>,
    mut last: ResMut<LastServerAddress>,
    mut next: ResMut<NextState<AppState>>,
) {
    if keys.just_pressed(KeyCode::Enter) && focus.get().is_some_and(|f| addr_entities.contains(f)) {
        start_remote(&mut commands, &addr, &name, &mut settings, &mut last, &mut next);
    }
}

fn spawn_connecting_screen(mut commands: Commands) {
    commands.spawn((Camera3d::default(), MenuCamera, DespawnOnExit(AppState::Connecting)));
    commands
        .spawn((
            Node {
                width: percent(100),
                height: percent(100),
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                row_gap: px(18),
                ..default()
            },
            BackgroundColor(Color::srgb(0.055, 0.052, 0.05)),
            DespawnOnExit(AppState::Connecting),
        ))
        .with_children(|root| {
            root.spawn(text("CONNECTING", 34.0, theme::ACCENT));
            root.spawn(text("Waking up on a cold beach...", 16.0, theme::TEXT_DIM));
            root.spawn(menu_button("Cancel")).observe(|_: On<Activate>, mut next: ResMut<NextState<AppState>>| {
                next.set(AppState::MainMenu);
            });
        });
}

fn toggle_pause(
    keys: Res<ButtonInput<KeyCode>>,
    state: Res<State<InGameMenu>>,
    mut next: ResMut<NextState<InGameMenu>>,
    mut settings_open: ResMut<crate::settings_menu::SettingsOpen>,
) {
    if keys.just_pressed(KeyCode::Escape) && settings_open.0 {
        settings_open.0 = false;
        return;
    }
    if keys.just_pressed(KeyCode::Escape) {
        match state.get() {
            InGameMenu::None => next.set(InGameMenu::Paused),
            InGameMenu::Paused | InGameMenu::Inventory | InGameMenu::Container | InGameMenu::BuildMenu | InGameMenu::Hammer | InGameMenu::Chat | InGameMenu::Trade | InGameMenu::Map => {
                next.set(InGameMenu::None)
            }
            InGameMenu::Dead => {}
        }
    }
}

fn spawn_pause_menu(mut commands: Commands, session: Option<Res<Session>>) {
    let single = session.is_some_and(|s| s.is_single_player());
    commands.spawn((backdrop(), DespawnOnExit(InGameMenu::Paused))).with_children(|root| {
        root.spawn(panel()).with_children(|p| {
            p.spawn((text("PAUSED", 34.0, theme::ACCENT), Node { margin: UiRect::bottom(px(18)), ..default() }));
            // Hosting over EOS: show the code friends need.
            let eos = corrosion_eos::status();
            if let corrosion_eos::SessionState::Hosting { peers } = eos.session {
                let line = match eos.login {
                    corrosion_eos::LoginState::Ready { code } => {
                        format!("EOS join code: {}  ·  {peers} connected", corrosion_eos::pretty_join_code(&code))
                    }
                    corrosion_eos::LoginState::Failed(e) => format!("EOS unavailable: {e}"),
                    _ => "Connecting to EOS…".to_string(),
                };
                p.spawn((text(&line, 14.0, theme::TEXT_DIM), Node { margin: UiRect::bottom(px(12)), ..default() }));
            }
            p.spawn(menu_button("Resume")).observe(|_: On<Activate>, mut next: ResMut<NextState<InGameMenu>>| {
                next.set(InGameMenu::None);
            });
            p.spawn(menu_button("Settings")).observe(|_: On<Activate>, mut open: ResMut<crate::settings_menu::SettingsOpen>| {
                open.0 = true;
            });
            p.spawn(menu_button(if single { "Save and quit to menu" } else { "Disconnect" })).observe(
                |_: On<Activate>, mut next: ResMut<NextState<AppState>>| {
                    next.set(AppState::MainMenu);
                },
            );
            p.spawn(menu_button("Quit game")).observe(|_: On<Activate>, mut next: ResMut<NextState<AppState>>, mut quit: ResMut<crate::QuitAfterMenu>| {
                // Leave the session first so a single-player world is saved.
                quit.0 = true;
                next.set(AppState::MainMenu);
            });
        });
    });
}

fn spawn_death_screen(mut commands: Commands, local: Res<LocalState>, structures: Res<crate::structures::ClientStructures>) {
    let bags = structures.bags.clone();
    let cause = local.dead.clone().unwrap_or_else(|| "You died".into());
    commands
        .spawn((
            Node {
                width: percent(100),
                height: percent(100),
                position_type: PositionType::Absolute,
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                row_gap: px(14),
                ..default()
            },
            BackgroundColor(Color::srgba(0.12, 0.02, 0.01, 0.78)),
            GlobalZIndex(60),
            DespawnOnExit(InGameMenu::Dead),
        ))
        .with_children(|root| {
            root.spawn(text("YOU DIED", 64.0, theme::BAD));
            root.spawn((text(cause, 18.0, theme::TEXT), Node { margin: UiRect::bottom(px(24)), ..default() }));
            root.spawn(menu_button("Respawn on a beach")).observe(|_: On<Activate>, client: Option<ResMut<RenetClient>>| {
                if let Some(mut c) = client {
                    crate::net::send(&mut c, &ClientMessage::Respawn { bag: None });
                }
            });
            for (i, (id, pos)) in bags.into_iter().enumerate() {
                let label = format!("Sleeping bag {}  ({:.0}, {:.0})", i + 1, pos.x, pos.z);
                root.spawn(menu_button(&label)).observe(move |_: On<Activate>, client: Option<ResMut<RenetClient>>| {
                    if let Some(mut c) = client {
                        crate::net::send(&mut c, &ClientMessage::Respawn { bag: Some(id) });
                    }
                });
            }
            root.spawn(menu_button("Quit to menu")).observe(|_: On<Activate>, mut next: ResMut<NextState<AppState>>| {
                next.set(AppState::MainMenu);
            });
        });
}

#[cfg(test)]
mod icon_tests {
    #[test]
    fn embedded_icon_decodes() {
        let img = super::decode_icon().unwrap();
        assert_eq!(img.texture_descriptor.size.width, 256);
        assert_eq!(img.texture_descriptor.size.height, 256);
    }
}
