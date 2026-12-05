//! X-keys Professional SE (P.I. Engineering) control surface.
//!
//! A dedicated thread owns the HID device: it reconnects automatically, turns
//! raw input reports into key events and drives the two indicator LEDs.
//! The iced application talks to it through `std::sync::mpsc` channels only.
//!
//! Input report (11 bytes, no report ID), verified on hardware:
//! - bytes 0..=8: one byte per column (left to right), one bit per row
//!   (bit 0 = top row). Rows 1-2 have 9 keys, rows 3-7 have 8 keys.
//! - byte 10, bit 4: side "program" switch, 1 = normal position.
//!
//! Output report: byte 8 (byte 0 = report ID 0) is the LED bitmap,
//! 64 = green, 128 = red.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread;
use std::time::Duration;

use hidapi::{HidApi, HidDevice};
use serde::{Deserialize, Serialize};

const PI_ENGINEERING_VID: u16 = 0x05F3;
const PROFESSIONAL_SE_PID: u16 = 0x0291;
const CONSUMER_USAGE_PAGE: u16 = 0x000C;
const INPUT_REPORT_LEN: usize = 11;
const KEY_BYTES: usize = 9;
const SWITCH_BYTE: usize = 10;
const SWITCH_NORMAL_BIT: u8 = 0x10;
const LED_GREEN: u8 = 64;
const LED_RED: u8 = 128;
const RECONNECT_DELAY: Duration = Duration::from_secs(2);
const READ_TIMEOUT_MS: i32 = 50;

/// Keys per row, top to bottom.
pub const ROW_LENGTHS: [u8; 7] = [9, 9, 8, 8, 8, 8, 8];

/// Hold time before a repeatable key starts repeating.
pub const REPEAT_DELAY: Duration = Duration::from_millis(400);

pub const QUEUE_SLOTS: u8 = 10;
pub const INSTANT_SLOTS: u8 = 10;
pub const AUX_SLOTS: u8 = 3;

/// Key index as reported by the hardware: `column * 8 + row` (both 0-based).
pub fn key_index(row: u8, column: u8) -> u8 {
    column * 8 + row
}

/// 1-based (row, column) of a key index, if it exists on the Professional SE.
pub fn key_position(index: u8) -> Option<(u8, u8)> {
    let row = index % 8;
    let column = index / 8;
    let length = *ROW_LENGTHS.get(usize::from(row))?;
    (column < length).then_some((row + 1, column + 1))
}

// ── Hardware thread ───────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub enum XkeysEvent {
    Connected,
    Disconnected,
    KeyDown(u8),
    KeyUp(u8),
    /// `true` when the side switch is in the programming position.
    ProgramSwitch(bool),
}

#[derive(Debug, Clone, Copy)]
pub enum XkeysCommand {
    SetLeds {
        green: bool,
        red: bool,
    },
    /// Turns the LEDs off and stops the thread.
    Shutdown,
}

pub fn start() -> (Receiver<XkeysEvent>, Sender<XkeysCommand>) {
    let (event_tx, event_rx) = mpsc::channel();
    let (command_tx, command_rx) = mpsc::channel();
    let spawned = thread::Builder::new()
        .name(String::from("xkeys"))
        .spawn(move || run(event_tx, command_rx));
    if let Err(error) = spawned {
        eprintln!("X-keys thread failed to start: {error}");
    }
    (event_rx, command_tx)
}

enum CommandFlow {
    Idle,
    LedsChanged,
    Shutdown,
}

fn drain_commands(commands: &Receiver<XkeysCommand>, leds: &mut u8) -> CommandFlow {
    let mut flow = CommandFlow::Idle;
    loop {
        match commands.try_recv() {
            Ok(XkeysCommand::SetLeds { green, red }) => {
                *leds = if green { LED_GREEN } else { 0 } | if red { LED_RED } else { 0 };
                flow = CommandFlow::LedsChanged;
            }
            Ok(XkeysCommand::Shutdown) | Err(TryRecvError::Disconnected) => {
                return CommandFlow::Shutdown
            }
            Err(TryRecvError::Empty) => return flow,
        }
    }
}

fn run(events: Sender<XkeysEvent>, commands: Receiver<XkeysCommand>) {
    let mut api = match HidApi::new() {
        Ok(api) => api,
        Err(error) => {
            eprintln!("X-keys disabled: HID initialisation failed: {error}");
            return;
        }
    };
    let mut leds = 0u8;

    loop {
        if matches!(drain_commands(&commands, &mut leds), CommandFlow::Shutdown) {
            return;
        }
        let Some(device) = open_device(&mut api) else {
            thread::sleep(RECONNECT_DELAY);
            continue;
        };
        let _ = write_leds(&device, leds);
        if events.send(XkeysEvent::Connected).is_err() {
            return;
        }

        let mut keys = [0u8; KEY_BYTES];
        let mut program_switch: Option<bool> = None;
        let mut buf = [0u8; 64];
        loop {
            match drain_commands(&commands, &mut leds) {
                CommandFlow::Shutdown => {
                    let _ = write_leds(&device, 0);
                    return;
                }
                CommandFlow::LedsChanged => {
                    let _ = write_leds(&device, leds);
                }
                CommandFlow::Idle => {}
            }

            let len = match device.read_timeout(&mut buf, READ_TIMEOUT_MS) {
                Ok(len) => len,
                Err(_) => break,
            };
            if len < INPUT_REPORT_LEN {
                continue;
            }

            let mut sent = Vec::new();
            for (byte, previous) in keys.iter_mut().enumerate() {
                let mask = if byte == KEY_BYTES - 1 { 0x03 } else { 0x7F };
                let current = buf[byte] & mask;
                let changed = current ^ *previous;
                for bit in 0..8u8 {
                    if changed & (1 << bit) == 0 {
                        continue;
                    }
                    let index = byte as u8 * 8 + bit;
                    sent.push(if current & (1 << bit) != 0 {
                        XkeysEvent::KeyDown(index)
                    } else {
                        XkeysEvent::KeyUp(index)
                    });
                }
                *previous = current;
            }
            let programming = buf[SWITCH_BYTE] & SWITCH_NORMAL_BIT == 0;
            if program_switch != Some(programming) {
                program_switch = Some(programming);
                sent.push(XkeysEvent::ProgramSwitch(programming));
            }
            // Key events are ordered by index: for a double key cap, the
            // top/left switch always comes first.
            sent.sort_by_key(|event| match event {
                XkeysEvent::KeyDown(index) | XkeysEvent::KeyUp(index) => *index,
                _ => u8::MAX,
            });
            for event in sent {
                if events.send(event).is_err() {
                    return;
                }
            }
        }

        if events.send(XkeysEvent::Disconnected).is_err() {
            return;
        }
        thread::sleep(RECONNECT_DELAY);
    }
}

fn open_device(api: &mut HidApi) -> Option<HidDevice> {
    api.refresh_devices().ok()?;
    let mut candidates: Vec<_> = api
        .device_list()
        .filter(|info| {
            info.vendor_id() == PI_ENGINEERING_VID && info.product_id() == PROFESSIONAL_SE_PID
        })
        .collect();
    candidates.sort_by_key(|info| info.usage_page() != CONSUMER_USAGE_PAGE);
    candidates
        .into_iter()
        .find_map(|info| info.open_device(api).ok())
}

fn write_leds(device: &HidDevice, value: u8) -> Result<(), hidapi::HidError> {
    let mut report = [0u8; 9];
    report[8] = value;
    device.write(&report).map(|_| ())
}

// ── Actions ───────────────────────────────────────────────────────────────────

/// What a key does. Slot numbers are 1-based, as shown in the player.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum XkeysAction {
    None,
    DeckPlayPause,
    DeckPlay,
    DeckPause,
    DeckStop,
    DeckRestart,
    DeckRewind,
    DeckForward,
    ToggleAutomix,
    QueuePlay(u8),
    QueueSelectPrevious,
    QueueSelectNext,
    QueuePreviewSelected,
    QueuePlaySelected,
    QueueMoveUp,
    QueueMoveDown,
    QueueMoveTop,
    QueueMoveBottom,
    QueueInsert,
    QueueReplace,
    QueueRemove,
    QueueClear,
    QueueReload,
    InstantPlay(u8),
    InstantStop,
    InstantPreviousPage,
    InstantNextPage,
    AuxPlay(u8),
    AuxStop(u8),
    AuxToggleLoop(u8),
    SearchSelectPrevious,
    SearchSelectNext,
    SearchFirstPage,
    SearchPreviousPage,
    SearchNextPage,
    SearchLastPage,
    SearchPreviewPlay,
    SearchPreviewStop,
    SearchPreviewForward,
    ShowSearch,
    ShowInstantPlayers,
    LockInterface,
}

impl XkeysAction {
    pub fn all() -> Vec<Self> {
        let mut actions = vec![
            Self::None,
            Self::DeckPlayPause,
            Self::DeckPlay,
            Self::DeckPause,
            Self::DeckStop,
            Self::DeckRestart,
            Self::DeckRewind,
            Self::DeckForward,
            Self::ToggleAutomix,
        ];
        actions.extend((1..=QUEUE_SLOTS).map(Self::QueuePlay));
        actions.extend([
            Self::QueueSelectPrevious,
            Self::QueueSelectNext,
            Self::QueuePreviewSelected,
            Self::QueuePlaySelected,
            Self::QueueMoveUp,
            Self::QueueMoveDown,
            Self::QueueMoveTop,
            Self::QueueMoveBottom,
            Self::QueueInsert,
            Self::QueueReplace,
            Self::QueueRemove,
            Self::QueueClear,
            Self::QueueReload,
        ]);
        actions.extend((1..=INSTANT_SLOTS).map(Self::InstantPlay));
        actions.extend([
            Self::InstantStop,
            Self::InstantPreviousPage,
            Self::InstantNextPage,
        ]);
        for slot in 1..=AUX_SLOTS {
            actions.extend([
                Self::AuxPlay(slot),
                Self::AuxStop(slot),
                Self::AuxToggleLoop(slot),
            ]);
        }
        actions.extend([
            Self::SearchSelectPrevious,
            Self::SearchSelectNext,
            Self::SearchFirstPage,
            Self::SearchPreviousPage,
            Self::SearchNextPage,
            Self::SearchLastPage,
            Self::SearchPreviewPlay,
            Self::SearchPreviewStop,
            Self::SearchPreviewForward,
            Self::ShowSearch,
            Self::ShowInstantPlayers,
            Self::LockInterface,
        ]);
        actions
    }

    /// Repeat period while the key is held, for actions where repeating is
    /// safe and useful (seek, list navigation). `None`: fires once.
    pub fn repeat_interval(self) -> Option<Duration> {
        match self {
            Self::DeckRewind | Self::DeckForward | Self::SearchPreviewForward => {
                Some(Duration::from_millis(200))
            }
            Self::SearchSelectPrevious | Self::SearchSelectNext => Some(Duration::from_millis(90)),
            Self::SearchPreviousPage | Self::SearchNextPage => Some(Duration::from_millis(300)),
            Self::QueueMoveUp | Self::QueueMoveDown => Some(Duration::from_millis(250)),
            Self::QueueSelectPrevious | Self::QueueSelectNext => Some(Duration::from_millis(90)),
            _ => None,
        }
    }

    /// Stable identifier stored in the database.
    pub fn id(self) -> String {
        match self {
            Self::None => String::from("none"),
            Self::DeckPlayPause => String::from("deck.play_pause"),
            Self::DeckPlay => String::from("deck.play"),
            Self::DeckPause => String::from("deck.pause"),
            Self::DeckStop => String::from("deck.stop"),
            Self::DeckRestart => String::from("deck.restart"),
            Self::DeckRewind => String::from("deck.rewind"),
            Self::DeckForward => String::from("deck.forward"),
            Self::ToggleAutomix => String::from("automix.toggle"),
            Self::QueuePlay(slot) => format!("queue.play.{slot}"),
            Self::QueueSelectPrevious => String::from("queue.select_previous"),
            Self::QueueSelectNext => String::from("queue.select_next"),
            Self::QueuePreviewSelected => String::from("queue.preview_selected"),
            Self::QueuePlaySelected => String::from("queue.play_selected"),
            Self::QueueMoveUp => String::from("queue.move_up"),
            Self::QueueMoveDown => String::from("queue.move_down"),
            Self::QueueMoveTop => String::from("queue.move_top"),
            Self::QueueMoveBottom => String::from("queue.move_bottom"),
            Self::QueueInsert => String::from("queue.insert"),
            Self::QueueReplace => String::from("queue.replace"),
            Self::QueueRemove => String::from("queue.remove"),
            Self::QueueClear => String::from("queue.clear"),
            Self::QueueReload => String::from("queue.reload"),
            Self::InstantPlay(slot) => format!("instant.play.{slot}"),
            Self::InstantStop => String::from("instant.stop"),
            Self::InstantPreviousPage => String::from("instant.page_previous"),
            Self::InstantNextPage => String::from("instant.page_next"),
            Self::AuxPlay(slot) => format!("aux.play.{slot}"),
            Self::AuxStop(slot) => format!("aux.stop.{slot}"),
            Self::AuxToggleLoop(slot) => format!("aux.loop.{slot}"),
            Self::SearchSelectPrevious => String::from("search.select_previous"),
            Self::SearchSelectNext => String::from("search.select_next"),
            Self::SearchFirstPage => String::from("search.page_first"),
            Self::SearchPreviousPage => String::from("search.page_previous"),
            Self::SearchNextPage => String::from("search.page_next"),
            Self::SearchLastPage => String::from("search.page_last"),
            Self::SearchPreviewPlay => String::from("search.preview_play"),
            Self::SearchPreviewStop => String::from("search.preview_stop"),
            Self::SearchPreviewForward => String::from("search.preview_forward"),
            Self::ShowSearch => String::from("view.search"),
            Self::ShowInstantPlayers => String::from("view.instant"),
            Self::LockInterface => String::from("ui.lock"),
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::all().into_iter().find(|action| action.id() == id)
    }

    /// Short label for a key cap in the configuration grid.
    pub fn short_label(self) -> String {
        match self {
            Self::None => String::new(),
            Self::DeckPlayPause => String::from("Play/Pause"),
            Self::DeckPlay => String::from("PLAY"),
            Self::DeckPause => String::from("Pause"),
            Self::DeckStop => String::from("Stop"),
            Self::DeckRestart => String::from("Restart"),
            Self::DeckRewind => String::from("-5 s"),
            Self::DeckForward => String::from("+5 s"),
            Self::ToggleAutomix => String::from("Automix"),
            Self::QueuePlay(slot) => format!("Queue {slot}"),
            Self::QueueSelectPrevious => String::from("Queue ▲"),
            Self::QueueSelectNext => String::from("Queue ▼"),
            Self::QueuePreviewSelected => String::from("Queue Pre"),
            Self::QueuePlaySelected => String::from("LAUNCH"),
            Self::QueueMoveUp => String::from("Queue ↑"),
            Self::QueueMoveDown => String::from("Queue ↓"),
            Self::QueueMoveTop => String::from("Queue Top"),
            Self::QueueMoveBottom => String::from("Queue Bottom"),
            Self::QueueInsert => String::from("INSERT"),
            Self::QueueReplace => String::from("REPLACE"),
            Self::QueueRemove => String::from("REMOVE"),
            Self::QueueClear => String::from("CLEAR"),
            Self::QueueReload => String::from("RELOAD"),
            Self::InstantPlay(slot) => format!("Inst {slot}"),
            Self::InstantStop => String::from("Inst Stop"),
            Self::InstantPreviousPage => String::from("Inst Page-"),
            Self::InstantNextPage => String::from("Inst Page+"),
            Self::AuxPlay(slot) => format!("AUX{slot} Play"),
            Self::AuxStop(slot) => format!("AUX{slot} Stop"),
            Self::AuxToggleLoop(slot) => format!("AUX{slot} Loop"),
            Self::SearchSelectPrevious => String::from("Search ▲"),
            Self::SearchSelectNext => String::from("Search ▼"),
            Self::SearchFirstPage => String::from("Search |◀"),
            Self::SearchPreviousPage => String::from("Search ◀"),
            Self::SearchNextPage => String::from("Search ▶"),
            Self::SearchLastPage => String::from("Search ▶|"),
            Self::SearchPreviewPlay => String::from("Pre Play"),
            Self::SearchPreviewStop => String::from("Pre Stop"),
            Self::SearchPreviewForward => String::from("Pre +5 s"),
            Self::ShowSearch => String::from("Search"),
            Self::ShowInstantPlayers => String::from("Instant"),
            Self::LockInterface => String::from("Lock"),
        }
    }
}

impl fmt::Display for XkeysAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::None => f.write_str("— Not assigned —"),
            Self::DeckPlayPause => f.write_str("Deck · Play / Pause (toggle)"),
            Self::DeckPlay => f.write_str("Deck · PLAY (never pauses)"),
            Self::DeckPause => f.write_str("Deck · Pause"),
            Self::DeckStop => f.write_str("Deck · Stop"),
            Self::DeckRestart => f.write_str("Deck · Restart"),
            Self::DeckRewind => f.write_str("Deck · Rewind 5 s"),
            Self::DeckForward => f.write_str("Deck · Forward 5 s"),
            Self::ToggleAutomix => f.write_str("Automix · On / Off"),
            Self::QueuePlay(slot) => write!(f, "Queue · Play item {slot} now"),
            Self::QueueSelectPrevious => f.write_str("Queue · Select previous track"),
            Self::QueueSelectNext => f.write_str("Queue · Select next track"),
            Self::QueuePreviewSelected => f.write_str("Queue · Preview selected track (toggle)"),
            Self::QueuePlaySelected => f.write_str("Queue · LAUNCH selected track now"),
            Self::QueueMoveUp => f.write_str("Queue · Move selected track up"),
            Self::QueueMoveDown => f.write_str("Queue · Move selected track down"),
            Self::QueueMoveTop => f.write_str("Queue · Move selected track to the top"),
            Self::QueueMoveBottom => f.write_str("Queue · Move selected track to the bottom"),
            Self::QueueInsert => f.write_str("Queue · INSERT selected search track"),
            Self::QueueReplace => f.write_str("Queue · REPLACE selected track"),
            Self::QueueRemove => f.write_str("Queue · REMOVE selected track"),
            Self::QueueClear => f.write_str("Queue · CLEAR all"),
            Self::QueueReload => f.write_str("Queue · RELOAD from database"),
            Self::InstantPlay(slot) => write!(f, "Instant · Play slot {slot}"),
            Self::InstantStop => f.write_str("Instant · Stop"),
            Self::InstantPreviousPage => f.write_str("Instant · Previous page"),
            Self::InstantNextPage => f.write_str("Instant · Next page"),
            Self::AuxPlay(slot) => write!(f, "AUX {slot} · Play"),
            Self::AuxStop(slot) => write!(f, "AUX {slot} · Stop"),
            Self::AuxToggleLoop(slot) => write!(f, "AUX {slot} · Loop on / off"),
            Self::SearchSelectPrevious => f.write_str("Search · Select previous track"),
            Self::SearchSelectNext => f.write_str("Search · Select next track"),
            Self::SearchFirstPage => f.write_str("Search · First page"),
            Self::SearchPreviousPage => f.write_str("Search · Previous page"),
            Self::SearchNextPage => f.write_str("Search · Next page"),
            Self::SearchLastPage => f.write_str("Search · Last page"),
            Self::SearchPreviewPlay => f.write_str("Search · Preview selected track"),
            Self::SearchPreviewStop => f.write_str("Preview · Stop (search or queue)"),
            Self::SearchPreviewForward => f.write_str("Preview · Forward 5 s (search or queue)"),
            Self::ShowSearch => f.write_str("View · Search"),
            Self::ShowInstantPlayers => f.write_str("View · Instant players"),
            Self::LockInterface => f.write_str("Interface · Lock (unlock needs login)"),
        }
    }
}

// ── LEDs ──────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum XkeysLedSource {
    #[default]
    Off,
    DeckPlaying,
    AutomixEnabled,
    InstantPlaying,
    AuxPlaying,
    PreviewPlaying,
    EncoderStreaming,
    Locked,
    Connected,
}

impl XkeysLedSource {
    pub const ALL: [Self; 9] = [
        Self::Off,
        Self::DeckPlaying,
        Self::AutomixEnabled,
        Self::InstantPlaying,
        Self::AuxPlaying,
        Self::PreviewPlaying,
        Self::EncoderStreaming,
        Self::Locked,
        Self::Connected,
    ];
}

impl fmt::Display for XkeysLedSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Off => "Off",
            Self::DeckPlaying => "Deck playing",
            Self::AutomixEnabled => "Automix enabled",
            Self::InstantPlaying => "Instant playing",
            Self::AuxPlaying => "Any AUX playing",
            Self::PreviewPlaying => "Preview playing",
            Self::EncoderStreaming => "Encoder streaming",
            Self::Locked => "Interface locked",
            Self::Connected => "Always on (connected)",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum XkeysLed {
    Green,
    Red,
}

// ── Stored configuration ──────────────────────────────────────────────────────

/// Stored as JSON in `configurations.xkeys_config`.
/// Bindings keep raw action ids so that unknown ids (from a newer version)
/// survive a load/save round trip.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct XkeysConfig {
    #[serde(default)]
    pub bindings: BTreeMap<u8, String>,
    #[serde(default = "default_green_led")]
    pub led_green: XkeysLedSource,
    #[serde(default = "default_red_led")]
    pub led_red: XkeysLedSource,
}

fn default_green_led() -> XkeysLedSource {
    XkeysLedSource::DeckPlaying
}

fn default_red_led() -> XkeysLedSource {
    XkeysLedSource::AutomixEnabled
}

impl Default for XkeysConfig {
    fn default() -> Self {
        Self {
            bindings: BTreeMap::new(),
            led_green: default_green_led(),
            led_red: default_red_led(),
        }
    }
}

impl XkeysConfig {
    pub fn action(&self, key: u8) -> XkeysAction {
        self.bindings
            .get(&key)
            .and_then(|id| XkeysAction::from_id(id))
            .unwrap_or(XkeysAction::None)
    }

    pub fn set_action(&mut self, key: u8, action: XkeysAction) {
        if action == XkeysAction::None {
            self.bindings.remove(&key);
        } else {
            self.bindings.insert(key, action.id());
        }
    }

    pub fn led(&self, led: XkeysLed) -> XkeysLedSource {
        match led {
            XkeysLed::Green => self.led_green,
            XkeysLed::Red => self.led_red,
        }
    }

    pub fn set_led(&mut self, led: XkeysLed, source: XkeysLedSource) {
        match led {
            XkeysLed::Green => self.led_green = source,
            XkeysLed::Red => self.led_red = source,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_has_58_keys() {
        let count = (0..72u8).filter(|&i| key_position(i).is_some()).count();
        assert_eq!(count, 58);
    }

    #[test]
    fn key_positions_match_hardware_map() {
        // Row 1, button 9 → byte 8, bit 0. Row 7, button 1 → byte 0, bit 6.
        assert_eq!(key_position(64), Some((1, 9)));
        assert_eq!(key_position(6), Some((7, 1)));
        // Byte 8 only carries rows 1-2.
        assert_eq!(key_position(66), None);
        assert_eq!(key_index(3, 3), 27);
    }

    #[test]
    fn action_ids_round_trip() {
        for action in XkeysAction::all() {
            assert_eq!(XkeysAction::from_id(&action.id()), Some(action));
        }
    }

    #[test]
    fn only_safe_actions_repeat() {
        for action in [
            XkeysAction::DeckPlayPause,
            XkeysAction::DeckStop,
            XkeysAction::QueuePlay(1),
            XkeysAction::ToggleAutomix,
            XkeysAction::InstantPlay(1),
            XkeysAction::QueueClear,
            XkeysAction::QueueRemove,
            XkeysAction::QueuePlaySelected,
            XkeysAction::QueuePreviewSelected,
            XkeysAction::DeckPlay,
            XkeysAction::DeckPause,
            XkeysAction::LockInterface,
        ] {
            assert_eq!(action.repeat_interval(), None, "{action}");
        }
        assert!(XkeysAction::SearchSelectNext.repeat_interval().is_some());
        assert!(XkeysAction::DeckForward.repeat_interval().is_some());
    }

    #[test]
    fn unknown_bindings_survive_round_trip() {
        let json = r#"{"bindings":{"3":"future.action","4":"deck.stop"}}"#;
        let config: XkeysConfig = serde_json::from_str(json).expect("valid config");
        assert_eq!(config.action(3), XkeysAction::None);
        assert_eq!(config.action(4), XkeysAction::DeckStop);
        assert_eq!(config.led_green, XkeysLedSource::DeckPlaying);
        let saved = serde_json::to_string(&config).expect("serialisable");
        assert!(saved.contains("future.action"));
    }
}
