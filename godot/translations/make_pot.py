"""Collects the texts of the app in groovetrace.pot. Run it with `./build.sh pot`.

Godot translates the fixed texts of buttons, labels and dialogs by itself, so they stand in the scripts without `tr()`.
That is why this takes every text that reads like one, not only those in `tr()`.
"""
import re
from pathlib import Path

HERE = Path(__file__).parent
TEXT = r'"(?:[^"\\\n]|\\.)*"'
JOINED = re.compile(rf'{TEXT}(?:\s*\\?\s*\+\s*{TEXT})*')
PLURAL = re.compile(rf'tr_n\(({TEXT}), ({TEXT})')
SKIPPED_LINE = re.compile(r'^\s*(?:##?[^"]*$|#|print|push_|const \w+ := preload)')
# Paths, names of settings and of Android's things, shader and file patterns.
NOT_A_TEXT = re.compile(r'res://|user://|^https://|^\*\.|^[\w.]*_[\w.]*$|^android\.|^[^A-Za-z]*$|^(?:%[-+.\d]*[dsf]|[^A-Za-z%])*$'
    r'|^[A-G][#♯♭]?\d?$|^(?:E A D G B E|dB|Android|Zuletzt|is back)$')
# What doesn't read like a text, and the buttons that Godot's dialogs bring along.
ALSO = {text: [None, ["main.gd"]] for text in ("built-in", "headset", "OK", "Cancel")} | {"none": [None, ["key_button.gd"]]}


def content(literals: str) -> str:
    return "".join(t[1:-1] for t in re.findall(TEXT, literals))


def texts(script: str):
    """(line, text, plural or None) in the order they stand in the script."""
    kept = "\n".join("" if SKIPPED_LINE.match(line) else line for line in script.split("\n"))
    plurals = {content(m[1]): content(m[2]) for m in PLURAL.finditer(kept)}
    for m in JOINED.finditer(kept):
        text = content(m[0])
        asked = re.search(r'\btr\($', kept[:m.start()]) or text in plurals
        reads_like_one = re.search(r'[A-Z]|[a-z…,] ', text) and not NOT_A_TEXT.search(text)
        if (asked or reads_like_one) and text not in plurals.values():
            yield kept.count("\n", 0, m.start()) + 1, text, plurals.get(text)


def main() -> None:
    found: dict = {}
    for path in sorted(HERE.parent.glob("*.gd")):
        for _, text, plural in texts(path.read_text(encoding="utf-8")):
            entry = found.setdefault(text, [plural, []])
            if path.name not in entry[1]:
                entry[1].append(path.name)
    found |= ALSO
    out = ['msgid ""', 'msgstr ""', '"Project-Id-Version: GrooveTrace\\n"', '"MIME-Version: 1.0\\n"',
        '"Content-Type: text/plain; charset=UTF-8\\n"', '"Content-Transfer-Encoding: 8bit\\n"',
        '"Plural-Forms: nplurals=2; plural=(n != 1);\\n"', ""]
    for text, (plural, files) in found.items():
        out.append("#: " + " ".join(files))
        if "%" in text:
            out.append("#, c-format")
        out.append(f'msgid "{text}"')
        out += [f'msgid_plural "{plural}"', 'msgstr[0] ""', 'msgstr[1] ""', ""] if plural else ['msgstr ""', ""]
    (HERE / "groovetrace.pot").write_text("\n".join(out), encoding="utf-8")
    print(f"{len(found)} texts")


main()
