//! Container screen (storage boxes, campfires, furnaces): the container's
//! slots next to the player's inventory, with drag & drop between them.

use bevy::prelude::*;
use bevy::ui_widgets::Activate;
use bevy_renet::RenetClient;
use corrosion_gameplay::deployables::DeployableKind;
use corrosion_items::inventory::MAIN_SLOTS;
use corrosion_items::{ContainerId, SlotRef};
use corrosion_network::ClientMessage;

use crate::InGameMenu;
use crate::inventory_ui::make_interactive;
use crate::net::send;
use crate::slots::spawn_slot;
use crate::structures::ClientStructures;
use crate::ui::{menu_button, text, theme};

pub struct ContainerUiPlugin;

impl Plugin for ContainerUiPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(InGameMenu::Container), spawn_container_ui)
            .add_systems(OnExit(InGameMenu::Container), close_container)
            .add_systems(Update, update_fire_status.run_if(in_state(InGameMenu::Container)));
    }
}

#[derive(Component)]
struct FireStatus;

fn column() -> impl Bundle {
    (
        Node { flex_direction: FlexDirection::Column, padding: UiRect::all(px(14)), border: UiRect::all(px(1)), ..default() },
        BackgroundColor(theme::PANEL),
        BorderColor::all(theme::PANEL_BORDER),
    )
}

fn spawn_container_ui(mut commands: Commands, structures: Res<ClientStructures>) {
    let Some((id, inv)) = structures.open_container.clone() else { return };
    let kind = structures.deployables.get(&id).map(|d| d.kind);
    let title = kind.map_or("CONTAINER".to_string(), |k| k.label().to_uppercase());
    let ext = ContainerId::External(id.0 as u64);
    let mut slots = Vec::new();
    commands
        .spawn((
            Node {
                width: percent(100),
                height: percent(100),
                position_type: PositionType::Absolute,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                column_gap: px(12),
                ..default()
            },
            BackgroundColor(Color::srgba(0.02, 0.02, 0.02, 0.55)),
            GlobalZIndex(40),
            DespawnOnExit(InGameMenu::Container),
        ))
        .observe(|mut ev: On<bevy::picking::events::PointerDragDrop>| ev.propagate(false))
        .with_children(|root| {
            root.spawn(column()).with_children(|c| {
                c.spawn((text(title, 18.0, theme::ACCENT), Node { margin: UiRect::bottom(px(8)), ..default() }));
                c.spawn(Node { display: Display::Grid, grid_template_columns: RepeatedGridTrack::auto(6), ..default() }).with_children(|g| {
                    for i in 0..inv.len() {
                        slots.push(spawn_slot(g, SlotRef::new(ext, i), false, None));
                    }
                });
                if kind.is_some_and(|k| k.burns()) {
                    c.spawn((text("", 14.0, theme::TEXT), FireStatus, Node { margin: UiRect::vertical(px(8)), ..default() }));
                    c.spawn(menu_button("Light / extinguish")).observe(move |_: On<Activate>, client: Option<ResMut<RenetClient>>| {
                        if let Some(mut cl) = client {
                            send(&mut cl, &ClientMessage::ToggleBurning { id });
                        }
                    });
                    let hint = if kind == Some(DeployableKind::Furnace) {
                        "Add wood as fuel and metal or sulfur ore to smelt."
                    } else {
                        "Add wood as fuel and raw meat to cook. Fires keep you warm."
                    };
                    c.spawn(text(hint, 13.0, theme::TEXT_DIM));
                }
            });
            root.spawn(column()).with_children(|c| {
                c.spawn((text("INVENTORY", 16.0, theme::ACCENT), Node { margin: UiRect::bottom(px(8)), ..default() }));
                c.spawn(Node { display: Display::Grid, grid_template_columns: RepeatedGridTrack::auto(6), ..default() }).with_children(|g| {
                    for i in 0..MAIN_SLOTS {
                        slots.push(spawn_slot(g, SlotRef::new(ContainerId::Main, i), false, None));
                    }
                });
                c.spawn((text("HOTBAR", 16.0, theme::ACCENT), Node { margin: UiRect::vertical(px(8)), ..default() }));
                c.spawn(Node { flex_direction: FlexDirection::Row, ..default() }).with_children(|row| {
                    for i in 0..6 {
                        slots.push(spawn_slot(row, SlotRef::new(ContainerId::Hotbar, i), true, Some(&format!("{}", i + 1))));
                    }
                });
            });
        });
    for s in slots {
        make_interactive(&mut commands, s);
    }
    commands.spawn((
        text("Drag between panels to move  ·  Shift-click: quick move  ·  Esc: close", 13.0, theme::TEXT_DIM),
        Node { position_type: PositionType::Absolute, bottom: px(14), width: percent(100), justify_content: JustifyContent::Center, ..default() },
        GlobalZIndex(41),
        Pickable::IGNORE,
        DespawnOnExit(InGameMenu::Container),
    ));
}

fn update_fire_status(structures: Res<ClientStructures>, mut q: Query<&mut Text, With<FireStatus>>) {
    let Some((id, _)) = &structures.open_container else { return };
    let Ok(mut t) = q.single_mut() else { return };
    let lit = structures.deployables.get(id).is_some_and(|d| d.active);
    t.0 = if lit { "Burning".into() } else { "Not lit".into() };
}

fn close_container(mut structures: ResMut<ClientStructures>, client: Option<ResMut<RenetClient>>) {
    structures.open_container = None;
    if let Some(mut c) = client {
        send(&mut c, &ClientMessage::CloseContainer);
    }
}
