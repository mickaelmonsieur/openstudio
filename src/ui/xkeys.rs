use super::styles::{accent_purple, panel_style, rgb, search_pick_list_style, text_color};
use crate::xkeys::{
    key_index, key_position, XkeysAction, XkeysConfig, XkeysLed, XkeysLedSource, ROW_LENGTHS,
};
use crate::{App, Message};
use iced::widget::{button, column, container, pick_list, row, text, Column, Container, Space};
use iced::{Alignment, Background, Border, Color, Element, Length};
use iced_fonts::{Bootstrap, BOOTSTRAP_FONT};

const KEY_WIDTH: f32 = 74.0;
const KEY_HEIGHT: f32 = 40.0;
const KEY_SPACING: f32 = 6.0;

impl App {
    pub(crate) fn xkeys_dialog<'a>(
        &'a self,
        draft: &'a XkeysConfig,
        selected: Option<u8>,
    ) -> Container<'a, Message> {
        let status = self.xkeys_status_label();
        let status_color = if !self.xkeys_connected {
            rgb(220, 160, 80)
        } else if self.xkeys_program_switch {
            rgb(220, 100, 80)
        } else {
            rgb(100, 200, 120)
        };

        let mut grid = Column::new().spacing(KEY_SPACING);
        for (row_index, &length) in ROW_LENGTHS.iter().enumerate() {
            let mut keys = row![].spacing(KEY_SPACING);
            for column_index in 0..length {
                let key = key_index(row_index as u8, column_index);
                keys = keys.push(self.xkeys_key_cap(key, draft.action(key), selected == Some(key)));
            }
            grid = grid.push(keys);
        }

        let selection: Element<'_, Message> = match selected {
            Some(key) => {
                let (row_number, column_number) = key_position(key).unwrap_or((0, 0));
                row![
                    text(format!("Row {row_number} · Key {column_number}"))
                        .size(12)
                        .style(text_color(rgb(226, 238, 245)))
                        .width(Length::Fixed(110.0)),
                    pick_list(
                        XkeysAction::all(),
                        Some(draft.action(key)),
                        Message::XkeysAssign,
                    )
                    .padding(5)
                    .text_size(12)
                    .width(Length::Fixed(280.0))
                    .style(search_pick_list_style),
                    self.dialog_button(
                        "Clear",
                        Message::XkeysAssign(XkeysAction::None),
                        rgb(62, 83, 97)
                    ),
                ]
                .spacing(10)
                .align_y(Alignment::Center)
                .into()
            }
            None => text("Press a key on the X-keys, or click one above, to assign an action.")
                .size(12)
                .style(text_color(rgb(135, 155, 168)))
                .into(),
        };

        let led_picker = |label: &'static str, led: XkeysLed, color: Color| {
            row![
                text(Bootstrap::CircleFill.to_string())
                    .font(BOOTSTRAP_FONT)
                    .size(12)
                    .style(text_color(color)),
                text(label)
                    .size(12)
                    .style(text_color(rgb(160, 180, 195)))
                    .width(Length::Fixed(44.0)),
                pick_list(XkeysLedSource::ALL, Some(draft.led(led)), move |source| {
                    Message::XkeysLedChanged(led, source)
                })
                .padding(5)
                .text_size(12)
                .width(Length::Fixed(190.0))
                .style(search_pick_list_style),
            ]
            .spacing(6)
            .align_y(Alignment::Center)
        };
        let leds = row![
            led_picker("Green", XkeysLed::Green, rgb(100, 200, 120)),
            led_picker("Red", XkeysLed::Red, rgb(220, 90, 80)),
        ]
        .spacing(24);

        container(
            column![
                row![
                    text(Bootstrap::KeyboardFill.to_string())
                        .font(BOOTSTRAP_FONT)
                        .size(16)
                        .style(text_color(rgb(100, 140, 170))),
                    text("X-keys")
                        .size(18)
                        .style(text_color(rgb(226, 238, 245))),
                    Space::with_width(Length::Fill),
                    text(status).size(12).style(text_color(status_color)),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
                self.audio_processing_fieldset("Keys", grid.into()),
                self.audio_processing_fieldset("Assignment", selection),
                self.audio_processing_fieldset("Indicator LEDs", leds.into()),
                row![
                    Space::with_width(Length::Fill),
                    self.dialog_button("Cancel", Message::DialogCancel, rgb(62, 83, 97)),
                    self.dialog_button("OK", Message::XkeysSave, accent_purple()),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            ]
            .spacing(10),
        )
        .width(Length::Fixed(760.0))
        .padding(12)
        .style(panel_style(rgb(31, 46, 55), accent_purple()))
    }

    fn xkeys_key_cap(&self, key: u8, action: XkeysAction, selected: bool) -> Element<'_, Message> {
        let pressed = self.xkeys_pressed.contains(&key);
        let assigned = action != XkeysAction::None;
        let (background, border) = if pressed {
            (rgb(60, 130, 80), rgb(100, 200, 120))
        } else if selected {
            (rgb(58, 36, 83), accent_purple())
        } else if assigned {
            (rgb(45, 66, 80), rgb(70, 95, 112))
        } else {
            (rgb(36, 47, 55), rgb(54, 70, 82))
        };
        let label_color = if assigned {
            rgb(226, 238, 245)
        } else {
            rgb(90, 108, 120)
        };
        let label = if assigned {
            action.short_label()
        } else {
            String::from("·")
        };

        button(
            container(text(label).size(11).style(text_color(label_color)))
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill),
        )
        .width(Length::Fixed(KEY_WIDTH))
        .height(Length::Fixed(KEY_HEIGHT))
        .padding(2)
        .on_press(Message::XkeysSelectKey(key))
        .style(move |_, status| button::Style {
            background: Some(Background::Color(match status {
                button::Status::Hovered if !pressed && !selected => rgb(52, 72, 86),
                _ => background,
            })),
            text_color: Color::WHITE,
            border: Border {
                color: border,
                width: if selected { 2.0 } else { 1.0 },
                radius: 4.0.into(),
            },
            ..Default::default()
        })
        .into()
    }
}
