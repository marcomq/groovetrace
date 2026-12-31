extends AcceptDialog
## Tunes the guitar, the bass or the ukulele, standard tuning: finds the string by itself and shows how far it is off.

const Ui = preload("res://ui.gd")
## Name in the settings, name shown and the notes of each string: the ukulele's G may be the high or the low one.
const INSTRUMENTS := [
	["guitar", "Guitar", [["E2"], ["A2"], ["D3"], ["G3"], ["B3"], ["E4"]]],
	["bass", "Bass", [["E1"], ["A1"], ["D2"], ["G2"]]],
	["bass5", "5-string bass", [["B0"], ["E1"], ["A1"], ["D2"], ["G2"]]],
	["ukulele", "Ukulele", [["G4", "G3"], ["C4"], ["E4"], ["A4"]]],
]
const NOTES := ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"]
## Less clear than this is noise or a chord.
const CLEAR := 0.9
## The middle one of so many readings counts, so a single slip doesn't show.
const READINGS := 5
const IN_TUNE_CENTS := 5.0
const SCALE_CENTS := 50.0
const SILENT_S := 1.5
const GREEN := Color(0.35, 1.0, 0.55)

## Another instrument was chosen, by its name in the settings.
signal instrument_chosen(instrument: String)

var _recent: Array[float] = []
var _silent := 0.0
## The note of the string heard, or "", and how many cents it is off.
var _string := ""
var _cents := 0.0
var _instrument := OptionButton.new()
var _row: HBoxContainer
## For each string its label.
var _labels := []
var _note: Label
var _advice: Label
var _scale := Control.new()


func setup(guitar: Node, instrument: String) -> void:
	title = "Tuner"
	ok_button_text = "Close"
	var box := Ui.column(self, 18)
	for i in INSTRUMENTS:
		_instrument.add_item(i[1])
	_instrument.tooltip_text = "Instrument"
	_instrument.custom_minimum_size.y = Ui.CONTROL_HEIGHT
	_instrument.size_flags_horizontal = Control.SIZE_SHRINK_CENTER
	_instrument.item_selected.connect(func(i: int) -> void:
		_show_strings()
		instrument_chosen.emit(INSTRUMENTS[i][0]))
	box.add_child(_instrument)
	_row = Ui.row(box)
	_scale.custom_minimum_size = Vector2(560, 130)
	_scale.draw.connect(_draw_scale)
	box.add_child(_scale)
	_advice = Ui.dialog_label(box, "", 36)
	_note = Ui.dialog_label(box, "", 22)
	for l in [_advice, _note]:
		l.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	guitar.pitch.connect(_on_pitch)
	show_instrument(instrument)


## An unknown name is the guitar.
func show_instrument(instrument: String) -> void:
	_instrument.select(maxi(INSTRUMENTS.map(func(i: Array) -> String: return i[0]).find(instrument), 0))
	_show_strings()


func _strings() -> Array:
	return INSTRUMENTS[_instrument.selected][2]


func _show_strings() -> void:
	for l in _labels:
		_row.remove_child(l)
		l.queue_free()
	_labels.clear()
	for notes in _strings():
		var l := Ui.row_label(_row, notes[0].left(1))
		l.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		l.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
		l.add_theme_font_size_override("font_size", 44)
		_labels.append(l)
	_forget()


func open() -> void:
	_forget()
	popup_centered(Vector2i(640, 560))


func _process(delta: float) -> void:
	if visible and _string != "":
		_silent += delta
		if _silent > SILENT_S:
			_forget()


func _forget() -> void:
	_recent.clear()
	_string = ""
	_show()


func _on_pitch(freq: float, clarity: float) -> void:
	if not visible or clarity < CLEAR or freq <= 0.0:
		return
	_silent = 0.0
	_recent.append(freq)
	_recent = _recent.slice(-READINGS)
	var sorted := _recent.duplicate()
	sorted.sort()
	var heard: float = sorted[sorted.size() / 2]
	for notes in _strings():
		for note: String in notes:
			if _string == "" or absf(cents(heard, pitch_of(note))) < absf(cents(heard, pitch_of(_string))):
				_string = note
	_cents = cents(heard, pitch_of(_string))
	_show(heard)


static func cents(freq: float, from: float) -> float:
	return 1200.0 * log(freq / from) / log(2.0)


## In Hz, of a note like "E2".
static func pitch_of(note: String) -> float:
	return 440.0 * pow(2.0, note.right(1).to_int() - 4 + (NOTES.find(note.left(-1)) - 9) / 12.0)


static func note_name(freq: float) -> String:
	var n := roundi(69.0 + 12.0 * log(freq / 440.0) / log(2.0))
	return "%s%d" % [NOTES[posmod(n, 12)], floori(n / 12.0) - 1]


func _in_tune() -> bool:
	return absf(_cents) <= IN_TUNE_CENTS


func _show(heard := 0.0) -> void:
	for i in _labels.size():
		var color := Color(Ui.CREAM, 0.35)
		if _string in _strings()[i]:
			color = GREEN if _in_tune() else Ui.GOLD
		_labels[i].add_theme_color_override("font_color", color)
	if _string == "":
		_advice.text = "Play one string"
		_note.text = " ".join(_strings().map(func(notes: Array) -> String: return notes[0].left(1)))
	else:
		_advice.text = "In tune" if _in_tune() else "Too low: tighten ↑" if _cents < 0.0 else "Too high: loosen ↓"
		_note.text = tr("%s string, heard %s, %.1f Hz, %+d cents") \
			% [_string, note_name(heard), heard, roundi(_cents)]
	_scale.queue_redraw()


func _draw_scale() -> void:
	var size := _scale.size
	var x := func(c: float) -> float: return size.x * (0.5 + 0.45 * c / SCALE_CENTS)
	_scale.draw_rect(Rect2(x.call(-IN_TUNE_CENTS), 0, x.call(IN_TUNE_CENTS) - x.call(-IN_TUNE_CENTS), size.y),
		Color(GREEN, 0.2))
	for c in range(-50, 51, 10):
		var long := 0.6 if c == 0 else 0.35 if c % 50 == 0 else 0.2
		_scale.draw_line(Vector2(x.call(c), size.y), Vector2(x.call(c), size.y * (1.0 - long)), Color(Ui.CREAM, 0.5), 2.0)
	if _string != "":
		var at: float = x.call(clampf(_cents, -SCALE_CENTS, SCALE_CENTS))
		_scale.draw_line(Vector2(at, 0), Vector2(at, size.y), GREEN if _in_tune() else Ui.GOLD, 8.0)
