extends PanelContainer
## Where the notes of the song's key lie on the guitar or the bass, frets 0 to 12, with root, third and fifth in
## colour, on a dark glass before the flower. The key follows the parts, or stays one chosen here; major and relative
## minor have the same notes.

const Ui = preload("res://ui.gd")
const Dial = preload("res://dial.gd")
const ROOT := Dial.MAJOR_KEY
const THIRD := Color(0.45, 0.85, 0.5)
const FIFTH := Color(0.45, 0.65, 1.0)
const OTHER := Color(0.25, 0.31, 0.37)
const SHARPS := ["C", "C♯", "D", "D♯", "E", "F", "F♯", "G", "G♯", "A", "A♯", "B"]
const FLATS := ["C", "D♭", "D", "E♭", "E", "F", "G♭", "G", "A♭", "A", "B♭", "B"]
const MAJOR_STEPS := [0, 2, 4, 5, 7, 9, 11]
const MINOR_STEPS := [0, 2, 3, 5, 7, 8, 10]
## The open strings, the highest first.
const GUITAR := [4, 11, 7, 2, 9, 4]
const BASS := [7, 2, 9, 4]
const FRETS := 12
const MARKED := [3, 5, 7, 9, 12]
const STRING_GAP := 30.0
const NOTE_R := 14.5
## Beside the nut, for the open strings.
const OPEN := 2.0 * NOTE_R + 8.0
## Below the strings: the numbers of the frets and what the colours mean.
const BELOW := 64.0
const BUTTON_HEIGHT := 56.0

## Guitar or bass was chosen.
signal bass_chosen(on: bool)

var _keys := OptionButton.new()
var _major: Button
var _minor: Button
var _instrument: Button
var _neck := Control.new()
## Where the key is on the circle of fifths, -1 while it is unsure, and whether it is shown as the minor one.
var _key := -1
var _is_minor := false
## Major or minor was chosen by hand, until the key changes.
var _by_hand := false
var _bass := false


func setup(bass: bool) -> void:
	add_theme_stylebox_override("panel", Ui.box(Color(0.0, 0.0, 0.0, 0.6), 24, Color(0, 0, 0, 0), 0, 12))
	var column := Ui.column(self, 8)
	var row := Ui.row(column, 8)
	_keys.add_item("Key: auto")
	for i in 12:
		_keys.add_item("%s / %s" % [Dial.FIFTHS[i], Dial.MINORS[i]])
	_keys.custom_minimum_size.y = BUTTON_HEIGHT
	_keys.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	row.add_child(_keys)
	_major = Ui.big(row, "", Ui.PEDAL, _choose.bind(false))
	_minor = Ui.big(row, "", Ui.PEDAL, _choose.bind(true))
	_instrument = Ui.big(row, "", Ui.PEDAL.darkened(0.35), func() -> void:
		show_bass(not _bass)
		bass_chosen.emit(_bass))
	_instrument.tooltip_text = "Guitar or bass"
	for b in [_keys, _major, _minor, _instrument]:
		b.custom_minimum_size.y = BUTTON_HEIGHT
		b.add_theme_font_size_override("font_size", 20)
	_neck.draw.connect(_draw_neck)
	column.add_child(_neck)
	show_bass(bass)
	_show_key()
	hide()


## `loop`: `GuitarNode.loop_state`.
func refresh(loop: Dictionary) -> void:
	var key := _keys.selected - 1 if _keys.selected > 0 else Dial.key_of(loop)
	if key != _key:
		_by_hand = false
	var minor := _is_minor
	if not _by_hand:
		minor = key == Dial.key_of(loop) and loop.get("key_minor", 0.5) > 0.5
	if key != _key or minor != _is_minor:
		_key = key
		_is_minor = minor
		_show_key()


func _choose(minor: bool) -> void:
	_by_hand = true
	_is_minor = minor
	_show_key()


func show_bass(on: bool) -> void:
	_bass = on
	_instrument.text = "Bass" if on else "Guitar"
	_neck.custom_minimum_size.y = (_strings().size() - 1) * STRING_GAP + 2.0 * NOTE_R + BELOW
	_neck.queue_redraw()


func _show_key() -> void:
	var known := _key >= 0
	_major.text = tr("%s major") % Dial.FIFTHS[_key] if known else "–"
	_minor.text = tr("%s minor") % Dial.MINORS[_key].trim_suffix("m") if known else "–"
	_major.disabled = not known
	_minor.disabled = not known
	Ui.paint(_major, Ui.PEDAL.darkened(0.35 if _is_minor else 0.0), Color(0, 0, 0, 0.5) if _is_minor else Ui.GOLD)
	Ui.paint(_minor, Ui.PEDAL.darkened(0.0 if _is_minor else 0.35), Ui.GOLD if _is_minor else Color(0, 0, 0, 0.5))
	_neck.queue_redraw()


func _strings() -> Array:
	return BASS if _bass else GUITAR


func _tonic() -> int:
	return (_key * 7 + (9 if _is_minor else 0)) % 12


## Which step of the scale `pc` is, from 0; -1 for none.
func _step(pc: int) -> int:
	return (MINOR_STEPS if _is_minor else MAJOR_STEPS).find((pc - _tonic() + 12) % 12)


## Spelled as in the key: each letter once.
func _spelled(pc: int) -> String:
	if _key == 6 and pc == 5:
		return "E♯"
	return FLATS[pc] if _key > 6 else SHARPS[pc]


func _draw_neck() -> void:
	var font := ThemeDB.fallback_font
	var strings := _strings()
	var fret_w := (_neck.size.x - OPEN - 2.0) / FRETS
	var high := (strings.size() - 1) * STRING_GAP
	var nut := Vector2(OPEN, NOTE_R)
	for fret in MARKED:
		_neck.draw_rect(Rect2(nut.x + (fret - 1) * fret_w, nut.y, fret_w, high), Color(1, 1, 1, 0.06))
		_text(font, nut + Vector2((fret - 0.5) * fret_w, high + 28.0), str(fret), 18, Color(Ui.CREAM, 0.7))
	for fret in FRETS + 1:
		var x := nut.x + fret * fret_w
		_neck.draw_line(Vector2(x, nut.y), Vector2(x, nut.y + high), Color(Ui.CREAM, 0.3 if fret else 0.9), 2.0 if fret else 6.0)
	for s in strings.size():
		var y := nut.y + s * STRING_GAP
		_neck.draw_line(Vector2(nut.x, y), Vector2(nut.x + FRETS * fret_w, y), Color(Ui.CREAM, 0.45), 1.0 + s * 0.5)
	if _key < 0:
		_text(font, Vector2(_neck.size.x * 0.5, nut.y + high * 0.5), tr("The key is not sure yet: choose one above"), 22, Ui.CREAM)
		return
	for s in strings.size():
		for fret in FRETS + 1:
			var pc: int = (strings[s] + fret) % 12
			var step := _step(pc)
			if step < 0:
				continue
			var at := Vector2(nut.x + (fret - 0.5) * fret_w if fret else NOTE_R + 1.0, nut.y + s * STRING_GAP)
			var marked := step in [0, 2, 4]
			_neck.draw_circle(at, NOTE_R, {0: ROOT, 2: THIRD, 4: FIFTH}.get(step, OTHER))
			_text(font, at, _spelled(pc), 16, Dial.DARK if marked else Ui.CREAM)
	var y := nut.y + high + 54.0
	var x := _neck.size.x * 0.5 - 150.0
	for meaning in [[ROOT, tr("Root")], [THIRD, tr("Third")], [FIFTH, tr("Fifth")]]:
		_neck.draw_circle(Vector2(x, y), 9.0, meaning[0])
		_neck.draw_string(font, Vector2(x + 16.0, y + 7.0), meaning[1], HORIZONTAL_ALIGNMENT_LEFT, -1, 20, Ui.CREAM)
		x += 110.0


func _text(font: Font, at: Vector2, text: String, fs: int, c: Color) -> void:
	var wide := font.get_string_size(text, HORIZONTAL_ALIGNMENT_LEFT, -1, fs).x
	_neck.draw_string(font, at + Vector2(-wide * 0.5, font.get_ascent(fs) * 0.5 - 2.0), text, HORIZONTAL_ALIGNMENT_LEFT, -1, fs, c)
