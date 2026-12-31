extends VBoxContainer
## The metronome: its tempo, Tap, the time signature, the beats as dots, and how the guitar sits on them
## (`timing_lane.gd`). Without parts it sets the tempo and the time signature of the first one; with parts it starts at
## their tempo and goes back to it when one plays, or takes them along to its own. The looper itself keeps the click
## out of what the microphone records. "Auto", which it starts with, is silent while the engine guesses
## the tempo and the time signature of what is played, and corrects itself: once they hold, the click joins in. With
## parts, while none plays, a tap on "Auto" does the same for a tempo beside theirs.
## Open it runs, closed it is off. Without its sound the rest goes on. Opened during a recording it is only looked at
## until that ends.

const Ui = preload("res://ui.gd")
const Stepper = preload("res://stepper.gd")
const TimingLane = preload("res://timing_lane.gd")
const METERS := preload("res://settings.gd").METERS
const SLOWEST := 40
const FASTEST := 240
## Beside the parts the click may have any tempo the engine knows.
const PARTS_SLOWEST := 30
const PARTS_FASTEST := 300
## A pause this long starts the tapping anew.
const TAP_PAUSE_MS := 2000
const TAPS := 8
## Between two tries to hand over the tempo, so that a held button doesn't fill the queue.
const SEND_S := 0.1
const DOT := 20.0
const ROW_HEIGHT := 72.0
enum Auto { OFF, LISTENING }
## A guess is forgotten after so long without a new one; what was heard stays to be read as long as `HEARD_S`.
const FORGET_S := 15.0
const HEARD_S := 5.0
var _tempo := Stepper.new()
var _tap: Button
var _auto_button: Button
var _auto := Auto.OFF
## The button is on, until the tempo or the time signature is set by hand.
var _by_ear := true
## Since the metronome was opened, Auto found the tempo.
var _found := false
var _auto_s := 0.0
## What was heard, as long as it is to be read.
var _heard := ""
var _heard_s := 0.0
var _meter := OptionButton.new()
var _take_along: Button
## Why the tempo can't be set.
var _locked := Label.new()
var _dots := Control.new()
var _lane := TimingLane.new()
var _taps: Array[int] = []
var _guitar: Node
var _loop := {}
var _clicks := false
## Opened during a recording: until that ends it shows, and does not run.
var _only_shown := false
## Auto found the beat in what the microphone hears: strikes and beat are late by the same.
var _joined := false
var _send_in := 0.0
## Its own tempo beside the parts; 0 for theirs.
var _own := 0.0
var _alone := true
var _strikes := 0
## The tempo the lane's strikes were played at.
var _judged_bpm := 0.0
## For each beat of the bar the colour of its last strike, fading out within a bar.
var _marks: Array[Color] = []

signal tempo_chosen(bpm: float)
signal meter_chosen(beats_per_bar: int)
signal parts_tempo_chosen(bpm: int)


func setup(guitar: Node, bpm: float) -> void:
	_guitar = guitar
	add_theme_constant_override("separation", 8)
	var row := HBoxContainer.new()
	row.add_theme_constant_override("separation", 6)
	add_child(row)
	_tempo.setup("%d BPM", SLOWEST, FASTEST, roundi(bpm))
	_tempo.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_tempo.size_flags_stretch_ratio = 3.0
	_tempo.value_changed.connect(func(v: int) -> void:
		if _alone:
			_by_hand()
			_joined = false
			tempo_chosen.emit(float(v))
		else:
			_only_shown = false
			_found = false
			_end_auto()
			_own = v)
	row.add_child(_tempo)
	_tap = Ui.big(row, "Tap", Ui.PEDAL.darkened(0.35), func() -> void: pass)
	_auto_button = Ui.big(row, "Auto", Ui.PEDAL.darkened(0.35), _toggle_auto)
	for b in [_tempo._minus, _tempo._plus, _tap, _auto_button]:
		b.custom_minimum_size.y = ROW_HEIGHT
	_tap.button_down.connect(func() -> void: tap(Time.get_ticks_msec()))
	var bar := Ui.row(self)
	for m in METERS:
		_meter.add_item("%d/4" % m)
	_meter.custom_minimum_size = Vector2(110, 2.0 * DOT + 16.0)
	_meter.tooltip_text = "Time signature"
	_meter.item_selected.connect(func(i: int) -> void:
		if _found:
			print("guitar_pal: metronome %d/4 set by hand" % METERS[i])
		_by_hand()
		meter_chosen.emit(METERS[i]))
	bar.add_child(_meter)
	_take_along = Ui.big(bar, "", Ui.PEDAL.darkened(0.35), func() -> void: parts_tempo_chosen.emit(_tempo.value))
	_take_along.custom_minimum_size = _meter.custom_minimum_size
	_take_along.size_flags_horizontal = Control.SIZE_FILL
	_take_along.add_theme_font_size_override("font_size", 20)
	_locked.add_theme_font_size_override("font_size", 18)
	_locked.add_theme_color_override("font_color", Color(Ui.CREAM, 0.7))
	bar.add_child(_locked)
	_dots.custom_minimum_size.y = 2.0 * DOT + 16.0
	_dots.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_dots.draw.connect(_draw_dots)
	bar.add_child(_dots)
	add_child(_lane)
	hide()


## `recording`: it must not change what is being recorded.
func open(recording: bool) -> void:
	_only_shown = recording
	show()


## The audio started anew, without a click.
func on_started() -> void:
	_clicks = false
	_auto = Auto.OFF
	_joined = false


func _toggle_auto() -> void:
	if _auto == Auto.LISTENING:
		if _alone:
			_by_hand()
		else:
			_end_auto()
	else:
		_listen()


func _listen() -> void:
	_by_ear = true
	_only_shown = false
	_found = false
	_joined = false
	_auto = Auto.LISTENING
	_auto_s = 0.0
	_heard = ""
	_clicks = false
	_guitar.metronome(false)
	_guitar.auto_metronome(true)


func _by_hand() -> void:
	_by_ear = false
	_only_shown = false
	_end_auto()


## The tempo stays as it is; who still waited for one gets the click at the tempo shown.
func _end_auto() -> void:
	_heard = ""
	if _auto != Auto.OFF:
		_auto = Auto.OFF
		_guitar.auto_metronome(false)


## What the engine hears: a guess, or with `done` what its click joined in with.
func on_groove(bpm: float, beats_per_bar: int, done: bool) -> void:
	if _auto == Auto.OFF:
		# Given up too late: the click has joined in, and `refresh` turns it off if nobody wants it.
		_clicks = _clicks or done
		return
	var says := tr("Sounds like %d BPM, %d/4: keep playing") % [roundi(bpm), beats_per_bar]
	if done:
		says = tr("Heard %d BPM, %d/4? Tap %d/4 to change it") % [roundi(bpm), beats_per_bar, beats_per_bar]
	if says != _heard or done:
		print("guitar_pal: metronome heard %.1f BPM, %d/4%s" % [bpm, beats_per_bar, ", done" if done else ""])
	if done:
		_auto = Auto.OFF
		_found = true
		_joined = true
		_clicks = true
	_auto_s = 0.0
	_heard = says if _alone or not done else ""
	_heard_s = HEARD_S
	if not _alone:
		_own = bpm
		return
	tempo_chosen.emit(bpm)
	meter_chosen.emit(beats_per_bar)


## One tap at `now` ms: from the second on, the tempo is their mean.
func tap(now: int) -> void:
	if not _taps.is_empty() and now - _taps[-1] > TAP_PAUSE_MS:
		_taps.clear()
	_taps.append(now)
	_taps = _taps.slice(-TAPS)
	if _taps.size() > 1 and _taps[-1] > _taps[0]:
		if _alone:
			_by_hand()
		_tempo.value = roundi(60000.0 * (_taps.size() - 1) / (_taps[-1] - _taps[0]))


## `quiet`: something else needs the microphone or the speaker. `busy`: the tempo has to stay. `judges`: the delay
## is known, without which nobody can say whether a strike is in time. `recording`: as in `open`.
func refresh(loop: Dictionary, settings: Dictionary, quiet: bool, busy: bool, judges: bool, recording: bool,
		delta: float) -> void:
	_loop = loop
	_only_shown = _only_shown and recording
	_alone = Array(loop.get("slot_bars", [])).max() == 0
	var runs := visible and not _only_shown
	var follows_parts: bool = not _alone and (busy or loop.running)
	if _auto != Auto.OFF and (not runs or quiet or follows_parts):
		_end_auto()
	if not runs or follows_parts:
		_found = false
		_joined = false
	elif quiet:
		# Afterwards the click starts anew, somewhere else.
		_joined = false
	elif _alone and _by_ear and not (_found and (_joined or settings.click)) and _auto == Auto.OFF and not loop.running:
		_listen()
	var clicks := runs and not quiet and _auto != Auto.LISTENING
	if clicks != _clicks:
		_clicks = clicks
		_guitar.metronome(clicks)
	_tempo.min_value = SLOWEST if _alone else PARTS_SLOWEST
	_tempo.max_value = FASTEST if _alone else PARTS_FASTEST
	_tempo.enabled = not busy and not loop.running
	if _alone or not _tempo.enabled:
		_own = 0.0
	if not visible:
		_heard = ""
		_strikes = loop.strikes
		_lane.clear()
		_lane.hide()
		return
	_tap.disabled = not _tempo.enabled
	_auto_button.disabled = follows_parts or loop.running
	_meter.visible = _alone
	# What Auto guessed can be put right during the take, too.
	var guessed := _alone and _found and _heard != ""
	_meter.disabled = not (_tempo.enabled or guessed) or not _alone
	_meter.select(METERS.find(settings.beats_per_bar if _alone else int(loop.beats_per_bar)))
	var bpm: float = settings.bpm if _alone else _own if _own > 0.0 else loop.click_bpm
	_tempo.show_value(roundi(bpm))
	_show_auto(delta, settings.click)
	if not _alone:
		var can: Vector2i = _guitar.tempo_range()
		var fits := _tempo.value >= can.x and _tempo.value <= can.y
		_take_along.text = tr("Play the parts at %d BPM") % _tempo.value if fits \
			else tr("Parts: %d to %d BPM") % [can.x, can.y]
		_take_along.disabled = not fits or not _tempo.enabled or _tempo.value == roundi(loop.bpm)
	_take_along.visible = not _alone and _tempo.enabled and _tempo.value != roundi(loop.bpm)
	_locked.visible = not _tempo.enabled and _auto == Auto.OFF
	_locked.text = "To change the tempo: ■ Stop" if loop.running or loop.get("fading", false) \
		else "To change the tempo: ■ Done"
	_send_in -= delta
	if not _only_shown and (_tempo.enabled or _meter_changed(settings)) and _auto == Auto.OFF and _send_in <= 0.0 \
			and (absf(loop.click_bpm - bpm) > 0.01 or (_alone and loop.beats_per_bar != settings.beats_per_bar)):
		_send_in = SEND_S
		_guitar.tempo(bpm, settings.beats_per_bar)
	var in_time: bool = clicks and (judges or (_joined and not settings.click and not loop.running))
	if _only_shown:
		in_time = judges and loop.running
	var silent: bool = clicks and settings.click and recording and not loop.get("layering", false) and not _guitar.headphones()
	_lane.waiting = tr("Over the speaker the click is silent while recording") if silent else ""
	if _only_shown and not in_time:
		_lane.says = tr("Only shown until the recording ends")
	elif clicks and not in_time and _lane.says == "":
		_lane.says = _lane.waiting if silent else tr("To see your hits, measure the sound delay")
	_mark(in_time, delta)
	_dots.queue_redraw()


## Only the time signature is another one: that may change during a take.
func _meter_changed(settings: Dictionary) -> bool:
	return _alone and not _loop.running and absf(_loop.click_bpm - settings.bpm) <= 0.01


func _show_auto(delta: float, sound: bool) -> void:
	var waits := _auto == Auto.LISTENING
	Ui.paint(_auto_button, Ui.GOLD.darkened(0.4) if (_by_ear if _alone else waits or _found) else Ui.PEDAL.darkened(0.35))
	_dots.modulate.a = 0.3 if waits else 1.0
	_lane.says = _heard
	if waits:
		_auto_s += delta
		if _auto_s >= FORGET_S:
			_heard = ""
		if _heard != "":
			_tempo._show()
			return
		_tempo._label.text = "… BPM"
		_lane.says = tr("Auto: just play, the click joins in") if sound else tr("Auto: just play, it finds the beat")
		return
	_tempo._show()
	_heard_s -= delta
	if _heard_s <= 0.0:
		_heard = ""


func _mark(judges: bool, delta: float) -> void:
	var n: int = _loop.beats_per_bar
	if _marks.size() != n:
		_marks.resize(n)
		_marks.fill(Color.TRANSPARENT)
	var bars: float = delta * _loop.click_bpm / (60.0 * n)
	for i in n:
		_marks[i].a = maxf(_marks[i].a - bars, 0.0)
	# Once there it keeps its place, or the buttons above would slide away under the finger.
	var shows := judges or _lane.says != ""
	_lane.visible = _lane.visible or shows
	_lane.modulate.a = float(shows)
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
		var now: bool = (_clicks or _loop.get("running", false)) and i == _loop.get("heard_beat", -1)
		var color := (Ui.GOLD if i == 0 else Ui.CREAM) if now else Color(Ui.CREAM, 0.25)
		var mark := _marks[i]
		if mark.a > 0.0:
			color = color.lerp(Color(mark, 1.0), minf(2.0 * mark.a, 1.0))
		_dots.draw_circle(Vector2(step * (i + 0.5), _dots.size.y / 2.0), DOT if now else 0.75 * DOT, color)
