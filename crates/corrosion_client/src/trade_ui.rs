//! Trading with a village trader: a list of fixed offers paid in scrap.

use bevy::prelude::*;
use bevy::ui_widgets::Activate;
use bevy_renet::RenetClient;
use corrosion_gameplay::trade::{OFFERS, describe};
use corrosion_network::{ClientMessage, NetId};

use crate::InGameMenu;
use crate::game_state::LocalState;
use crate::net::{Data, send};
use crate::ui::{backdrop, menu_button, panel, text, theme};

pub struct TradeUiPlugin;

impl Plugin for TradeUiPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<TradePartner>()
            .add_systems(OnEnter(InGameMenu::Trade), spawn_trade_ui)
            .add_systems(Update, update_stock.run_if(in_state(InGameMenu::Trade)));
    }
}

/// The trader the menu is open for.
#[derive(Resource, Default)]
pub struct TradePartner(pub Option<NetId>);

#[derive(Component)]
struct StockLine;

/// "You have N scrap" line text.
pub fn stock_line(data: &corrosion_items::GameData, local: &LocalState) -> String {
    let scrap = data.items.id("scrap").map_or(0, |s| local.inventory.count(s));
    format!("You have {scrap} scrap")
}

fn spawn_trade_ui(mut commands: Commands, data: Res<Data>, local: Res<LocalState>, partner: Res<TradePartner>) {
    let Some(trader) = partner.0 else { return };
    commands.spawn((backdrop(), DespawnOnExit(InGameMenu::Trade))).with_children(|root| {
        root.spawn(panel()).with_children(|p| {
            p.spawn((text("TRADER", 26.0, theme::ACCENT), Node { margin: UiRect::bottom(px(4)), ..default() }));
            p.spawn((text(stock_line(&data.0, &local), 14.0, theme::TEXT_DIM), StockLine, Node { margin: UiRect::bottom(px(10)), ..default() }));
            p.spawn(Node { display: Display::Grid, grid_template_columns: RepeatedGridTrack::auto(2), column_gap: px(8), ..default() }).with_children(|g| {
                for (i, offer) in OFFERS.iter().enumerate() {
                    let label = describe(offer, &data.0.items);
                    g.spawn(menu_button(&label)).observe(move |_: On<Activate>, client: Option<ResMut<RenetClient>>| {
                        if let Some(mut c) = client {
                            send(&mut c, &ClientMessage::Trade { trader, offer: i as u8 });
                        }
                    });
                }
            });
            p.spawn((text("Click an offer to trade  ·  Esc: close", 13.0, theme::TEXT_DIM), Node { margin: UiRect::top(px(8)), ..default() }));
        });
    });
}

fn update_stock(data: Res<Data>, local: Res<LocalState>, mut q: Query<&mut Text, With<StockLine>>) {
    if !local.is_changed() {
        return;
    }
    for mut t in &mut q {
        t.0 = stock_line(&data.0, &local);
    }
}
