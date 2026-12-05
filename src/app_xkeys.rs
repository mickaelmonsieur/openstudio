use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use iced::{Subscription, Task};

use crate::app_constants::{AUX_PLAYER_IDS, INSTANT_PLAYER_ID, PREVIEW_PLAYER_ID};
use crate::xkeys::{XkeysAction, XkeysCommand, XkeysEvent, XkeysLed, XkeysLedSource, REPEAT_DELAY};
use crate::{audio, App, Dialog, Message};

/// A held key whose action repeats (see `XkeysAction::repeat_interval`).
#[derive(Debug, Clone, Copy)]
pub(crate) struct XkeysRepeat {
    key: u8,
    next_at: Instant,
}

impl App {
    pub(crate) fn handle_xkeys_event(&mut self, event: XkeysEvent) -> Task<Message> {
        match event {
            XkeysEvent::Connected => {
                self.xkeys_connected = true;
                Task::none()
            }
            XkeysEvent::Disconnected => {
                self.xkeys_connected = false;
                self.xkeys_pressed.clear();
                self.xkeys_repeat = None;
                Task::none()
            }
            XkeysEvent::ProgramSwitch(on) => {
                self.xkeys_program_switch = on;
                Task::none()
            }
            XkeysEvent::KeyUp(key) => {
                self.xkeys_pressed.remove(&key);
                if self.xkeys_repeat.is_some_and(|repeat| repeat.key == key) {
                    self.xkeys_repeat = None;
                }
                Task::none()
            }
            XkeysEvent::KeyDown(key) => {
                // A double key cap closes two switches in the same report:
                // only the first one (top/left) counts as the pressed key.
                let first_of_chord = self.xkeys_pressed.is_empty();
                self.xkeys_pressed.insert(key);

                if let Some(Dialog::Xkeys { selected, .. }) = &mut self.dialog {
                    if first_of_chord {
                        *selected = Some(key);
                    }
                    return Task::none();
                }
                // Same rule as the mouse: nothing goes through a locked
                // interface or an open dialog.
                if self.is_locked || self.dialog.is_some() {
                    return Task::none();
                }
                let action = self.app_config.xkeys.action(key);
                // The last pressed key owns the repeat.
                self.xkeys_repeat = action.repeat_interval().map(|_| XkeysRepeat {
                    key,
                    next_at: Instant::now() + REPEAT_DELAY,
                });
                match xkeys_action_message(action) {
                    Some(message) => self.handle_message(message),
                    None => Task::none(),
                }
            }
        }
    }

    /// Fires the held key's action again once its repeat time has come.
    pub(crate) fn xkeys_repeat_tick(&mut self) -> Task<Message> {
        let Some(repeat) = self.xkeys_repeat else {
            return Task::none();
        };
        if self.is_locked || self.dialog.is_some() {
            self.xkeys_repeat = None;
            return Task::none();
        }
        let now = Instant::now();
        if now < repeat.next_at {
            return Task::none();
        }
        let action = self.app_config.xkeys.action(repeat.key);
        let Some(interval) = action.repeat_interval() else {
            self.xkeys_repeat = None;
            return Task::none();
        };
        self.xkeys_repeat = Some(XkeysRepeat {
            key: repeat.key,
            next_at: now + interval,
        });
        match xkeys_action_message(action) {
            Some(message) => self.handle_message(message),
            None => Task::none(),
        }
    }

    pub(crate) fn xkeys_repeat_subscription(&self) -> Subscription<Message> {
        if self.xkeys_repeat.is_some() {
            iced::time::every(Duration::from_millis(30)).map(|_| Message::XkeysRepeatTick)
        } else {
            Subscription::none()
        }
    }

    pub(crate) fn open_xkeys_dialog(&mut self) {
        self.dialog = Some(Dialog::Xkeys {
            draft: self.app_config.xkeys.clone(),
            selected: None,
        });
    }

    pub(crate) fn select_xkeys_key(&mut self, key: u8) {
        if let Some(Dialog::Xkeys { selected, .. }) = &mut self.dialog {
            *selected = Some(key);
        }
    }

    pub(crate) fn assign_xkeys_action(&mut self, action: XkeysAction) {
        if let Some(Dialog::Xkeys {
            draft,
            selected: Some(key),
        }) = &mut self.dialog
        {
            draft.set_action(*key, action);
        }
    }

    pub(crate) fn set_xkeys_led_source(&mut self, led: XkeysLed, source: XkeysLedSource) {
        if let Some(Dialog::Xkeys { draft, .. }) = &mut self.dialog {
            draft.set_led(led, source);
        }
    }

    pub(crate) fn save_xkeys_dialog(&mut self) -> Task<Message> {
        let Some(Dialog::Xkeys { draft, .. }) = &self.dialog else {
            return Task::none();
        };
        let mut cfg = self.app_config.clone();
        cfg.xkeys = draft.clone();
        self.app_config = cfg.clone();
        self.dialog = None;
        let Some(db) = self.db.clone() else {
            return Task::none();
        };
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || db.save_config(&cfg).map_err(|e| e.to_string()))
                    .await
                    .unwrap_or_else(|e| Err(e.to_string()))
            },
            Message::ConfigSaved,
        )
    }

    /// LED state follows the saved configuration, or the draft while the
    /// X-keys dialog is open so that changes can be previewed.
    pub(crate) fn sync_xkeys_leds(&mut self) {
        if !self.xkeys_connected {
            self.xkeys_leds = None;
            return;
        }
        let config = match &self.dialog {
            Some(Dialog::Xkeys { draft, .. }) => draft,
            _ => &self.app_config.xkeys,
        };
        let leds = (
            self.xkeys_led_lit(config.led_green),
            self.xkeys_led_lit(config.led_red),
        );
        if self.xkeys_leds != Some(leds) {
            self.xkeys_leds = Some(leds);
            let _ = self.xkeys_tx.send(XkeysCommand::SetLeds {
                green: leds.0,
                red: leds.1,
            });
        }
    }

    fn xkeys_led_lit(&self, source: XkeysLedSource) -> bool {
        match source {
            XkeysLedSource::Off => false,
            XkeysLedSource::DeckPlaying => self.ui_playing(),
            XkeysLedSource::AutomixEnabled => self.autodj_enabled,
            XkeysLedSource::InstantPlaying => self.audio.player(INSTANT_PLAYER_ID).is_playing(),
            XkeysLedSource::AuxPlaying => AUX_PLAYER_IDS
                .iter()
                .any(|&id| self.audio.player(id).is_playing()),
            XkeysLedSource::PreviewPlaying => self.audio.player(PREVIEW_PLAYER_ID).is_playing(),
            XkeysLedSource::EncoderStreaming => {
                self.streaming_status().starts_with("Connected - streaming")
            }
            XkeysLedSource::Locked => self.is_locked,
            XkeysLedSource::Connected => true,
        }
    }

    pub(crate) fn xkeys_status_label(&self) -> String {
        match (self.xkeys_connected, self.xkeys_program_switch) {
            (false, _) => String::from("Not detected"),
            (true, false) => String::from("Connected - Professional SE"),
            (true, true) => String::from("Connected - side switch in program position"),
        }
    }

    pub(crate) fn shutdown_xkeys(&mut self) {
        let _ = self.xkeys_tx.send(XkeysCommand::Shutdown);
    }

    pub(crate) fn xkeys_subscription(&self) -> Subscription<Message> {
        let receiver = Arc::clone(&self.xkeys_rx);

        Subscription::run_with_id(
            "openstudio-xkeys",
            iced::stream::channel(100, move |mut output| async move {
                use iced::futures::SinkExt;

                let rx = {
                    let Ok(mut guard) = receiver.lock() else {
                        return;
                    };
                    guard.take()
                };
                let Some(rx) = rx else {
                    return;
                };
                let rx = Arc::new(Mutex::new(rx));

                loop {
                    let event = tokio::task::spawn_blocking({
                        let rx = Arc::clone(&rx);
                        move || {
                            let Ok(guard) = rx.lock() else {
                                return None;
                            };
                            guard.recv().ok()
                        }
                    })
                    .await;

                    match event {
                        Ok(Some(event)) => {
                            if output.send(Message::Xkeys(event)).await.is_err() {
                                break;
                            }
                        }
                        _ => break,
                    }
                }
            }),
        )
    }
}

/// Same messages as the corresponding buttons of the main interface.
fn xkeys_action_message(action: XkeysAction) -> Option<Message> {
    let slot = |n: u8| usize::from(n.saturating_sub(1));
    Some(match action {
        XkeysAction::None => return None,
        XkeysAction::DeckPlayPause => Message::TogglePlay,
        XkeysAction::DeckPlay => Message::DeckPlay,
        XkeysAction::DeckPause => Message::DeckPause,
        XkeysAction::DeckStop => Message::Stop,
        XkeysAction::DeckRestart => Message::Restart,
        XkeysAction::DeckRewind => Message::Seek(-5000),
        XkeysAction::DeckForward => Message::Seek(5000),
        XkeysAction::ToggleAutomix => Message::ToggleAutoDj,
        XkeysAction::QueuePlay(n) => Message::QueuePlayNow(slot(n)),
        XkeysAction::QueueSelectPrevious => Message::QueueSelectStep(-1),
        XkeysAction::QueueSelectNext => Message::QueueSelectStep(1),
        XkeysAction::QueuePreviewSelected => Message::QueuePreviewSelected,
        XkeysAction::QueuePlaySelected => Message::QueuePlaySelected,
        XkeysAction::QueueMoveUp => Message::QueueMoveUp,
        XkeysAction::QueueMoveDown => Message::QueueMoveDown,
        XkeysAction::QueueMoveTop => Message::QueueMoveTop,
        XkeysAction::QueueMoveBottom => Message::QueueMoveBottom,
        XkeysAction::QueueInsert => Message::QueueInsertTrack,
        XkeysAction::QueueReplace => Message::QueueReplaceTrack,
        XkeysAction::QueueRemove => Message::QueueRemoveEntry,
        XkeysAction::QueueClear => Message::QueueClearAll,
        XkeysAction::QueueReload => Message::QueueReload,
        XkeysAction::InstantPlay(n) => Message::InstantSlotPressed(slot(n)),
        XkeysAction::InstantStop => Message::InstantStop,
        XkeysAction::InstantPreviousPage => Message::InstantPreviousPage,
        XkeysAction::InstantNextPage => Message::InstantNextPage,
        XkeysAction::AuxPlay(n) => Message::AuxPlay(slot(n)),
        XkeysAction::AuxStop(n) => Message::AuxStop(slot(n)),
        XkeysAction::AuxToggleLoop(n) => Message::AuxToggleLoop(slot(n)),
        XkeysAction::SearchSelectPrevious => Message::SearchSelectStep(-1),
        XkeysAction::SearchSelectNext => Message::SearchSelectStep(1),
        XkeysAction::SearchFirstPage => Message::SearchFirstPage,
        XkeysAction::SearchPreviousPage => Message::SearchPreviousPage,
        XkeysAction::SearchNextPage => Message::SearchNextPage,
        XkeysAction::SearchLastPage => Message::SearchLastPage,
        XkeysAction::SearchPreviewPlay => Message::SearchPreviewPlay,
        XkeysAction::SearchPreviewStop => Message::PreviewStop,
        XkeysAction::SearchPreviewForward => Message::Player(
            audio::PlayerId::Preview,
            audio::PlayerCommand::SeekRelative(5000),
        ),
        XkeysAction::ShowSearch => Message::ShowSearch,
        XkeysAction::ShowInstantPlayers => Message::ShowInstantPlayers,
        XkeysAction::LockInterface => Message::LockInterface,
    })
}
