// SPDX-License-Identifier: MIT OR Apache-2.0

//! The game side of the WorldEdit CUI mod (ADR-0107): talks to the server on
//! the `WECUI` channel while the mod is on, keeps the selection of the world and
//! turns it into lines when it changes.

use std::sync::mpsc::SyncSender;
use std::sync::Arc;

use umicraft_game::worldedit_cui::{
    parse, segments, Part, Selection, CHANNEL, HANDSHAKE, REGISTER_CHANNEL,
};
use umicraft_render::DebugLine;

use super::commands::CommandQueue;
use super::messages::RenderEvent;
use crate::network::ClientCommand;

/// The opacity of the grid, so the outline stands out of it.
const GRID_ALPHA: f32 = 0.5;

/// What the mod settings change in the lines; the window sends it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CuiPaint {
    /// The colours, `0xRRGGBB`: outline, grid, first corner, second corner,
    /// other points.
    pub colors: [u32; 5],
    /// The grid spacing in blocks, `None` without a grid.
    pub grid: Option<f32>,
}

impl CuiPaint {
    fn color(&self, part: Part) -> [f32; 4] {
        let (index, alpha) = match part {
            Part::Outline => (0, 1.0),
            Part::Grid => (1, GRID_ALPHA),
            Part::First => (2, 1.0),
            Part::Second => (3, 1.0),
            Part::Point => (4, 1.0),
        };
        let [_, r, g, b] = self.colors[index].to_be_bytes();
        let unit = |v: u8| f32::from(v) / 255.0;
        [unit(r), unit(g), unit(b), alpha]
    }
}

/// The WorldEdit CUI state of a session.
#[derive(Debug, Default)]
pub(super) struct Cui {
    /// `None` while the mod is off: nothing is sent or read.
    paint: Option<CuiPaint>,
    selection: Selection,
    /// The lines the window does not have yet.
    changed: bool,
    /// A bad message was logged; the next ones are dropped in silence.
    warned: bool,
}

/// Registers the channel and sends the protocol version, so the server's
/// WorldEdit answers with the selection.
fn handshake(queue: &mut CommandQueue) {
    queue.push(ClientCommand::PluginMessage {
        channel: REGISTER_CHANNEL,
        data: CHANNEL.as_bytes().to_vec(),
    });
    queue.push(ClientCommand::PluginMessage {
        channel: CHANNEL,
        data: HANDSHAKE.as_bytes().to_vec(),
    });
}

impl Cui {
    /// The window switched the mod or changed its colours or grid. Switched on
    /// during a game (`joined`), it greets the server at once.
    pub(super) fn set_paint(
        &mut self,
        paint: Option<CuiPaint>,
        joined: bool,
        queue: &mut CommandQueue,
    ) {
        if paint == self.paint {
            return;
        }
        if paint.is_none() {
            self.selection = Selection::None;
        } else if self.paint.is_none() && joined {
            handshake(queue);
        }
        self.paint = paint;
        self.changed = true;
    }

    /// A `Join Game`: the first one, or a proxy moving to another server.
    pub(super) fn join(&mut self, queue: &mut CommandQueue) {
        self.clear();
        if self.paint.is_some() {
            handshake(queue);
        }
    }

    /// Forgets the selection: another world, or the clear key.
    pub(super) fn clear(&mut self) {
        if self.selection != Selection::None {
            self.selection = Selection::None;
            self.changed = true;
        }
    }

    /// A `WECUI` plugin message of the server.
    pub(super) fn receive(&mut self, data: &[u8]) {
        if self.paint.is_none() {
            return;
        }
        match parse(data) {
            Ok(message) => self.changed |= self.selection.apply(message),
            Err(error) if !self.warned => {
                self.warned = true;
                tracing::warn!(%error, "dropped a WorldEdit CUI message");
            }
            Err(_) => {}
        }
    }

    /// Builds and sends the lines if they changed; a full queue is retried on
    /// the next tick.
    pub(super) fn publish(&mut self, frames: &SyncSender<RenderEvent>) {
        if !self.changed {
            return;
        }
        let lines: Arc<[DebugLine]> = match &self.paint {
            Some(paint) => segments(&self.selection, paint.grid.map(f64::from))
                .iter()
                .map(|segment| DebugLine {
                    from: segment.from,
                    to: segment.to,
                    color: paint.color(segment.part),
                })
                .collect(),
            None => Arc::from([]),
        };
        if frames.try_send(RenderEvent::Selection(lines)).is_ok() {
            self.changed = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::sync_channel;

    use super::*;

    const PAINT: CuiPaint = CuiPaint {
        colors: [0xff0000, 0x00ff00, 0x0000ff, 0xffffff, 0x000000],
        grid: None,
    };

    fn sent(queue: &CommandQueue) -> Vec<(&'static str, Vec<u8>)> {
        queue
            .ordered
            .iter()
            .filter_map(|command| match command {
                ClientCommand::PluginMessage { channel, data } => Some((*channel, data.clone())),
                _ => None,
            })
            .collect()
    }

    fn greeting() -> Vec<(&'static str, Vec<u8>)> {
        vec![("REGISTER", b"WECUI".to_vec()), ("WECUI", b"v|3".to_vec())]
    }

    #[test]
    fn off_nothing_is_sent_or_read() {
        let (mut cui, mut queue) = (Cui::default(), CommandQueue::default());
        cui.join(&mut queue);
        cui.set_paint(None, true, &mut queue);
        cui.receive(b"s|cuboid");
        assert!(sent(&queue).is_empty());
        assert_eq!(cui.selection, Selection::None);
    }

    #[test]
    fn the_server_is_greeted_once_per_join() {
        let (mut cui, mut queue) = (Cui::default(), CommandQueue::default());
        cui.set_paint(Some(PAINT), false, &mut queue);
        assert!(sent(&queue).is_empty(), "not in a game yet");
        cui.join(&mut queue);
        let repainted = CuiPaint {
            grid: Some(2.0),
            ..PAINT
        };
        cui.set_paint(Some(repainted), true, &mut queue);
        assert_eq!(sent(&queue), greeting());
    }

    #[test]
    fn switched_on_during_a_game_it_greets_at_once() {
        let (mut cui, mut queue) = (Cui::default(), CommandQueue::default());
        cui.set_paint(Some(PAINT), true, &mut queue);
        assert_eq!(sent(&queue), greeting());
    }

    #[test]
    fn lines_are_published_only_after_a_change_and_cleared_with_the_selection() {
        let (mut cui, mut queue) = (Cui::default(), CommandQueue::default());
        let (frames, received) = sync_channel(8);
        let lines = || match received.try_recv() {
            Ok(RenderEvent::Selection(lines)) => Some(lines),
            _ => None,
        };
        cui.set_paint(Some(PAINT), false, &mut queue);
        cui.publish(&frames);
        assert_eq!(lines().map(|l| l.len()), Some(0));
        cui.receive(b"s|cuboid");
        cui.receive(b"p|0|1|2|3|-1");
        cui.receive(b"nonsense");
        cui.publish(&frames);
        let drawn = lines().expect("new lines");
        assert_eq!(drawn.len(), 12);
        assert_eq!(drawn[0].color, [0.0, 0.0, 1.0, 1.0]);
        cui.publish(&frames);
        assert!(lines().is_none(), "nothing changed");
        cui.clear();
        cui.publish(&frames);
        assert_eq!(lines().map(|l| l.len()), Some(0));
    }

    #[test]
    fn a_full_queue_does_not_lose_the_lines() {
        let (mut cui, mut queue) = (Cui::default(), CommandQueue::default());
        let (frames, received) = sync_channel(1);
        frames
            .try_send(RenderEvent::Reset(1))
            .expect("room for one");
        cui.set_paint(Some(PAINT), false, &mut queue);
        cui.publish(&frames);
        assert!(matches!(received.try_recv(), Ok(RenderEvent::Reset(1))));
        cui.publish(&frames);
        assert!(matches!(received.try_recv(), Ok(RenderEvent::Selection(_))));
    }
}
