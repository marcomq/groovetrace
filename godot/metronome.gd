extends VBoxContainer
## The metronome: its tempo, Tap, the time signature, the beats as dots, and how the guitar sits on them
## (`timing_lane.gd`). Without parts it sets the tempo and the time signature of the first one; with parts it starts at
## their tempo and goes back to it when one plays, or takes them along to its own. The looper itself keeps the click
## out of what the microphone records.

const Ui = preload("res://ui.gd")
const Stepper = preload("res://stepper.gd")
const TimingLane = preload("res://timing_lane.gd")
const METERS := preload("res://settings.gd").METERS
const SLOWEST := 40
const FASTEST := 240
## Parts may have any tempo the engine knows.
const PARTS_SLOWEST := 30
const PARTS_FASTEST := 300
## A pause this long starts the tapping anew.
const TAP_PAUSE_MS := 2000
const TAPS := 8
## Between two tries to hand over the tempo, so that a held button doesn't fill the queue.
const SEND_S := 0.1
const DOT := 20.0
const ROW_HEIGHT := 72.0
var _tempo := Stepper.new()
var _tap: Button
var _meter := OptionButton.new()
var _take_along: Button
var _dots := Control.new()
var _lane := TimingLane.new()
var _taps: Array[int] = []
var _guitar: Node
var _loop := {}
var _clicks := false
var _send_in := 0.0
## Its own tempo beside the parts; 0 for theirs.
var _own := 0
var _alone := true
var _strikes := 0
## The tempo the lane's strikes were played at.
var _judged_bpm := 0.0
## For each beat of the bar the colour of its last strike, fading out within a bar.
var _marks: Array[Color] = []

signal tempo_chosen(bpm: float)
signal meter_chosen(beats_per_bar: int)


func setup(guitar: Node, bpm: float) -> void:
	_guitar = guitar
	add_theme_constant_override("separation", 8)
	var row := HBoxContainer.new()
	row.add_theme_constant_override("separation", 12)
	add_child(row)
	_tempo.setup("%d BPM", SLOWEST, FASTEST, roundi(bpm))
	_tempo.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_tempo.size_flags_stretch_ratio = 3.0
	_tempo.value_changed.connect(func(v: int) -> void:
		if _alone:
			tempo_chosen.emit(float(v))
		else:
			_own = v)
	row.add_child(_tempo)
	_tap = Ui.big(row, "Tap", Ui.PEDAL.darkened(0.35), func() -> void: pass)
	for b in [_tempo._minus, _tempo._plus, _tap]:
		b.custom_minimum_size.y = ROW_HEIGHT
	_tap.button_down.connect(func() -> void: tap(Time.get_ticks_msec()))
	var bar := Ui.row(self)
	for m in METERS:
		_meter.add_item("%d/4" % m)
	_meter.custom_minimum_size = Vector2(110, 2.0 * DOT + 16.0)
	_meter.tooltip_text = "Time signature"
	_meter.item_selected.connect(func(i: int) -> void: meter_chosen.emit(METERS[i]))
	bar.add_child(_meter)
	_take_along = Ui.big(bar, "", Ui.PEDAL.darkened(0.35), func() -> void: _guitar.retime(_tempo.value))
	_take_along.custom_minimum_size = _meter.custom_minimum_size
	_take_along.size_flags_horizontal = Control.SIZE_FILL
	_take_along.add_theme_font_size_override("font_size", 20)
	_dots.custom_minimum_size.y = 2.0 * DOT + 8.0
	_dots.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_dots.draw.connect(_draw_dots)
	bar.add_child(_dots)
	add_child(_lane)
	hide()


## The audio started anew, without a click.
func on_started() -> void:
	_clicks = false


## One tap at `now` ms: from the second on, the tempo is their mean.
func tap(now: int) -> void:
	if not _taps.is_empty() and now - _taps[-1] > TAP_PAUSE_MS:
		_taps.clear()
	_taps.append(now)
	_taps = _taps.slice(-TAPS)
	if _taps.size() > 1 and _taps[-1] > _taps[0]:
		_tempo.value = roundi(60000.0 * (_taps.size() - 1) / (_taps[-1] - _taps[0]))


## `quiet`: something else needs the microphone or the speaker. `busy`: the tempo has to stay. `judges`: the delay
## is known, without which nobody can say whether a strike is in time.
func refresh(loop: Dictionary, settings: Dictionary, quiet: bool, busy: bool, judges: bool, delta: float) -> void:
	_loop = loop
	var clicks := visible and not quiet
	if clicks != _clicks:
		_clicks = clicks
		_guitar.metronome(clicks)
	_alone = Array(loop.get("slot_bars", [])).max() == 0
	_tempo.min_value = SLOWEST if _alone else PARTS_SLOWEST
	_tempo.max_value = FASTEST if _alone else PARTS_FASTEST
	_tempo.enabled = not busy and not loop.running
	if _alone or not _tempo.enabled:
		_own = 0
	if not visible:
		_lane.clear()
		return
	_tap.disabled = not _tempo.enabled
	_meter.visible = _alone
	_meter.disabled = not _tempo.enabled or not _alone
	_meter.select(METERS.find(settings.beats_per_bar if _alone else int(loop.beats_per_bar)))
	var bpm: float = settings.bpm if _alone else float(_own) if _own > 0 else loop.click_bpm
	_tempo.show_value(roundi(bpm))
	_take_along.visible = not _alone
	_take_along.text = "Play the parts at %d BPM" % _tempo.value
	_take_along.disabled = not _tempo.enabled or _tempo.value == roundi(loop.bpm)
	_send_in -= delta
	if _tempo.enabled and _send_in <= 0.0 \
			and (absf(loop.click_bpm - bpm) > 0.01 or (_alone and loop.beats_per_bar != settings.beats_per_bar)):
		_send_in = SEND_S
		_guitar.tempo(bpm, settings.beats_per_bar)
	_mark(judges and clicks, delta)
	_dots.queue_redraw()


func _mark(judges: bool, delta: float) -> void:
	var n: int = _loop.beats_per_bar
	if _marks.size() != n:
		_marks.resize(n)
		_marks.fill(Color.TRANSPARENT)
	var bars: float = delta * _loop.click_bpm / (60.0 * n)
	for i in n:
		_marks[i].a = maxf(_marks[i].a - bars, 0.0)
	_lane.visible = judges
	if not judges or _loop.click_bpm != _judged_bpm:
		_judged_bpm = _loop.click_bpm
		_lane.clear()
	_lane.advance(bars, delta)
	if _loop.strikes != _strikes:
		_strikes = _loop.strikes
		if judges:
			var color := _lane.strike(_loop.strike_ms, _loop.strike_offbeat, 60_000.0 / _loop.click_bpm)
			if not _loop.strike_offbeat and _loop.strike_beat < n:
				_marks[_loop.strike_beat] = Color(color, 1.0)


func _draw_dots() -> void:
	var n := _marks.size()
	var step := _dots.size.x / maxi(n, 1)
	for i in n:
		var now: bool = _clicks and i == _loop.get("heard_beat", -1)
		var color := (Ui.GOLD if i == 0 else Ui.CREAM) if now else Color(Ui.CREAM, 0.25)
		var mark := _marks[i]
		if mark.a > 0.0:
			color = color.lerp(Color(mark, 1.0), minf(2.0 * mark.a, 1.0))
		_dots.draw_circle(Vector2(step * (i + 0.5), _dots.size.y / 2.0), DOT if now else 0.75 * DOT, color)
