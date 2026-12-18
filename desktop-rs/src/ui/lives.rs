//! Several lives at once: the main player (the one that follows your voice channel) plus
//! extra lives opened with "+" in the sidebar, each on its own relay connection with its
//! own sound, side by side in a grid; and which of them play in picture-in-picture.

use std::sync::Arc;

use eframe::egui::{self, Rect, Ui, pos2, vec2};
use tokio::runtime::Handle;

use super::pip::{PipAction, PipView, PipWindow};
use super::stage::{self, StageAction, TileLook};
use super::{Event, Events};
use crate::player::muted::MutedApps;
use crate::player::{HiddenWatch, MediaRouter, Player};
use crate::relay::ActiveBroadcast;
use crate::relay::room::{self, Endpoints, RoomConnection, RoomEvent, RoomTarget};

/// At most this many lives on screen together, the main one included.
pub const MAX_LIVES: usize = 4;
/// Between the tiles of the grid.
const GRID_GAP: f32 = 8.0;

/// One of the lives on the stage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tile {
    Main,
    Extra(u64),
}

pub enum TileAction {
    Stage(Tile, StageAction),
    /// "Trazer de volta" on a live playing in picture-in-picture.
    BringBack(u64),
}

/// A live opened next to the main one; closing it is dropping it.
pub struct ExtraLive {
    id: u64,
    pub room_id: String,
    pub slot: u8,
    pub player: Player,
    _connection: RoomConnection,
}

/// What opening an extra live needs from the app.
pub struct Opening<'a> {
    pub runtime: &'a Handle,
    pub events: &'a Events,
    pub url: String,
    pub user_id: &'a str,
    pub token: &'a str,
    pub hidden: &'a HiddenWatch,
    pub muted: &'a MutedApps,
}

#[derive(Default)]
pub struct Lives {
    pub extras: Vec<ExtraLive>,
    pips: Vec<PipWindow>,
    next_id: u64,
}

impl Lives {
    pub fn contains(&self, room_id: &str, slot: u8) -> bool {
        self.extras
            .iter()
            .any(|live| live.room_id == room_id && live.slot == slot)
    }

    /// The extra lives on screen, for the sidebar: (room, slot).
    pub fn watching(&self) -> Vec<(&str, u8)> {
        self.extras
            .iter()
            .map(|live| (live.room_id.as_str(), live.slot))
            .collect()
    }

    /// Connects to `broadcast`'s room and plays only it.
    pub fn open(&mut self, opening: Opening<'_>, broadcast: &ActiveBroadcast) {
        self.next_id += 1;
        let id = self.next_id;
        let events = opening.events.clone();
        let router = Arc::new(MediaRouter::default());
        let media = Arc::clone(&router);
        let connection = room::connect(
            opening.runtime,
            Endpoints {
                url: opening.url,
                user_id: opening.user_id.to_owned(),
                token: opening.token.to_owned(),
                hidden: opening.hidden.flag(),
                polls_broadcasts: false,
            },
            RoomTarget {
                room_id: broadcast.room_id.clone(),
                guild_id: broadcast.guild_id.clone(),
            },
            Arc::new(move |event| events.send(Event::Extra { id, event })),
            Arc::new(move |frame| media.route(frame)),
        );
        let own = broadcast.presenter_id.as_deref() == Some(opening.user_id);
        let player = Player::pinned(
            &opening.events.ctx,
            opening.user_id,
            broadcast.slot,
            own,
            (connection.control(), router),
            (opening.hidden.clone(), opening.muted.clone()),
        );
        self.extras.push(ExtraLive {
            id,
            room_id: broadcast.room_id.clone(),
            slot: broadcast.slot,
            player,
            _connection: connection,
        });
    }

    /// News from an extra live's connection; a live that ended (or let nobody in) closes.
    pub fn on_event(&mut self, id: u64, event: &RoomEvent) {
        let Some(live) = self.extras.iter_mut().find(|live| live.id == id) else {
            return;
        };
        live.player.on_event(event);
        let refused = matches!(event, RoomEvent::Refused(_) | RoomEvent::RoomFull);
        if refused || live.player.watch.ended() {
            self.close(id);
        }
    }

    pub fn close(&mut self, id: u64) {
        self.extras.retain(|live| live.id != id);
    }

    fn player_mut<'a>(
        &'a mut self,
        main: Option<&'a mut Player>,
        key: u64,
    ) -> Option<&'a mut Player> {
        if let Some(main) = main.filter(|main| main.key() == key) {
            return Some(main);
        }
        self.extras
            .iter_mut()
            .map(|live| &mut live.player)
            .find(|player| player.key() == key)
    }

    // --- Picture-in-picture ---

    pub fn is_popped(&self, key: u64) -> bool {
        self.pips.iter().any(|pip| pip.key() == key)
    }

    /// Plays `tile` in a picture-in-picture window of its own.
    pub fn pop_out(&mut self, ctx: &egui::Context, tile: Tile, main: Option<&Player>) {
        let screen = match tile {
            Tile::Main => main.map(Player::screen),
            Tile::Extra(id) => self
                .extras
                .iter()
                .find(|live| live.id == id)
                .map(|live| live.player.screen()),
        };
        if let Some(screen) = screen
            && !self.is_popped(screen.key())
        {
            self.pips.push(PipWindow::open(ctx, screen));
        }
    }

    pub fn bring_back(&mut self, key: u64) {
        self.pips.retain(|pip| pip.key() != key);
    }

    /// Keeps each picture-in-picture window up to date and hands back what was pressed in
    /// them; a window whose live is gone closes.
    pub fn show_pips(
        &mut self,
        ctx: &egui::Context,
        mut main: Option<&mut Player>,
        names: &Names<'_>,
    ) -> Vec<(Tile, PipAction)> {
        let main_key = main.as_ref().map(|main| main.key());
        let alive: Vec<u64> = main_key
            .into_iter()
            .chain(self.extras.iter().map(|live| live.player.key()))
            .collect();
        self.pips.retain(|pip| alive.contains(&pip.key()));
        let mut pressed = Vec::new();
        for index in 0..self.pips.len() {
            let key = self.pips[index].key();
            let tile = self.tile_of(key, main_key);
            let title = names
                .of(tile, main.as_deref(), self)
                .unwrap_or("Live")
                .to_owned();
            let Some(player) = self.player_mut(main.as_deref_mut(), key) else {
                continue;
            };
            let view = PipView {
                title,
                muted: player.volume() == 0.0,
                sound_disabled: player.sound_disabled(),
                message: player.watch.idle().map(|idle| idle.title),
            };
            let pip = &self.pips[index];
            pip.show(ctx, view);
            pressed.extend(pip.take_actions().into_iter().map(|action| (tile, action)));
        }
        pressed
    }

    fn tile_of(&self, key: u64, main_key: Option<u64>) -> Tile {
        if main_key == Some(key) {
            return Tile::Main;
        }
        self.extras
            .iter()
            .find(|live| live.player.key() == key)
            .map_or(Tile::Main, |live| Tile::Extra(live.id))
    }

    pub fn key_of(&self, tile: Tile, main: Option<&Player>) -> Option<u64> {
        match tile {
            Tile::Main => main.map(Player::key),
            Tile::Extra(id) => self
                .extras
                .iter()
                .find(|live| live.id == id)
                .map(|live| live.player.key()),
        }
    }

    pub fn extra_mut(&mut self, id: u64) -> Option<&mut Player> {
        self.extras
            .iter_mut()
            .find(|live| live.id == id)
            .map(|live| &mut live.player)
    }
}

/// Who is live in each tile, from the broadcast list.
pub struct Names<'a> {
    pub broadcasts: &'a [ActiveBroadcast],
    /// The room the main player is in.
    pub main_room: Option<&'a str>,
}

impl<'a> Names<'a> {
    fn find(&self, room_id: &str, slot: u8) -> Option<&'a str> {
        self.broadcasts
            .iter()
            .find(|b| b.room_id == room_id && b.slot == slot)
            .and_then(|b| b.presenter_name.as_deref())
    }

    fn of(&self, tile: Tile, main: Option<&Player>, lives: &Lives) -> Option<&'a str> {
        match tile {
            Tile::Main => {
                let slot = main?.watch.current()?.slot;
                self.find(self.main_room?, slot)
            }
            Tile::Extra(id) => {
                let live = lives.extras.iter().find(|live| live.id == id)?;
                self.find(&live.room_id, live.slot)
            }
        }
    }
}

/// Where `count` tiles go in `area`: the columns that give each 16:9 picture the most
/// room, rows filled left to right, a short last row centered.
pub fn grid_cells(area: Rect, count: usize) -> Vec<Rect> {
    if count == 0 {
        return Vec::new();
    }
    let fit = |columns: usize| {
        let rows = count.div_ceil(columns);
        let width = (area.width() - GRID_GAP * (columns as f32 - 1.0)) / columns as f32;
        let height = (area.height() - GRID_GAP * (rows as f32 - 1.0)) / rows as f32;
        (width / 16.0).min(height / 9.0)
    };
    let columns = (1..=count)
        .max_by(|a, b| fit(*a).total_cmp(&fit(*b)))
        .unwrap_or(1);
    let rows = count.div_ceil(columns);
    let size = vec2(
        (area.width() - GRID_GAP * (columns as f32 - 1.0)) / columns as f32,
        (area.height() - GRID_GAP * (rows as f32 - 1.0)) / rows as f32,
    );
    (0..count)
        .map(|index| {
            let (row, column) = (index / columns, index % columns);
            let in_row = (count - row * columns).min(columns);
            let row_width = in_row as f32 * size.x + GRID_GAP * (in_row as f32 - 1.0);
            let left = area.left() + (area.width() - row_width) / 2.0;
            Rect::from_min_size(
                pos2(
                    left + column as f32 * (size.x + GRID_GAP),
                    area.top() + row as f32 * (size.y + GRID_GAP),
                ),
                size,
            )
        })
        .collect()
}

/// The stage: the main live alone as before, or every live on screen in a grid.
pub fn show_stage(
    ui: &mut Ui,
    area: Rect,
    mut main: Option<&mut Player>,
    lives: &mut Lives,
    names: &Names<'_>,
    fullscreen: bool,
) -> Option<TileAction> {
    let main_shown = main.as_ref().is_some_and(|player| {
        !lives.is_popped(player.key()) && (lives.extras.is_empty() || player.watch.is_watching())
    });
    let mut tiles: Vec<Tile> = Vec::new();
    if main_shown {
        tiles.push(Tile::Main);
    }
    tiles.extend(
        lives
            .extras
            .iter()
            .filter(|live| !lives.is_popped(live.player.key()))
            .map(|live| Tile::Extra(live.id)),
    );
    if tiles.is_empty() {
        let popped = lives.pips.first().map(PipWindow::key)?;
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area));
        return stage::popped_out(&mut child, area, fullscreen)
            .then_some(TileAction::BringBack(popped));
    }
    let single = tiles == [Tile::Main];
    let cells = if single {
        vec![area]
    } else {
        grid_cells(area, tiles.len())
    };
    let mut action = None;
    for (index, (tile, cell)) in tiles.into_iter().zip(cells).enumerate() {
        let name = names.of(tile, main.as_deref(), lives);
        let look = TileLook {
            fullscreen,
            in_grid: !single,
            name,
            shortcuts: index == 0,
        };
        let player = match tile {
            Tile::Main => main.as_deref_mut(),
            Tile::Extra(id) => lives.extra_mut(id),
        };
        let Some(player) = player else {
            continue;
        };
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(cell)
                .id_salt(("janja-tile", player.key())),
        );
        if let Some(done) = stage::show(&mut child, cell, player, look) {
            action = Some(TileAction::Stage(tile, done));
        }
    }
    action
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(width: f32, height: f32) -> Rect {
        Rect::from_min_size(pos2(0.0, 0.0), vec2(width, height))
    }

    #[test]
    fn two_lives_sit_side_by_side_on_a_wide_stage_and_stacked_on_a_tall_one() {
        let wide = grid_cells(area(1600.0, 600.0), 2);
        assert!(wide[0].top() == wide[1].top() && wide[0].right() < wide[1].left());
        let tall = grid_cells(area(600.0, 1000.0), 2);
        assert!(tall[0].left() == tall[1].left() && tall[0].bottom() < tall[1].top());
    }

    #[test]
    fn four_lives_make_two_rows_of_two() {
        let cells = grid_cells(area(1600.0, 900.0), 4);
        assert_eq!(cells.len(), 4);
        assert_eq!(cells[0].top(), cells[1].top());
        assert!(cells[2].top() > cells[0].bottom());
        assert_eq!(cells[0].width(), (1600.0 - GRID_GAP) / 2.0);
    }

    #[test]
    fn a_short_last_row_is_centered() {
        let stage = area(1600.0, 900.0);
        let cells = grid_cells(stage, 3);
        let last = cells[2];
        assert!(last.top() > cells[0].top());
        assert!((last.center().x - stage.center().x).abs() < 0.5);
    }

    #[test]
    fn every_tile_stays_inside_the_stage() {
        let stage = area(1000.0, 700.0);
        for count in 1..=MAX_LIVES {
            for cell in grid_cells(stage, count) {
                assert!(stage.expand(0.01).contains_rect(cell), "{count}: {cell:?}");
            }
        }
    }
}
