extends AcceptDialog
## One part, held on screen: its name, volume and cut, the tempo of all parts, record it again, delete it, write it
## as a WAV file.

const Ui = preload("res://ui.gd")
const Stepper = preload("res://stepper.gd")
const Metronome = preload("res://metronome.gd")
var _guitar: Node
var _slot := -1
## The volume the part has.
var _gain := 1.0
var _names: HBoxContainer
var _edit: LineEdit
var _volume: HSlider
var _shown_volume: Label
## The tempo the parts have, in whole BPM.
var _bpm := 0
var _tempo := Stepper.new()
var _retime: Button
var _trim: Button
var _fine_cut: Button
var _no_cuts: Label

signal name_changed(slot: int, name: String)
signal volume(slot: int, gain: float)
signal tempo_chosen(slot: int, bpm: int)
signal trim(slot: int)
signal fine_cut(slot: int)
signal retake(slot: int)
signal delete(slot: int)
signal export(slot: int)


func setup(guitar: Node) -> void:
	_guitar = guitar
	title = "Part"
	ok_button_text = "Close"
	var box := Ui.column(self, 12)
	_names = Ui.row(box, 6)
	for n in _guitar.part_names():
		var b := Ui.button(_names, n, func() -> void: _name_it(n))
		b.toggle_mode = true
		b.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	var own := Ui.row(box)
	_edit = LineEdit.new()
	_edit.placeholder_text = "Own name"
	_edit.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_edit.text_submitted.connect(func(t: String) -> void: _name_it(t))
	own.add_child(_edit)
	Ui.button(own, "Rename", func() -> void: _name_it(_edit.text))
	_build_volume(box)
	_build_tempo(box)
	var cuts := Ui.row(box)
	_trim = Ui.button(cuts, "Trim bars …", func() -> void: _close(trim), Vector2(0, 80))
	_fine_cut = Ui.button(cuts, "Fine cut …", func() -> void: _close(fine_cut), Vector2(0, 80))
	_no_cuts = Ui.dialog_label(box, "A part with layers can't be cut.", 20)
	var row := Ui.row(box)
	var again := Ui.button(row, "↻ Retake", func() -> void: _close(retake), Vector2(0, 80))
	var gone := Ui.button(row, "✕ Delete", func() -> void: _close(delete), Vector2(0, 80))
	for b in [_trim, _fine_cut, again, gone]:
		b.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	Ui.paint(gone, Ui.ALARM.darkened(0.6), Ui.ALARM)
	Ui.button(box, "Export as WAV …", func() -> void: _close(export))


## `bpm`: the tempo of all parts. `bars`: how many `trim` can choose from; a part with `layers` can't be cut.
func open(slot: int, name: String, gain: float, bpm: float, bars: int, layers: int) -> void:
	_slot = slot
	_gain = gain
	_edit.text = name
	for b in _names.get_children():
		b.set_pressed_no_signal(b.text == name)
	_volume.set_value_no_signal(gain)
	_show_volume(gain)
	_bpm = roundi(bpm)
	_tempo.show_value(_bpm)
	_show_tempo()
	_trim.disabled = layers > 0 or bars < 2
	_fine_cut.disabled = layers > 0
	_no_cuts.visible = layers > 0
	title = "Edit " + name
	popup_centered_clamped(Vector2i(600, 420), 0.95)


func _build_volume(parent: Node) -> void:
	var row := Ui.row(parent)
	Ui.row_label(row, "Volume")
	_volume = HSlider.new()
	_volume.max_value = 2.0
	_volume.step = 0.05
	_volume.custom_minimum_size.y = Ui.CONTROL_HEIGHT
	_volume.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	row.add_child(_volume)
	_shown_volume = Ui.row_label(row, "")
	_shown_volume.custom_minimum_size.x = 80
	_volume.value_changed.connect(func(gain: float) -> void:
		_show_volume(gain)
		if _slot >= 0 and not is_equal_approx(gain, _gain):
			_gain = gain
			volume.emit(_slot, gain))


func _show_volume(gain: float) -> void:
	_shown_volume.text = "%d %%" % roundi(100.0 * gain)


func _build_tempo(parent: Node) -> void:
	_tempo.setup("%d BPM", Metronome.PARTS_SLOWEST, Metronome.PARTS_FASTEST, 120)
	parent.add_child(_tempo)
	_tempo.value_changed.connect(func(_v: int) -> void: _show_tempo())
	_retime = Ui.button(parent, "", func() -> void:
		hide()
		tempo_chosen.emit(_slot, _tempo.value))


func _show_tempo() -> void:
	_retime.text = "Play all parts at %d BPM" % _tempo.value
	_retime.disabled = _tempo.value == _bpm


func _name_it(name: String) -> void:
	if _slot >= 0 and name.strip_edges() != "":
		name_changed.emit(_slot, name.strip_edges())
	hide()


func _close(what: Signal) -> void:
	hide()
	what.emit(_slot)
