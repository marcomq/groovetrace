extends VBoxContainer
## Keep the pedals in the same places when a take starts or a layer ends.

const Ui = preload("res://ui.gd")
var _button_color := Ui.PEDAL.darkened(0.35)

var edit: Button
var retake: Button
var delete_part: Button
var undo: Button
var redo: Button
var record: Button
var layer: Button
var play: Button
var _max_layers: int
var _actions: HBoxContainer


func setup(guitar: Node) -> void:
	_max_layers = guitar.max_layers()
	add_theme_constant_override("separation", 24)
	_actions = Ui.row(self, 8)
	edit = Ui.big(_actions, "Edit", _button_color)
	edit.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	retake = Ui.big(_actions, "↻ Retake", _button_color)
	delete_part = Ui.big(_actions, "✕ Delete", _button_color)
	undo = Ui.big(_actions, "↶ Undo", _button_color, guitar.undo)
	redo = Ui.big(_actions, "↷", _button_color, guitar.redo)
	redo.tooltip_text = "Redo"
	for b in [edit, retake, delete_part, undo, redo]:
		b.custom_minimum_size.y = 68
		b.add_theme_font_size_override("font_size", 19)
		if b != edit:
			b.size_flags_horizontal = Control.SIZE_SHRINK_CENTER
	redo.custom_minimum_size.x = 60
	redo.add_theme_font_size_override("font_size", 28)

	var pedals := Ui.row(self)
	record = Ui.big(pedals, "● Record", Ui.ALARM.darkened(0.2))
	layer = Ui.big(pedals, "+ Layer", _button_color)
	play = Ui.big(pedals, "▶ Play song", Ui.PEDAL.lightened(0.25))
	record.size_flags_stretch_ratio = 1.4
	layer.size_flags_stretch_ratio = 1.08
	play.size_flags_stretch_ratio = 1.25
	for b in [record, layer, play]:
		b.add_theme_font_size_override("font_size", 28)
		b.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS


func mark_undo(marked: bool) -> void:
	Ui.paint(undo, Ui.GOLD.darkened(0.5) if marked else _button_color)


func refresh(loop: Dictionary, take: String, blink: float, name_of_part: String, layers: int,
		sounds: bool, has_song: bool) -> void:
	var layering: bool = loop.get("layering", false)
	var playing: bool = loop.get("playing", -1) >= 0
	var idle := take == "" and not layering
	_actions.visible = has_song or playing or loop.get("undo", -1) >= 0 or loop.get("redo", -1) >= 0
	edit.disabled = not idle or name_of_part.is_empty()
	edit.text = tr("Edit %s") % name_of_part if not name_of_part.is_empty() else "Edit"
	retake.disabled = not idle or not playing
	delete_part.disabled = retake.disabled
	undo.disabled = not idle or loop.get("undo", -1) < 0
	redo.disabled = not idle or loop.get("redo", -1) < 0

	record.disabled = take == "cutting" or layering
	match take:
		"listening":
			record.text = "■ Done"
			Ui.paint(record, Ui.ALARM if blink < 0.5 else Ui.ALARM.darkened(0.4))
		"cutting":
			record.text = "… cutting"
			Ui.paint(record, Ui.ALARM.darkened(0.5))
		_:
			record.text = "● Record"
			Ui.paint(record, Ui.ALARM.darkened(0.2))
	layer.disabled = not layering and not idle
	# It can be pressed all the same, and says what is missing.
	layer.modulate.a = 1.0 if layering or playing and layers < _max_layers else 0.5
	layer.text = "■ Done" if layering else "+ Layer"
	var red := Ui.ALARM if blink < 0.5 else Ui.ALARM.darkened(0.2)
	Ui.paint(layer, red if layering else _button_color)
	play.disabled = not sounds and not has_song
	play.text = "■ Stop" if sounds else "▶ Play song"
	Ui.paint(play, Color(0.2, 0.22, 0.22) if sounds else Ui.PEDAL.lightened(0.25))
