//! Item slot widget shared by the hotbar HUD and the inventory screen.

use bevy::prelude::*;
use corrosion_items::inventory::MAX_CONDITION;
use corrosion_items::{ContainerId, SlotRef};

use crate::game_state::LocalState;
use crate::icons::ItemIcons;
use crate::net::Data;
use crate::ui::{text, theme};

pub struct SlotsPlugin;

impl Plugin for SlotsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PostUpdate, refresh_slots.before(bevy::ui::UiSystems::Prepare));
    }
}

/// A UI node showing one inventory slot.
#[derive(Component, Clone, Copy, Debug)]
pub struct SlotView {
    pub slot: SlotRef,
    /// Highlight when this is the active hotbar slot.
    pub highlight_active: bool,
}

#[derive(Component)]
pub struct SlotIcon;

#[derive(Component)]
pub struct SlotCount;

#[derive(Component)]
pub struct SlotCondition;

pub const SLOT_PX: f32 = 62.0;

/// Spawns a slot widget. Returns the slot entity.
pub fn spawn_slot(parent: &mut ChildSpawnerCommands, slot: SlotRef, highlight_active: bool, label: Option<&str>) -> Entity {
    parent
        .spawn((
            SlotView { slot, highlight_active },
            Node {
                width: px(SLOT_PX),
                height: px(SLOT_PX),
                margin: UiRect::all(px(2)),
                border: UiRect::all(px(1)),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            BackgroundColor(Color::srgba(0.12, 0.115, 0.105, 0.78)),
            BorderColor::all(Color::srgba(0.35, 0.32, 0.28, 0.5)),
        ))
        .with_children(|s| {
            if let Some(l) = label {
                s.spawn((
                    text(l, 11.0, theme::TEXT_DIM),
                    Node { position_type: PositionType::Absolute, top: px(2), left: px(4), ..default() },
                    Pickable::IGNORE,
                ));
            }
            s.spawn((
                ImageNode::default(),
                Node { width: px(SLOT_PX - 10.0), height: px(SLOT_PX - 10.0), ..default() },
                UiTransform::default(),
                Visibility::Hidden,
                SlotIcon,
                Pickable::IGNORE,
            ));
            s.spawn((
                text("", 13.0, theme::TEXT),
                Node { position_type: PositionType::Absolute, bottom: px(2), right: px(4), ..default() },
                SlotCount,
                Pickable::IGNORE,
            ));
            s.spawn((
                Node { position_type: PositionType::Absolute, bottom: px(0), left: px(0), width: percent(0), height: px(3), ..default() },
                BackgroundColor(theme::GOOD),
                SlotCondition,
                Pickable::IGNORE,
            ));
        })
        .id()
}

fn refresh_slots(
    local: Option<Res<LocalState>>,
    structures: Option<Res<crate::structures::ClientStructures>>,
    data: Res<Data>,
    icons: Option<Res<ItemIcons>>,
    mut slots: Query<(Ref<SlotView>, &Children, &mut BorderColor, &mut BackgroundColor)>,
    mut parts: ParamSet<(
        Query<(&mut ImageNode, &mut Visibility), With<SlotIcon>>,
        Query<&mut Text, With<SlotCount>>,
        Query<(&mut Node, &mut BackgroundColor), (With<SlotCondition>, Without<SlotView>)>,
    )>,
) {
    let (Some(local), Some(icons)) = (local, icons) else { return };
    let changed = local.is_changed() || structures.as_ref().is_some_and(|s| s.is_changed());
    let open = structures.as_ref().and_then(|s| s.open_container.clone());
    for (view, children, mut border, mut bg) in &mut slots {
        if !changed && !view.is_added() {
            continue;
        }
        let stack = match view.slot.container {
            ContainerId::External(id) => open.as_ref().filter(|(o, _)| o.0 as u64 == id).and_then(|(_, inv)| inv.get(view.slot.index as usize)).copied(),
            _ => local.inventory.get(view.slot).copied(),
        };
        let active = view.highlight_active && view.slot.container == ContainerId::Hotbar && view.slot.index == local.active_slot as u16;
        border.set_all(if active { theme::ACCENT } else { Color::srgba(0.35, 0.32, 0.28, 0.5) });
        bg.0 = if active { Color::srgba(0.25, 0.17, 0.11, 0.85) } else { Color::srgba(0.12, 0.115, 0.105, 0.78) };
        for &child in children {
            if let Ok((mut img, mut vis)) = parts.p0().get_mut(child) {
                match stack {
                    Some(s) => {
                        img.image = icons.get(s.item);
                        *vis = Visibility::Inherited;
                    }
                    None => *vis = Visibility::Hidden,
                }
            }
            if let Ok(mut t) = parts.p1().get_mut(child) {
                t.0 = match stack {
                    Some(s) if s.count > 1 => format!("{}", s.count),
                    Some(s) if data.0.items.get(s.item).ranged.is_some() => format!("{}", s.ammo),
                    _ => String::new(),
                };
            }
            if let Ok((mut n, mut c)) = parts.p2().get_mut(child) {
                let durable = stack.is_some_and(|s| data.0.items.get(s.item).durable);
                let frac = stack.map_or(0.0, |s| s.condition as f32 / MAX_CONDITION as f32);
                n.width = if durable { percent(frac * 100.0) } else { percent(0) };
                c.0 = if frac > 0.5 {
                    theme::GOOD
                } else if frac > 0.2 {
                    Color::srgb(0.85, 0.65, 0.2)
                } else {
                    theme::BAD
                };
            }
        }
    }
}
