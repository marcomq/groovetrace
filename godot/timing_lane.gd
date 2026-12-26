extends Control
## How the guitar sits on the metronome: every strike is a mark that starts at the bottom and rises, left of the middle
## when it came early, right when late. A player who is always a little late is not wrong: the green band goes where
## the strikes gather, and only what falls out of it changes its colour. Beats and the eighths between them (which may
## swing) have a place of their own.

const Ui = preload("res://ui.gd")
## Up to so many ms from the player's own place is in time; from `FAR_MS` on it is clearly not.
const NEAR_MS := 20.0
const FAR_MS := 45.0
const IN_TIME := Color(0.2, 0.9, 0.3)
const BESIDE := Color(1.0, 0.85, 0.1)
const FAR := Color(1.0, 0.35, 0.1)
## The edges of the lane.
const WIDE_MS := 100.0
## A strike this far from any eighth, in beats, was not meant for one.
const NOT_MEANT := 3.0 / 16.0
## The player's place is that of the last `KEPT` strikes, once there are `ENOUGH`; before that it is the beat.
const KEPT := 16
const ENOUGH := 4
## The tempo is said to change after so many strikes that moved by so much, along a line that explains most of it.
const TREND_STRIKES := 8
const TREND_MS := 30.0
const TREND_FIT := 0.6
## Closer to the beat than this is on it.
const ON_BEAT_MS := 10.0
const BARS := 4.0
## After a pause this long the player's place is found anew.
const PAUSE_S := 6.0
const WAITING := "Play to the click: left is early, right is late"
## Of the last strikes, in ms: on the beats, and on the eighths between them.
var _on: Array[float] = []
var _off: Array[float] = []
## [ms, colour, age in bars] of each mark still in sight.
var _marks := []
var _since := 0.0


func _init() -> void:
	custom_minimum_size.y = 130
	clip_contents = true


func clear() -> void:
	_on.clear()
	_off.clear()
	_marks.clear()


## A strike `ms` after its beat (below 0: before), or after the eighth behind it; the colour it gets.
func strike(ms: float, offbeat: bool, beat_ms: float) -> Color:
	_since = 0.0
	var meant := absf(ms) <= NOT_MEANT * beat_ms
	var color := color_of(ms - _place(_off if offbeat else _on)) if meant else Color(Ui.CREAM, 0.3)
	if meant:
		var last := _off if offbeat else _on
		last.append(ms)
		if last.size() > KEPT:
			last.pop_front()
	_marks.append([ms, color, 0.0])
	return color


static func color_of(off_ms: float) -> Color:
	if absf(off_ms) <= NEAR_MS:
		return IN_TIME
	return BESIDE if absf(off_ms) <= FAR_MS else FAR


## Time goes on, by so many bars.
func advance(bars: float, delta: float) -> void:
	_since += delta
	if _since > PAUSE_S:
		clear()
	for m in _marks:
		m[2] += bars
	_marks = _marks.filter(func(m: Array) -> bool: return m[2] < BARS)
	queue_redraw()


## Where the player is, in words.
func verdict() -> String:
	if _on.size() < ENOUGH:
		return WAITING
	var moved := _moved()
	if absf(moved) >= TREND_MS:
		return "Slowing down against the click" if moved > 0.0 else "Speeding up against the click"
	var place := _place(_on)
	var beside := 0.0
	for ms in _on:
		beside += absf(ms - place) / _on.size()
	var steady := "Steady" if beside <= NEAR_MS else "Uneven"
	if absf(place) <= ON_BEAT_MS:
		return steady + ", on the beat"
	return "%s, %s: %d ms %s the beat" % [
		steady, "laid back" if place > 0.0 else "pushing", roundi(absf(place)), "behind" if place > 0.0 else "ahead of"]


## The middle one of `last`: a single slip doesn't move it.
static func _place(last: Array[float]) -> float:
	if last.size() < ENOUGH:
		return 0.0
	var sorted := last.duplicate()
	sorted.sort()
	return (sorted[(sorted.size() - 1) / 2] + sorted[sorted.size() / 2]) / 2.0


## By how many ms the strikes on the beats have moved in one direction; 0 when they just scatter.
func _moved() -> float:
	var n := _on.size()
	if n < TREND_STRIKES:
		return 0.0
	var mean := 0.0
	for ms in _on:
		mean += ms / n
	var xy := 0.0
	var xx := 0.0
	var yy := 0.0
	for i in n:
		var x := i - (n - 1) / 2.0
		xy += x * (_on[i] - mean)
		xx += x * x
		yy += (_on[i] - mean) * (_on[i] - mean)
	return xy / xx * (n - 1) if yy > 0.0 and xy * xy / (xx * yy) >= TREND_FIT else 0.0


func _x(ms: float) -> float:
	return size.x * (0.5 + 0.48 * clampf(ms / WIDE_MS, -1.0, 1.0))


func _draw() -> void:
	draw_style_box(Ui.box(Color(0.0, 0.0, 0.0, 0.45), 10, Color(0, 0, 0, 0.6), 2, 0), Rect2(Vector2.ZERO, size))
	var place := _place(_on)
	var left := _x(place - NEAR_MS)
	draw_rect(Rect2(left, 2.0, _x(place + NEAR_MS) - left, size.y - 4.0), Color(IN_TIME, 0.16))
	draw_line(Vector2(_x(0.0), 2.0), Vector2(_x(0.0), size.y - 2.0), Color(Ui.CREAM, 0.7), 2.0)
	var font := get_theme_default_font()
	draw_string(font, Vector2(12, 26), "◀ early", HORIZONTAL_ALIGNMENT_LEFT, -1, 18, Color(Ui.CREAM, 0.7))
	draw_string(font, Vector2(size.x - 132, 26), "late ▶", HORIZONTAL_ALIGNMENT_RIGHT, 120, 18, Color(Ui.CREAM, 0.7))
	for m in _marks:
		var old: float = m[2] / BARS
		var color: Color = m[1]
		color.a *= 1.0 - old
		var y := (size.y - 14.0) * (1.0 - old)
		var half := Vector2(5.0 if m[2] > 0.25 else 8.0, 9.0)
		draw_rect(Rect2(Vector2(_x(m[0]), y) - half, 2.0 * half), color)
