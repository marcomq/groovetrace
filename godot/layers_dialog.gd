extends AcceptDialog
## The layers of one part, the loop below them first: each can be muted or heard alone, all go into one ZIP file.

const Ui = preload("res://ui.gd")
var _slot := -1
var _color := Color.WHITE
var _rows: VBoxContainer
## What the rows show now: as in `loop_state`.
var _layers := 0
var _muted := 0
var _solo := 0
## A press can still be on its way to the audio thread when the window closes.
var _solo_requested := 0

signal mute(slot: int, track: int, on: bool)
signal solo(slot: int, track: int, on: bool)
signal export(slot: int)


func setup() -> void:
	ok_button_text = "Close"
	var box := Ui.column(self, 12)
	box.custom_minimum_size.x = 560
	_rows = Ui.column(box, 6)
	Ui.button(box, "Export layers …", func() -> void:
		hide()
		export.emit(_slot))
	visibility_changed.connect(func() -> void:
		if not visible:
			_end_solo())


func open(slot: int, name: String, color: Color, loop: Dictionary) -> void:
	_slot = slot
	_color = color
	_layers = -1
	title = tr("Layers of %s") % name
	refresh(loop)
	popup_centered_clamped(Vector2i(600, 300), 0.95)


func refresh(loop: Dictionary) -> void:
	var layers: int = loop.slot_layers[_slot]
	var muted: int = loop.slot_muted[_slot]
	var alone: int = loop.slot_solo[_slot]
	if layers == _layers and muted == _muted and alone == _solo:
		return
	_muted = muted
	_solo = alone
	if layers != _layers:
		_layers = layers
		_build()
	for track in _rows.get_child_count():
		_show(track)


func _build() -> void:
	for row in _rows.get_children():
		_rows.remove_child(row)
		row.queue_free()
	for track in _layers + 1:
		var row := Ui.row(_rows, 8)
		var bar := Panel.new()
		bar.custom_minimum_size = Vector2(14, 60)
		row.add_child(bar)
		var label := Ui.row_label(row, tr("Loop") if track == 0 else tr("Layer %d") % track)
		label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		label.size_flags_vertical = Control.SIZE_EXPAND_FILL
		label.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
		_switch(row, "Mute", func() -> void: mute.emit(_slot, track, _muted & (1 << track) == 0))
		_switch(row, "Solo", func() -> void:
			_solo_requested |= 1 << track
			solo.emit(_slot, track, _solo & (1 << track) == 0))


func _switch(row: Node, text: String, on_press: Callable) -> void:
	var b := Ui.big(row, text, Ui.PEDAL, on_press)
	b.custom_minimum_size = Vector2(110, 60)
	b.size_flags_horizontal = Control.SIZE_SHRINK_END
	b.add_theme_font_size_override("font_size", 20)


## Bright is what is heard: with a solo on, only that.
func _show(track: int) -> void:
	var bit := 1 << track
	var heard := _solo & bit != 0 if _solo != 0 else _muted & bit == 0
	var row := _rows.get_child(track)
	(row.get_child(0) as Panel).add_theme_stylebox_override("panel",
		Ui.box(_color if heard else _color.darkened(0.6), 6, Color(0, 0, 0, 0.5), 2, 0))
	(row.get_child(1) as Label).add_theme_color_override("font_color", Color(Ui.CREAM, 1.0 if heard else 0.4))
	for i in 2:
		var on: bool = [_muted, _solo][i] & bit != 0
		Ui.paint(row.get_child(2 + i), (Ui.GOLD if on else Ui.PEDAL).darkened(0.35))


## Solo is for listening here: nothing outside this window would show why the rest is silent.
func _end_solo() -> void:
	for track in _layers + 1:
		if (_solo | _solo_requested) & (1 << track) != 0:
			solo.emit(_slot, track, false)
	_solo_requested = 0
