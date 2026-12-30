extends GridContainer
## One button per recorded part.

const Ui = preload("res://ui.gd")
const SLOT_COLORS := [
	Color(0.55, 0.75, 0.95), Color(0.4, 0.8, 0.45), Color(0.95, 0.75, 0.3), Color(0.8, 0.5, 0.9),
	Color(0.95, 0.45, 0.35), Color(0.4, 0.85, 0.85), Color(0.85, 0.85, 0.5), Color(0.75, 0.6, 0.5),
	Color(0.95, 0.55, 0.7), Color(0.45, 0.55, 0.95), Color(0.65, 0.85, 0.3), Color(0.95, 0.6, 0.2),
	Color(0.65, 0.5, 0.75), Color(0.3, 0.7, 0.65), Color(0.8, 0.3, 0.5), Color(0.7, 0.72, 0.75),
]
var _part_buttons: Array[Button] = []
var _held_since := 0.0

signal selected(slot: int, held: float)


func _init() -> void:
	columns = 4
	add_theme_constant_override("h_separation", 8)
	add_theme_constant_override("v_separation", 8)


func _add_buttons(count: int) -> void:
	for i in range(_part_buttons.size(), count):
		var b := Button.new()
		b.custom_minimum_size = Vector2(0, Ui.CONTROL_HEIGHT)
		b.add_theme_font_size_override("font_size", 20)
		b.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
		b.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		b.visible = false
		b.button_down.connect(func() -> void: _held_since = Time.get_ticks_msec() / 1000.0)
		b.button_up.connect(func() -> void: selected.emit(i, Time.get_ticks_msec() / 1000.0 - _held_since))
		add_child(b)
		_part_buttons.append(b)


## A part's button: shown once it holds a loop; bright while it plays, blinking while it comes next.
func refresh(state: Dictionary, names: PackedStringArray, blink: float) -> void:
	var bars: PackedInt32Array = state.get("slot_bars", PackedInt32Array())
	if bars.size() > _part_buttons.size():
		_add_buttons(bars.size())
	for i in _part_buttons.size():
		var b := _part_buttons[i]
		var n := bars[i] if i < bars.size() and i < names.size() else 0
		b.visible = n > 0
		if n == 0:
			continue
		var c: Color = SLOT_COLORS[i % SLOT_COLORS.size()]
		var playing: bool = state.get("playing", -1) == i
		var queued: bool = state.get("queued", -1) == i
		var title := ("▶ " if queued else "") + names[i]
		var bg := c.darkened(0.45)
		if playing:
			bg = c.lightened(0.05)
			b.text = "%s\n%d / %d" % [title, state.get("bar", 0) + 1, n]
		else:
			b.text = title + "\n" + tr_n("%d bar", "%d bars", n) % n
		Ui.paint(b, bg, Ui.CREAM if queued and blink < 0.5 else c, Color(0.05, 0.05, 0.05) if playing else Ui.CREAM)
