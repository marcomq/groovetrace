extends ConfirmationDialog
## Start and end of the last take to the millisecond: roughly on the whole take, then closely around one of them. Made
## for one use: it frees itself when it is closed. All places are frames of the take.

const Ui = preload("res://ui.gd")
const STEP_S := 0.01
## Half of what the close view shows.
const CLOSE_S := 0.3
const LINE := Color(0.35, 0.85, 0.7)
const STRIKE := Color(0.96, 0.76, 0.42, 0.55)
var _guitar: Node
var _slot := -1
## The take shown here: after a retake there is another one in the slot.
var _take_id := 0
var _frames := 0
var _rate := 48000.0
## The length is whole bars of the other parts: the end follows the start, and by itself moves bar by bar.
var _whole_bars := false
## Frames of a bar as the loop is cut now.
var _bar := 0
var _start := 0
var _end := 0
## Whether the end is being moved, not the start.
var _at_end := false
var _strikes := PackedInt32Array()
var _status: Label
var _take := Control.new()
var _close := Control.new()
var _start_button: Button
var _end_button: Button
var _earlier: Button
var _later: Button
var _snap: CheckButton
var _wave := PackedFloat32Array()


## `cut`: `GuitarNode.fine_cut` of the part in `slot`.
func setup(guitar: Node, slot: int, name: String, cut: Dictionary) -> void:
	_guitar = guitar
	_slot = slot
	_take_id = cut.take
	_frames = cut.frames
	_rate = cut.rate
	_whole_bars = not cut.free
	_start = cut.start
	_end = cut.end
	title = tr("Fine cut: %s") % name
	ok_button_text = "Apply and play"
	var box := Ui.column(self, 12)
	_status = Ui.dialog_label(box, "")
	_view(box, _take, 130, _draw_take, _drag_take)
	var ends := Ui.row(box)
	_start_button = Ui.button(ends, "Start", func() -> void: _choose_end(false))
	_end_button = Ui.button(ends, "End", func() -> void: _choose_end(true))
	for b in [_start_button, _end_button]:
		b.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		b.toggle_mode = true
	_view(box, _close, 170, _draw_close, _drag_close)
	var steps := Ui.row(box)
	_earlier = Ui.button(steps, "", func() -> void: _move_to(_edge() - _step()))
	_later = Ui.button(steps, "", func() -> void: _move_to(_edge() + _step()))
	for b in [_earlier, _later]:
		b.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_snap = CheckButton.new()
	_snap.text = "Snap to strikes"
	_snap.button_pressed = true
	_snap.custom_minimum_size.y = Ui.CONTROL_HEIGHT
	box.add_child(_snap)
	Ui.big(box, "▶ Play seam", Ui.PEDAL.darkened(0.35), func() -> void: _guitar.play_seam(_slot, _start, _end))
	Ui.dialog_label(box, "Drag in the upper picture for the rough place, in the lower one for the exact one.", 20)
	if _whole_bars:
		Ui.dialog_label(box, "The end moves by whole bars, so that the loop fits the other parts.", 20)
	confirmed.connect(func() -> void:
		_guitar.backing_stop()
		_guitar.cut_take(_slot, _start, _end, _take_id)
		queue_free())
	canceled.connect(func() -> void:
		_guitar.backing_stop()
		queue_free())
	_choose_end(false)


func _view(parent: Node, view: Control, height: float, draw: Callable, drag: Callable) -> void:
	view.custom_minimum_size.y = height
	view.clip_contents = true
	view.draw.connect(draw)
	view.gui_input.connect(func(event: InputEvent) -> void:
		if event is InputEventMouseButton and event.button_index == MOUSE_BUTTON_LEFT and event.pressed:
			drag.call(event.position.x, 0.0)
		elif event is InputEventMouseMotion and event.button_mask & MOUSE_BUTTON_MASK_LEFT:
			drag.call(event.position.x, event.relative.x))
	view.resized.connect(func() -> void: _wave = PackedFloat32Array())
	parent.add_child(view)


## The strikes are known a moment after the take.
func _process(_delta: float) -> void:
	if _strikes.is_empty():
		_strikes = _guitar.fine_cut_strikes(_slot)
		if not _strikes.is_empty():
			_show()


func _choose_end(end: bool) -> void:
	_at_end = end
	_show()


func _edge() -> int:
	return _end if _at_end else _start


func _by_bars() -> bool:
	return _at_end and _whole_bars


## What − and + move the chosen edge by.
func _step() -> int:
	return _bar if _by_bars() else int(STEP_S * _rate)


## Moves the chosen edge to `at`, if a loop can be cut like that.
func _move_to(at: int) -> void:
	if _at_end:
		_cut(_start, at)
	else:
		_cut(at, _end + (at - _start if _whole_bars else 0))


func _cut(start: int, end: int) -> void:
	if start < 0:
		return
	var cut: Dictionary = _guitar.fine_cut_plan(_slot, start, end)
	if not cut.is_empty():
		_start = cut.start
		_end = cut.end
	_show()


func _show() -> void:
	_start_button.set_pressed_no_signal(not _at_end)
	_end_button.set_pressed_no_signal(_at_end)
	var step := tr_n("%d bar", "%d bars", 1) % 1 if _by_bars() else "10 ms"
	_earlier.text = "− " + step
	_later.text = "+ " + step
	var cut: Dictionary = _guitar.fine_cut_plan(_slot, _start, _end)
	get_ok_button().disabled = cut.is_empty()
	if cut.is_empty():
		_status.text = "The take is gone."
	else:
		_bar = (_end - _start) / cut.bars
		var bars := tr_n("%d bar", "%d bars", cut.bars) % cut.bars
		_status.text = tr("%.2f s to %.2f s: %s, %.1f BPM") % [_start / _rate, _end / _rate, bars, cut.bpm]
	_take.queue_redraw()
	_close.queue_redraw()


# --- The whole take ---------------------------------------------------------------------------------------

func _drag_take(x: float, moved: float) -> void:
	var at := clampi(int(x / _take.size.x * _frames), 0, _frames)
	if moved == 0.0:
		_at_end = absi(at - _end) < absi(at - _start)
	_move_to(_snapped(at) if _snap.button_pressed else at)


func _snapped(at: int) -> int:
	if _strikes.is_empty():
		return at
	var i := _strikes.bsearch(at)
	if i == _strikes.size() or (i > 0 and at - _strikes[i - 1] < _strikes[i] - at):
		i -= 1
	return _strikes[i]


func _draw_take() -> void:
	var size := _take.size
	_take.draw_rect(Rect2(Vector2.ZERO, size), Color(0, 0, 0, 0.45))
	if _wave.size() != int(size.x):
		_wave = _guitar.fine_cut_wave(_slot, 0, _frames, int(size.x))
	var x := func(at: int) -> float: return size.x * at / maxi(_frames, 1)
	_take.draw_rect(Rect2(x.call(_start), 0, x.call(_end) - x.call(_start), size.y), Color(LINE, 0.18))
	_draw_wave(_take, _wave)
	for end in [false, true]:
		var at: float = x.call(_end if end else _start)
		var color := LINE if end == _at_end else Color(Ui.CREAM, 0.8)
		_take.draw_line(Vector2(at, 0), Vector2(at, size.y), color, 3.0)
		_take.draw_circle(Vector2(at, size.y - 14.0 if end else 14.0), 12.0, color)


# --- Around the chosen edge -------------------------------------------------------------------------------

## The sound is pulled along under the line in the middle, with the whole loop where the end can't move alone.
func _drag_close(_x: float, moved: float) -> void:
	if moved == 0.0:
		return
	var by := -roundi(moved * 2.0 * CLOSE_S * _rate / _close.size.x)
	if _by_bars():
		_cut(_start + by, _end + by)
	else:
		_move_to(_edge() + by)


func _draw_close() -> void:
	var size := _close.size
	var half := int(CLOSE_S * _rate)
	var from := _edge() - half
	_close.draw_rect(Rect2(Vector2.ZERO, size), Color(0, 0, 0, 0.45))
	var x := func(at: int) -> float: return size.x * (at - from) / (2.0 * half)
	var left := maxf(x.call(_start), 0.0)
	_close.draw_rect(Rect2(left, 0, minf(x.call(_end), size.x) - left, size.y), Color(LINE, 0.18))
	for at in _strikes:
		if absi(at - _edge()) < half:
			_close.draw_line(Vector2(x.call(at), 0), Vector2(x.call(at), size.y), STRIKE, 2.0)
	# Before and after the take there is nothing: the wave is narrower then.
	var first := maxi(from, 0)
	var last := maxi(mini(from + 2 * half, _frames), first)
	var points := int(size.x * (last - first) / (2.0 * half))
	_draw_wave(_close, _guitar.fine_cut_wave(_slot, first, last, points), x.call(first))
	_close.draw_line(Vector2(size.x / 2, 0), Vector2(size.x / 2, size.y), LINE, 3.0)


## Soft playing is to be seen too: as loud as the loudest there is fills the height.
func _draw_wave(on: Control, wave: PackedFloat32Array, from_x := 0.0) -> void:
	if wave.is_empty():
		return
	var loudest := maxf(Array(wave).max(), 0.001)
	var lines := PackedVector2Array()
	for i in wave.size():
		var h := maxf(0.46 * on.size.y * wave[i] / loudest, 0.5)
		lines.append(Vector2(from_x + i + 0.5, on.size.y / 2 - h))
		lines.append(Vector2(from_x + i + 0.5, on.size.y / 2 + h))
	on.draw_multiline(lines, Color(Ui.CREAM, 0.85), 1.0)
