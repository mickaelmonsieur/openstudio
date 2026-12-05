# X-keys Control Surface

The player can be driven from an **X-keys Professional SE** (P.I. Engineering,
58 keys, VID `05F3`, PID `0291`). Each key sends the same action as the
corresponding button of the main interface, and the two indicator LEDs show
player state.

The HID protocol of the SE line (input report, LED output report, side switch,
double caps) was mapped for this integration and is documented separately in
the public [xkeys-se](https://github.com/mickaelmonsieur/xkeys-se) repository.

## How It Works

- `src/xkeys.rs`: a background `hidapi` thread that opens the keypad, reconnects
  every 2 s when it is unplugged, emits key down/up events and drives the LEDs.
  The action catalogue and the LED sources are defined here.
- `src/app_xkeys.rs`: routes key events to the existing iced `Message`s, handles
  hold-to-repeat and LED synchronisation.
- `src/ui/xkeys.rs`: the configuration dialog.
- Linux builds use the pure-Rust `hidraw` backend of `hidapi`
  (`linux-native-basic-udev`), so no libudev is needed at build time. The user
  needs access to the device node: see the udev rule in the xkeys-se repository.

Keys are identified by `index = column * 8 + row` (0-based): column = byte of
the input report (0–8, left to right), row = bit (0–6, top to bottom).

## Behaviour

- Keys are **ignored while the interface is locked** or a dialog is open, like
  the mouse. The keypad can lock the interface (`ui.lock`) but never unlock it:
  unlocking always requires a login.
- **Double caps** press two switches at once; only the first key of the chord
  (top or left) is used, so bind the action to that key.
- **Hold to repeat** (after 400 ms) only applies to actions where repeating is
  safe: seek ±5 s and preview +5 s (every 200 ms), queue and search selection
  (90 ms), search pages (300 ms), queue move up/down (250 ms). Play, Stop,
  LAUNCH, CLEAR, REMOVE and other one-shot actions never repeat; this is
  covered by a unit test.
- The **side switch** (program position) is reported in the dialog but has no
  action.
- No queue row is selected at startup, so REMOVE and REPLACE never act on a
  track the operator did not choose. The first ▲/▼ press selects row 1.

## Configuration

Admin users open the dialog with the keyboard icon in the toolbar:

1. Press a key on the X-keys (or click it in the grid) to select it.
2. Choose its action in the list, or **Clear** it.
3. Choose what each LED shows.
4. **OK** saves to the database.

While the dialog is open, pressed keys light up in the grid and the LEDs
preview the draft settings.

The configuration is stored as JSON in `configurations.xkeys_config`:

```json
{
  "bindings": { "38": "deck.play", "22": "deck.stop", "6": "automix.toggle" },
  "led_green": "deck_playing",
  "led_red": "automix_enabled"
}
```

Unknown action ids are kept as-is, so a configuration written by a newer
version survives an older one.

### Action Ids

| Group | Ids |
|---|---|
| Deck | `deck.play_pause`, `deck.play` (never pauses), `deck.pause`, `deck.stop`, `deck.restart`, `deck.rewind`, `deck.forward` |
| Automix | `automix.toggle` |
| Queue | `queue.play.<n>`, `queue.select_previous`, `queue.select_next`, `queue.preview_selected`, `queue.play_selected`, `queue.move_up`, `queue.move_down`, `queue.move_top`, `queue.move_bottom`, `queue.insert`, `queue.replace`, `queue.remove`, `queue.clear`, `queue.reload` |
| Instant | `instant.play.<n>`, `instant.stop`, `instant.page_previous`, `instant.page_next` |
| AUX | `aux.play.<n>`, `aux.stop.<n>`, `aux.loop.<n>` |
| Search | `search.select_previous`, `search.select_next`, `search.page_first`, `search.page_previous`, `search.page_next`, `search.page_last`, `search.preview_play`, `search.preview_stop`, `search.preview_forward` |
| Views | `view.search`, `view.instant` |
| Interface | `ui.lock` |

### LED Sources

`off`, `deck_playing`, `automix_enabled`, `instant_playing`, `aux_playing`,
`preview_playing`, `encoder_streaming`, `locked`, `connected` (always on while
the keypad is connected).

## Default Keymap

`migrations/0002_seed.sql` seeds a keymap that uses all 52 key positions of a
unit fitted with six double caps (rows 4+5 at keys 4 and 5, and four
horizontal doubles on row 7). The green LED shows the deck playing, the red LED
shows automix.

```
        1          2          3          4          5          6          7          8          9
r1  Queue ▲    Queue ▼    Queue Pre  Pre ■      Pre +5 s   Top        Bottom     LAUNCH     LOCK
r2  Restart    −5 s       +5 s       PAUSE      INSERT     REPLACE    REMOVE     CLEAR      RELOAD
r3  Inst 1     Inst 2     Inst 9     Inst 10    ◀ Page     Page ▶     AUX1 ▶     AUX1 ■
r4  Inst 3     Inst 4     Inst Pg−   ┌ Inst  ┐  ┌ PRE-  ┐  Search ▲   AUX2 ▶     AUX2 ■
r5  Inst 5     Inst 6     Inst Pg+   └ STOP  ┘  └ LISTEN┘  Search ▼   AUX3 ▶     AUX3 ■
r6  Inst 7     Inst 8     Search     Instant    Pre ■      Pre +5 s   Queue ↑    Queue ↓
r7  [ AUTOMIX           ] [ STOP              ] [ PLAY              ] [ NEXT (queue item 1) ]
```

A printable A4 sheet of this keymap is in
[xkeys/keymap-openstudio.pdf](xkeys/keymap-openstudio.pdf) (French labels).
To print your own keymap, export it from the database and run the generator:

```sh
psql -At -c "SELECT xkeys_config FROM configurations LIMIT 1" > keymap.json
python3 docs/xkeys/print_keymap.py keymap.json keymap.html
# then print keymap.html to PDF (A4 landscape)
```
