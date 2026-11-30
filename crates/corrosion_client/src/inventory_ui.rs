//! Inventory, equipment and crafting screen (toggled with the inventory key).
//!
//! Every action is sent to the server, which validates it and replies with
//! the authoritative inventory.

use bevy::picking::events::{PointerClick, PointerDrag, PointerDragDrop, PointerDragEnd, PointerOut, PointerOver};
use bevy::picking::pointer::PointerButton;
use bevy::prelude::*;
use bevy::ui_widgets::{Activate, Button};
use bevy_renet::RenetClient;
use corrosion_items::inventory::{MAIN_SLOTS, MAX_CONDITION};
use corrosion_items::{ContainerId, CraftQueue, ItemCategory, RecipeId, SlotRef, WearSlot};
use corrosion_network::{ClientMessage, InventoryAction};

use crate::game_state::LocalState;
use crate::icons::ItemIcons;
use crate::keys::{Action, Keybinds};
use crate::net::{Data, send};
use crate::slots::{SlotIcon, SlotView, spawn_slot};
use crate::ui::{ThemedButton, small_button, text, theme};
use crate::{AppState, InGameMenu};

pub struct InventoryUiPlugin;

impl Plugin for InventoryUiPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<HoveredSlot>()
            .init_resource::<SelectedRecipe>()
            .add_systems(Update, toggle_inventory.run_if(in_state(AppState::InGame)))
            .add_systems(OnEnter(InGameMenu::Inventory), spawn_inventory)
            .add_systems(
                Update,
                (update_details, update_recipe_list, update_recipe_details, update_queue, update_equipment_stats)
                    .run_if(in_state(InGameMenu::Inventory)),
            );
    }
}

#[derive(Resource, Default)]
struct HoveredSlot(Option<SlotRef>);

#[derive(Resource, Default)]
struct SelectedRecipe(Option<RecipeId>);

#[derive(Component)]
struct DetailsText;

#[derive(Component)]
struct RecipeList;

#[derive(Component)]
struct RecipeRow(RecipeId);

#[derive(Component)]
struct RecipeDetails;

#[derive(Component)]
struct QueueList;

#[derive(Component)]
struct EquipmentStats;

fn toggle_inventory(
    keys: Res<ButtonInput<KeyCode>>,
    binds: Res<Keybinds>,
    state: Res<State<InGameMenu>>,
    mut next: ResMut<NextState<InGameMenu>>,
) {
    if binds.just_pressed(Action::Inventory, &keys) {
        match state.get() {
            InGameMenu::None => next.set(InGameMenu::Inventory),
            InGameMenu::Inventory => next.set(InGameMenu::None),
            _ => {}
        }
    }
}

fn header(parent: &mut ChildSpawnerCommands, title: &str) {
    parent.spawn((text(title, 16.0, theme::ACCENT), Node { margin: UiRect::new(px(2), px(0), px(4), px(8)), ..default() }));
}

fn column() -> impl Bundle {
    (
        Node { flex_direction: FlexDirection::Column, padding: UiRect::all(px(14)), border: UiRect::all(px(1)), ..default() },
        BackgroundColor(theme::PANEL),
        BorderColor::all(theme::PANEL_BORDER),
    )
}

/// Adds drag/drop/click behaviour to a slot entity.
pub(crate) fn make_interactive(commands: &mut Commands, slot_entity: Entity) {
    commands
        .entity(slot_entity)
        .observe(|ev: On<PointerOver>, views: Query<&SlotView>, mut hovered: ResMut<HoveredSlot>| {
            if let Ok(v) = views.get(ev.event_target()) {
                hovered.0 = Some(v.slot);
            }
        })
        .observe(|ev: On<PointerOut>, views: Query<&SlotView>, mut hovered: ResMut<HoveredSlot>| {
            if let Ok(v) = views.get(ev.event_target())
                && hovered.0 == Some(v.slot)
            {
                hovered.0 = None;
            }
        })
        .observe(|ev: On<PointerDrag>, children: Query<&Children>, mut icons: Query<&mut UiTransform, With<SlotIcon>>| {
            if ev.button != PointerButton::Primary {
                return;
            }
            if let Ok(ch) = children.get(ev.event_target()) {
                for &c in ch {
                    if let Ok(mut t) = icons.get_mut(c) {
                        t.translation = Val2::px(ev.distance.x, ev.distance.y);
                    }
                }
            }
        })
        .observe(|ev: On<PointerDragEnd>, children: Query<&Children>, mut icons: Query<&mut UiTransform, With<SlotIcon>>| {
            if let Ok(ch) = children.get(ev.event_target()) {
                for &c in ch {
                    if let Ok(mut t) = icons.get_mut(c) {
                        t.translation = Val2::ZERO;
                    }
                }
            }
        })
        .observe(
            |mut ev: On<PointerDragDrop>,
             views: Query<&SlotView>,
             keys: Res<ButtonInput<KeyCode>>,
             local: Res<LocalState>,
             structures: Res<crate::structures::ClientStructures>,
             client: Option<ResMut<RenetClient>>| {
                ev.propagate(false);
                if ev.button != PointerButton::Primary {
                    return;
                }
                let (Ok(to), Ok(from)) = (views.get(ev.event_target()), views.get(ev.dropped)) else { return };
                let stack = match from.slot.container {
                    ContainerId::External(_) => structures.open_container.as_ref().and_then(|(_, inv)| inv.get(from.slot.index as usize)),
                    _ => local.inventory.get(from.slot),
                };
                let Some(stack) = stack else { return };
                let half = keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight);
                let amount = if half && stack.count > 1 { Some(stack.count / 2) } else { None };
                if let Some(mut c) = client {
                    send(&mut c, &ClientMessage::Inventory(InventoryAction::Move { from: from.slot, to: to.slot, amount }));
                }
            },
        )
        .observe(
            |ev: On<PointerClick>,
             views: Query<&SlotView>,
             keys: Res<ButtonInput<KeyCode>>,
             local: Res<LocalState>,
             structures: Res<crate::structures::ClientStructures>,
             client: Option<ResMut<RenetClient>>| {
                let Ok(view) = views.get(ev.event_target()) else { return };
                let open = structures.open_container.as_ref();
                let stack = match view.slot.container {
                    ContainerId::External(_) => open.and_then(|(_, inv)| inv.get(view.slot.index as usize)).copied(),
                    _ => local.inventory.get(view.slot).copied(),
                };
                let Some(stack) = stack else { return };
                let Some(mut c) = client else { return };
                let shift = keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight);
                let ctrl = keys.pressed(KeyCode::ControlLeft) || keys.pressed(KeyCode::ControlRight);
                // With a container open, shift-click moves between it and the inventory.
                if shift
                    && ev.button == PointerButton::Primary
                    && let Some((id, inv)) = open
                {
                    let ext = ContainerId::External(id.0 as u64);
                    let to = if view.slot.container == ext {
                        local.inventory.main.slots.iter().position(Option::is_none).map(|i| SlotRef::new(ContainerId::Main, i))
                    } else {
                        inv.slots
                            .iter()
                            .position(|s| s.is_some_and(|s| s.item == stack.item))
                            .or_else(|| inv.slots.iter().position(Option::is_none))
                            .map(|i| SlotRef::new(ext, i))
                    };
                    if let Some(to) = to {
                        send(&mut c, &ClientMessage::Inventory(InventoryAction::Move { from: view.slot, to, amount: None }));
                    }
                    return;
                }
                let action = match ev.button {
                    PointerButton::Secondary if matches!(view.slot.container, ContainerId::External(_)) => None,
                    PointerButton::Secondary => Some(InventoryAction::Use(view.slot)),
                    PointerButton::Middle => Some(InventoryAction::Split(view.slot)),
                    PointerButton::Primary if ctrl => Some(InventoryAction::Split(view.slot)),
                    PointerButton::Primary if shift => quick_move_target(&local, view.slot).map(|to| InventoryAction::Move { from: view.slot, to, amount: None }),
                    _ => None,
                };
                let _ = stack;
                if let Some(a) = action {
                    send(&mut c, &ClientMessage::Inventory(a));
                }
            },
        );
}

/// Where shift-click sends an item: hotbar <-> main, wear -> main.
fn quick_move_target(local: &LocalState, from: SlotRef) -> Option<SlotRef> {
    let inv = &local.inventory;
    let (target, container) = match from.container {
        ContainerId::Hotbar => (&inv.main, ContainerId::Main),
        ContainerId::Main | ContainerId::Wear => (&inv.hotbar, ContainerId::Hotbar),
        ContainerId::External(_) => return None,
    };
    let stack = inv.get(from)?;
    // Prefer merging into an existing stack of the same item, then an empty slot.
    let idx = target
        .slots
        .iter()
        .position(|s| s.is_some_and(|s| s.item == stack.item))
        .or_else(|| target.slots.iter().position(Option::is_none))
        .or_else(|| if from.container == ContainerId::Wear { inv.main.slots.iter().position(Option::is_none) } else { None });
    let container = if from.container == ContainerId::Wear && target.slots.iter().all(Option::is_some) { ContainerId::Main } else { container };
    idx.map(|i| SlotRef::new(container, i))
}

fn spawn_inventory(mut commands: Commands, mut selected: ResMut<SelectedRecipe>, mut hovered: ResMut<HoveredSlot>) {
    hovered.0 = None;
    let _ = &mut selected;
    let mut slot_entities = Vec::new();
    let root = commands
        .spawn((
            Node {
                width: percent(100),
                height: percent(100),
                position_type: PositionType::Absolute,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                column_gap: px(12),
                padding: UiRect::bottom(px(40)),
                ..default()
            },
            BackgroundColor(Color::srgba(0.02, 0.02, 0.02, 0.55)),
            GlobalZIndex(40),
            DespawnOnExit(InGameMenu::Inventory),
        ))
        .observe(|mut ev: On<PointerDragDrop>, views: Query<&SlotView>, local: Res<LocalState>, client: Option<ResMut<RenetClient>>| {
            // Dropped outside every panel: throw the stack on the ground.
            ev.propagate(false);
            let Ok(from) = views.get(ev.dropped) else { return };
            let Some(stack) = local.inventory.get(from.slot) else { return };
            if let Some(mut c) = client {
                send(&mut c, &ClientMessage::Inventory(InventoryAction::Drop { slot: from.slot, amount: stack.count }));
            }
        })
        .id();

    commands.entity(root).with_children(|root| {
        // Equipment.
        root.spawn(column())
            .observe(|mut ev: On<PointerDragDrop>| ev.propagate(false))
            .with_children(|c| {
                header(c, "EQUIPMENT");
                for ws in WearSlot::ORDER {
                    c.spawn(Node { flex_direction: FlexDirection::Row, align_items: AlignItems::Center, ..default() }).with_children(|row| {
                        slot_entities.push(spawn_slot(row, SlotRef::new(ContainerId::Wear, ws.index()), false, None));
                        row.spawn((text(ws.label(), 14.0, theme::TEXT_DIM), Node { margin: UiRect::left(px(8)), width: px(60), ..default() }));
                    });
                }
                c.spawn((text("", 13.0, theme::TEXT), EquipmentStats, Node { margin: UiRect::top(px(10)), ..default() }));
            });

        // Inventory grid, hotbar and item details.
        root.spawn(column())
            .observe(|mut ev: On<PointerDragDrop>| ev.propagate(false))
            .with_children(|c| {
                header(c, "INVENTORY");
                c.spawn(Node { display: Display::Grid, grid_template_columns: RepeatedGridTrack::auto(6), ..default() }).with_children(|grid| {
                    for i in 0..MAIN_SLOTS {
                        slot_entities.push(spawn_slot(grid, SlotRef::new(ContainerId::Main, i), false, None));
                    }
                });
                header(c, "HOTBAR");
                c.spawn(Node { flex_direction: FlexDirection::Row, ..default() }).with_children(|row| {
                    for i in 0..6 {
                        slot_entities.push(spawn_slot(row, SlotRef::new(ContainerId::Hotbar, i), true, Some(&format!("{}", i + 1))));
                    }
                });
                c.spawn((
                    text("", 13.0, theme::TEXT),
                    DetailsText,
                    Node { margin: UiRect::top(px(12)), width: px(400), min_height: px(130), ..default() },
                ));
            });

        // Crafting.
        root.spawn(column())
            .observe(|mut ev: On<PointerDragDrop>| ev.propagate(false))
            .with_children(|c| {
                header(c, "CRAFTING");
                c.spawn((
                    Node { flex_direction: FlexDirection::Column, width: px(300), height: px(300), overflow: Overflow::scroll_y(), ..default() },
                    RecipeList,
                ));
                c.spawn((Node { flex_direction: FlexDirection::Column, margin: UiRect::top(px(10)), min_height: px(150), ..default() }, RecipeDetails));
                header(c, "QUEUE");
                c.spawn((Node { flex_direction: FlexDirection::Column, ..default() }, QueueList));
            });
    });
    for e in slot_entities {
        make_interactive(&mut commands, e);
    }
    commands.spawn((
        text("Drag to move  ·  Shift-drag: half  ·  Right-click: use / equip  ·  Shift-click: quick move  ·  Ctrl-click: split  ·  Drag outside: drop", 13.0, theme::TEXT_DIM),
        Node { position_type: PositionType::Absolute, bottom: px(14), width: percent(100), justify_content: JustifyContent::Center, ..default() },
        TextLayout::justify(Justify::Center),
        GlobalZIndex(41),
        Pickable::IGNORE,
        DespawnOnExit(InGameMenu::Inventory),
    ));
}

fn update_details(hovered: Res<HoveredSlot>, local: Res<LocalState>, data: Res<Data>, mut q: Query<&mut Text, With<DetailsText>>) {
    if !hovered.is_changed() && !local.is_changed() {
        return;
    }
    let Ok(mut t) = q.single_mut() else { return };
    let Some(stack) = hovered.0.and_then(|s| local.inventory.get(s)) else {
        t.0 = "Hover over an item to see its details.".into();
        return;
    };
    let d = data.0.items.get(stack.item);
    let mut s = format!("{}  ×{}\n{}\n\n{}\n", d.name.to_uppercase(), stack.count, d.category.label(), d.description);
    if let Some(m) = &d.melee {
        s += &format!("\nDamage {:.0}  ·  Swing {:.2}s  ·  Reach {:.1}m", m.damage, m.swing_time, m.range);
        if m.wood > 0.0 || m.stone > 0.0 {
            s += &format!("\nGathering: wood {:.0}  ·  stone {:.0}", m.wood, m.stone);
        }
    }
    if let Some(r) = &d.ranged {
        s += &format!("\nDamage {:.0}  ·  Magazine {}  ·  Ammo: {}", r.damage, r.magazine, r.ammo.replace('_', " "));
    }
    if let Some(c) = &d.consumable {
        let mut parts = Vec::new();
        for (v, n) in [(c.health, "health"), (c.heal_over_time, "health over time"), (c.hunger, "food"), (c.thirst, "water")] {
            if v != 0.0 {
                parts.push(format!("{v:+.0} {n}"));
            }
        }
        if c.bandage {
            parts.push("stops bleeding".into());
        }
        s += &format!("\n{}", parts.join("  ·  "));
    }
    if let Some(w) = &d.wearable {
        s += &format!("\nSlot {}  ·  Protection {:.0}%  ·  Insulation {:+.0} °C", w.slot.label(), w.protection * 100.0, w.insulation);
    }
    if d.durable {
        s += &format!("\nCondition {:.0}%", stack.condition as f32 / MAX_CONDITION as f32 * 100.0);
    }
    let usage = match d.category {
        ItemCategory::Food | ItemCategory::Medical => Some("Right-click to consume"),
        ItemCategory::Clothing => Some("Right-click to wear / remove"),
        _ => None,
    };
    if let Some(u) = usage {
        s += &format!("\n\n{u}");
    }
    t.0 = s;
}

fn update_equipment_stats(local: Res<LocalState>, data: Res<Data>, mut q: Query<&mut Text, With<EquipmentStats>>) {
    if !local.is_changed() {
        return;
    }
    let Ok(mut t) = q.single_mut() else { return };
    let worn: Vec<_> = local.inventory.worn(&data.0.items).collect();
    let prot: f32 = corrosion_gameplay::survival::total_protection(worn.iter().map(|(_, w)| w.protection));
    let ins: f32 = worn.iter().fold(0.0, |a, (_, w)| a + w.insulation);
    t.0 = format!("Protection  {:.0}%\nInsulation  {:+.0} °C", prot * 100.0, ins);
}

fn update_recipe_list(
    mut commands: Commands,
    local: Res<LocalState>,
    data: Res<Data>,
    icons: Res<ItemIcons>,
    list: Query<(Entity, Option<&Children>), With<RecipeList>>,
    mut rows: Query<(&RecipeRow, &mut ThemedButton)>,
    selected: Res<SelectedRecipe>,
    mut built: Local<usize>,
    mut counts: Query<(&ChildOf, &mut Text), With<RecipeCount>>,
) {
    let Ok((list_entity, children)) = list.single() else { return };
    // (Re)build when the panel opens or the known recipe set changes.
    let n_known = local.known.len();
    if children.is_none_or(|c| c.is_empty()) || *built != n_known {
        *built = n_known;
        commands.entity(list_entity).despawn_related::<Children>();
        // Known recipes first; research-locked ones are listed (dimmed) so players know what to look for.
        let mut recipes: Vec<_> = data.0.recipes.iter().collect();
        recipes.sort_by_key(|r| (!local.known.contains(&r.id), data.0.items.get(r.output).category as u8, data.0.items.get(r.output).name.clone()));
        commands.entity(list_entity).with_children(|l| {
            for r in recipes {
                let id = r.id;
                let item = data.0.items.get(r.output);
                l.spawn((
                    Button,
                    ThemedButton::default(),
                    bevy::picking::hover::Hovered::default(),
                    RecipeRow(id),
                    Node { flex_direction: FlexDirection::Row, align_items: AlignItems::Center, height: px(38), padding: UiRect::horizontal(px(6)), margin: UiRect::bottom(px(2)), border: UiRect::left(px(2)), ..default() },
                    BackgroundColor(theme::BUTTON),
                    BorderColor::all(theme::ACCENT_DIM),
                ))
                .with_children(|row| {
                    row.spawn((ImageNode::new(icons.get(r.output)), Node { width: px(30), height: px(30), margin: UiRect::right(px(8)), ..default() }, Pickable::IGNORE));
                    let known = local.known.contains(&id);
                    row.spawn((text(item.name.clone(), 14.0, if known { theme::TEXT } else { theme::TEXT_DIM }), Node { flex_grow: 1.0, ..default() }, Pickable::IGNORE));
                    row.spawn((text(if known { "" } else { "locked" }, 13.0, theme::TEXT_DIM), RecipeCount, Pickable::IGNORE));
                })
                .observe(move |_: On<Activate>, mut sel: ResMut<SelectedRecipe>| sel.0 = Some(id));
            }
        });
        return;
    }
    if selected.is_changed() {
        for (row, mut themed) in &mut rows {
            themed.selected = selected.0 == Some(row.0);
        }
    }
    if local.is_changed() {
        for (parent, mut t) in &mut counts {
            if let Ok((row, _)) = rows.get(parent.parent())
                && let Some(r) = data.0.recipes.get(row.0)
                && local.known.contains(&r.id)
            {
                let n = CraftQueue::max_affordable(r, &local.inventory);
                t.0 = if n > 0 { format!("{n}") } else { String::new() };
            }
        }
    }
}

#[derive(Component)]
struct RecipeCount;

fn update_recipe_details(
    mut commands: Commands,
    selected: Res<SelectedRecipe>,
    local: Res<LocalState>,
    data: Res<Data>,
    q: Query<Entity, With<RecipeDetails>>,
) {
    if !selected.is_changed() && !local.is_changed() {
        return;
    }
    let Ok(e) = q.single() else { return };
    commands.entity(e).despawn_related::<Children>();
    let Some(r) = selected.0.and_then(|id| data.0.recipes.get(id)).cloned() else {
        commands.entity(e).with_children(|c| {
            c.spawn(text("Select a recipe.", 13.0, theme::TEXT_DIM));
        });
        return;
    };
    let out = data.0.items.get(r.output);
    if !local.known.contains(&r.id) {
        commands.entity(e).with_children(|c| {
            c.spawn(text(out.name.to_uppercase(), 15.0, theme::TEXT));
            c.spawn(text(
                format!("Locked. Find one and study it at a research table ({} scrap) to learn to craft it.", r.research_cost),
                13.0,
                theme::TEXT_DIM,
            ));
        });
        return;
    }
    let afford = CraftQueue::max_affordable(&r, &local.inventory);
    commands.entity(e).with_children(|c| {
        c.spawn(text(format!("{}{}", out.name.to_uppercase(), if r.amount > 1 { format!(" ×{}", r.amount) } else { String::new() }), 15.0, theme::TEXT));
        c.spawn(text(format!("{:.0} s  ·  {}", r.time, r.station.label()), 12.0, theme::TEXT_DIM));
        for (item, n) in &r.inputs {
            let have = local.inventory.count(*item);
            let col = if have >= *n { theme::GOOD } else { theme::BAD };
            c.spawn(text(format!("{} {}  ({have})", n, data.0.items.get(*item).name), 13.0, col));
        }
        c.spawn(Node { flex_direction: FlexDirection::Row, margin: UiRect::top(px(8)), ..default() }).with_children(|row| {
            for (label, count) in [("Craft 1", 1u16), ("×5", 5), ("Max", afford.min(100) as u16)] {
                let id = r.id;
                let enabled = count > 0 && afford >= count as u32;
                let mut b = row.spawn(small_button(label));
                if !enabled {
                    b.insert(BackgroundColor(Color::srgba(0.08, 0.08, 0.08, 0.7)));
                }
                b.observe(move |_: On<Activate>, client: Option<ResMut<RenetClient>>| {
                    if enabled && let Some(mut c) = client {
                        send(&mut c, &ClientMessage::Craft { recipe: id, count });
                    }
                });
            }
        });
    });
}

fn update_queue(
    mut commands: Commands,
    local: Res<LocalState>,
    data: Res<Data>,
    q: Query<(Entity, Option<&Children>), With<QueueList>>,
    mut last: Local<Vec<(u32, u16)>>,
) {
    let Ok((e, children)) = q.single() else { return };
    let now: Vec<(u32, u16)> = local.crafting.iter().map(|j| (j.job, j.remaining)).collect();
    // Rebuild when the panel was just opened (no children yet) or the queue changed.
    if children.is_some_and(|c| !c.is_empty()) && *last == now {
        return;
    }
    *last = now;
    commands.entity(e).despawn_related::<Children>();
    commands.entity(e).with_children(|c| {
        if local.crafting.is_empty() {
            c.spawn(text("Nothing queued.", 13.0, theme::TEXT_DIM));
        }
        for job in &local.crafting {
            let name = data.0.recipes.get(job.recipe).map_or("?".to_string(), |r| data.0.items.get(r.output).name.clone());
            let id = job.job;
            c.spawn(Node { flex_direction: FlexDirection::Row, align_items: AlignItems::Center, ..default() }).with_children(|row| {
                row.spawn((text(format!("{name} ×{}", job.remaining), 13.0, theme::TEXT), Node { width: px(220), ..default() }));
                row.spawn(small_button("×")).observe(move |_: On<Activate>, client: Option<ResMut<RenetClient>>| {
                    if let Some(mut c) = client {
                        send(&mut c, &ClientMessage::CancelCraft { job: id });
                    }
                });
            });
        }
    });
}
