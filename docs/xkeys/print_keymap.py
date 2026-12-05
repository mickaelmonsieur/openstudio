"""Printable sheet (A4 landscape HTML) of the OpenStudio X-keys keymap.

Usage: python3 print_keymap.py keymap.json keymap.html
keymap.json is the content of configurations.xkeys_config (see docs/xkeys.md).
Print the HTML to PDF from a browser, or with Chrome headless:
  chrome --headless --print-to-pdf=keymap.pdf --no-pdf-header-footer keymap.html
Key labels are in French, as on the printed sheet used in the studio.
"""

import html
import json
import sys

ROW_LENGTHS = [9, 9, 8, 8, 8, 8, 8]

# Touches doubles : (rangée, colonne) de l'interrupteur câblé → (rowspan, colspan).
# Rangées/colonnes 1-based, comme sur le pupitre.
DOUBLES = {(4, 4): (2, 1), (4, 5): (2, 1), (7, 1): (1, 2), (7, 3): (1, 2), (7, 5): (1, 2), (7, 7): (1, 2)}
COVERED = {(5, 4), (5, 5), (7, 2), (7, 4), (7, 6), (7, 8)}

FAMILIES = {
    "deck": ("Deck", "#dbe9f7"),
    "automix": ("Automix", "#fde3c8"),
    "queue": ("File d'attente", "#ececec"),
    "instant": ("Instant", "#fff3c4"),
    "aux": ("AUX", "#d9f2df"),
    "search": ("Recherche / pré-écoute", "#ebe0f7"),
    "view": ("Vue", "#e2eef0"),
    "ui": ("Interface", "#f6d5d5"),
}


def describe(action_id):
    """(titre, sous-titre, famille) pour une action."""
    parts = action_id.split(".")
    fam = parts[0]
    n = parts[-1] if parts[-1].isdigit() else ""
    table = {
        "deck.play_pause": ("PLAY / PAUSE", "deck"),
        "deck.play": ("PLAY", "deck · jamais de pause"),
        "deck.pause": ("PAUSE", "deck"),
        "ui.lock": ("VERROUILLER", "interface"),
        "deck.stop": ("STOP", "deck"),
        "deck.restart": ("Restart", "deck"),
        "deck.rewind": ("−5 s", "deck"),
        "deck.forward": ("+5 s", "deck"),
        "automix.toggle": ("AUTOMIX", "on / off"),
        "instant.stop": ("STOP", "instant"),
        "instant.page_previous": ("Page −", "instant"),
        "instant.page_next": ("Page +", "instant"),
        "search.select_previous": ("▲", "recherche"),
        "search.select_next": ("▼", "recherche"),
        "search.page_first": ("|◀", "1re page recherche"),
        "search.page_previous": ("◀ Page", "recherche"),
        "search.page_next": ("Page ▶", "recherche"),
        "search.page_last": ("▶|", "dernière page"),
        "search.preview_play": ("PRÉ-ÉCOUTE", "titre sélectionné"),
        "search.preview_stop": ("Pré ■", "stop pré-écoute"),
        "search.preview_forward": ("Pré +5 s", "pré-écoute"),
        "view.search": ("Recherche", "afficher"),
        "view.instant": ("Instant", "afficher"),
        "queue.play.1": ("NEXT", "titre 1 de la file"),
        "queue.move_up": ("File ↑", "monter le titre sélectionné"),
        "queue.move_top": ("Tout en haut", "titre sélectionné file"),
        "queue.move_bottom": ("Tout en bas", "titre sélectionné file"),
        "queue.select_previous": ("▲", "file"),
        "queue.select_next": ("▼", "file"),
        "queue.preview_selected": ("Pré-écoute", "titre sélectionné file"),
        "queue.play_selected": ("LANCER", "titre sélectionné file"),
        "queue.insert": ("INSERT", "titre recherche → file"),
        "queue.replace": ("REPLACE", "remplacer le titre"),
        "queue.remove": ("REMOVE", "retirer le titre"),
        "queue.clear": ("CLEAR", "vider la file !"),
        "queue.reload": ("RELOAD", "recharger la file"),
        "queue.move_down": ("File ↓", "descendre le titre sélectionné"),
    }
    if action_id in table:
        title, sub = table[action_id]
        return title, sub, fam
    if fam == "queue":
        return f"File {n}", "lancer", fam
    if fam == "instant":
        return f"Inst {n}", "", fam
    if fam == "aux":
        verb = {"play": "▶", "stop": "■", "loop": "↻ boucle"}[parts[1]]
        return f"AUX {n}", verb, fam
    return action_id, "", "view"


def build(config):
    bindings = {int(k): v for k, v in config.get("bindings", {}).items()}
    cells = []
    for r, length in enumerate(ROW_LENGTHS, start=1):
        for c in range(1, length + 1):
            if (r, c) in COVERED:
                continue
            rowspan, colspan = DOUBLES.get((r, c), (1, 1))
            index = (c - 1) * 8 + (r - 1)
            action = bindings.get(index)
            style = f"grid-row:{r + (1 if r >= 3 else 0)} / span {rowspan};grid-column:{c} / span {colspan};"
            classes = ["key"]
            if rowspan > 1 or colspan > 1:
                classes.append("double")
            if action:
                title, sub, fam = describe(action)
                style += f"background:{FAMILIES.get(fam, FAMILIES['view'])[1]};"
                inner = f'<span class="t">{html.escape(title)}</span>'
                if sub:
                    inner += f'<span class="s">{html.escape(sub)}</span>'
            else:
                classes.append("free")
                inner = ""
            cells.append(f'<div class="{" ".join(classes)}" style="{style}">{inner}</div>')

    legend = "".join(
        f'<span class="lg"><i style="background:{color}"></i>{html.escape(name)}</span>'
        for name, color in FAMILIES.values()
    )
    leds = {
        "off": "éteint", "deck_playing": "deck en lecture", "automix_enabled": "automix actif",
        "instant_playing": "instant en lecture", "aux_playing": "un AUX en lecture",
        "preview_playing": "pré-écoute en cours", "encoder_streaming": "encodeur en diffusion",
        "locked": "interface verrouillée", "connected": "toujours allumé",
    }
    green = leds.get(config.get("led_green", ""), config.get("led_green", ""))
    red = leds.get(config.get("led_red", ""), config.get("led_red", ""))

    return f"""<!doctype html>
<html lang="fr"><head><meta charset="utf-8"><title>OpenStudio · X-keys</title>
<style>
@page {{ size: A4 landscape; margin: 12mm; }}
* {{ box-sizing: border-box; }}
body {{ margin: 0; font: 10pt -apple-system, "Helvetica Neue", Arial, sans-serif; color: #222; }}
header {{ display: flex; align-items: baseline; justify-content: space-between; margin-bottom: 5mm; }}
h1 {{ font-size: 16pt; margin: 0; font-weight: 600; }}
.meta {{ color: #666; font-size: 9pt; }}
.board {{ display: grid; grid-template-columns: repeat(9, 1fr); grid-template-rows: repeat(2, 17mm) 4mm repeat(5, 17mm);
          gap: 2.2mm; padding: 4mm; border: 0.4mm solid #999; border-radius: 3mm; }}
.key {{ border: 0.35mm solid #555; border-radius: 1.6mm; display: flex; flex-direction: column;
        align-items: center; justify-content: center; text-align: center; padding: 1mm; line-height: 1.1; }}
.key .t {{ font-size: 11pt; font-weight: 600; }}
.key .s {{ font-size: 7.5pt; color: #555; margin-top: 0.6mm; }}
.double {{ border-width: 0.6mm; }}
.double .t {{ font-size: 15pt; letter-spacing: 0.02em; }}
.free {{ border: 0.3mm dashed #bbb; background: none; }}
.gap {{ grid-row: 3; grid-column: 1 / span 9; border-top: 0.3mm dotted #bbb; align-self: center; }}
footer {{ display: flex; justify-content: space-between; gap: 6mm; margin-top: 5mm; font-size: 9pt; color: #444; flex-wrap: wrap; }}
.lg {{ margin-right: 4mm; white-space: nowrap; }}
.lg i {{ display: inline-block; width: 3.2mm; height: 3.2mm; border: 0.25mm solid #777; border-radius: 0.6mm; margin-right: 1.2mm; vertical-align: -0.5mm; }}
.dot {{ display: inline-block; width: 3mm; height: 3mm; border-radius: 50%; border: 0.3mm solid #555; margin: 0 1mm 0 3mm; vertical-align: -0.4mm; }}
</style></head><body>
<header><h1>OpenStudio · X-keys Professional SE</h1>
<span class="meta">Touches bloquées quand l'interface est verrouillée ou qu'un dialogue est ouvert</span></header>
<div class="board">{''.join(cells)}<div class="gap"></div></div>
<footer><div>{legend}</div>
<div>Voyants :<span class="dot" style="background:#9fd8a8"></span>vert = {html.escape(green)}
<span class="dot" style="background:#f0a59c"></span>rouge = {html.escape(red)}</div></footer>
</body></html>
"""


if __name__ == "__main__":
    with open(sys.argv[1], encoding="utf-8") as source:
        config = json.load(source)
    with open(sys.argv[2], "w", encoding="utf-8") as target:
        target.write(build(config))
