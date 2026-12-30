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
## The verdict stands in the uppermost part, the marks rise below it.
const HEIGHT := 83.0
const TEXT_HEIGHT := 28.0
const TEXT_SIZE := 18
## A strike this far from any eighth, in beats, was not meant for one.
const NOT_MEANT := 3.0 / 16.0
## The player's place is that of the last `KEPT` strikes, once there are `ENOUGH`; before that it is the beat.
const KEPT := 16
const ENOUGH := 4
## After so many strikes elsewhere it is found anew: who drifts away from the click comes round to the next beat.
const AWAY := 4
## The tempo is said to change after so many strikes that moved by so much, along a line that explains most of it.
const TREND_STRIKES := 8
const TREND_MS := 30.0
const TREND_FIT := 0.6
## Closer to the beat than this is on it.
const ON_BEAT_MS := 10.0
const BARS := 4.0
## After a pause this long the player's place is found anew.
const PAUSE_S := 6.0
const WAITING := "Play along: left is early, right is late"
## Of the last strikes, in ms: on the beats, and on the eighths between them.
var _on: Array[float] = []
var _off: Array[float] = []
## Strikes since the last on a beat, and since the last on an eighth between.
var _away := [0, 0]
## [ms, colour, age in bars] of each mark still in sight.
var _marks := []
var _since := 0.0
## Stands in place of the verdict.
var says := ""
## Stands there until there are enough strikes for one.
var waiting := ""


func _init() -> void:
	custom_minimum_size.y = HEIGHT
	clip_contents = true


func clear() -> void:
	_on.clear()
	_off.clear()
	_marks.clear()
	_away = [0, 0]


## A strike `ms` after its beat (below 0: before), or after the eighth behind it; the colour it gets.
func strike(ms: float, offbeat: bool, beat_ms: float) -> Color:
	_since = 0.0
	var meant := absf(ms) <= NOT_MEANT * beat_ms
	var last := _off if offbeat else _on
	_away = [_away[0] + 1, _away[1] + 1]
	if meant and _away[int(offbeat)] > AWAY:
		last.clear()
	var color := color_of(ms - _place(last)) if meant else Color(Ui.CREAM, 0.3)
	if meant:
		_away[int(offbeat)] = 0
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
	if says != "":
		return says
	var last := _shown()
	if last.size() < ENOUGH:
		return tr(WAITING) if waiting == "" else waiting
	var moved := _moved(last)
	if absf(moved) >= TREND_MS:
		return tr("Slowing down against the click") if moved > 0.0 else tr("Speeding up against the click")
	var place := _place(last)
	var beside := 0.0
	for ms in last:
		beside += absf(ms - place) / last.size()
	var steady := tr("Steady") if beside <= NEAR_MS else tr("Uneven")
	var on_beat := is_same(last, _on)
	if absf(place) <= ON_BEAT_MS:
		return (tr("%s, on the beat") if on_beat else tr("%s, on the offbeat")) % steady
	var where := ""
	if place > 0.0:
		where = tr("%s, laid back: %d ms behind the beat") if on_beat \
			else tr("%s, laid back: %d ms behind the offbeat")
	else:
		where = tr("%s, pushing: %d ms ahead of the beat") if on_beat \
			else tr("%s, pushing: %d ms ahead of the offbeat")
	return where % [steady, roundi(absf(place))]


## What band and words are about: the beats, or the eighths between them when only those are played.
func _shown() -> Array[float]:
	return _off if _on.is_empty() or _away[0] > AWAY else _on


## The middle one of `last`: a single slip doesn't move it.
static func _place(last: Array[float]) -> float:
	if last.size() < ENOUGH:
		return 0.0
	var sorted := last.duplicate()
	sorted.sort()
	return (sorted[(sorted.size() - 1) / 2] + sorted[sorted.size() / 2]) / 2.0


## By how many ms the strikes of `last` have moved in one direction; 0 when they just scatter.
func _moved(last: Array[float]) -> float:
	var n := last.size()
	if n < TREND_STRIKES:
		return 0.0
	var mean := 0.0
	for ms in last:
		mean += ms / n
	var xy := 0.0
	var xx := 0.0
	var yy := 0.0
	for i in n:
		var x := i - (n - 1) / 2.0
		xy += x * (last[i] - mean)
		xx += x * x
		yy += (last[i] - mean) * (last[i] - mean)
	return xy / xx * (n - 1) if yy > 0.0 and xy * xy / (xx * yy) >= TREND_FIT else 0.0


func _x(ms: float) -> float:
	return size.x * (0.5 + 0.48 * clampf(ms / WIDE_MS, -1.0, 1.0))


func _draw() -> void:
	draw_style_box(Ui.box(Color(0.0, 0.0, 0.0, 0.45), 10, Color(0, 0, 0, 0.6), 2, 0), Rect2(Vector2.ZERO, size))
	var place := _place(_shown())
	var left := _x(place - NEAR_MS)
	draw_rect(Rect2(left, 2.0, _x(place + NEAR_MS) - left, size.y - 4.0), Color(IN_TIME, 0.16))
	draw_line(Vector2(_x(0.0), TEXT_HEIGHT), Vector2(_x(0.0), size.y - 2.0), Color(Ui.CREAM, 0.7), 2.0)
	for m in _marks:
		var old: float = m[2] / BARS
		var color: Color = m[1]
		color.a *= 1.0 - old
		var y := lerpf(size.y - 9.0, TEXT_HEIGHT + 4.0, old)
		var half := Vector2(5.0 if m[2] > 0.25 else 8.0, 6.0)
		draw_rect(Rect2(Vector2(_x(m[0]), y) - half, 2.0 * half), color)
	var font := get_theme_default_font()
	var line := Vector2(12.0, 21.0)
	var width := size.x - 2.0 * line.x
	draw_string(font, line, tr("◀ early"), HORIZONTAL_ALIGNMENT_LEFT, width, TEXT_SIZE, Color(Ui.CREAM, 0.7))
	draw_string(font, line, tr("late ▶"), HORIZONTAL_ALIGNMENT_RIGHT, width, TEXT_SIZE, Color(Ui.CREAM, 0.7))
	draw_string(font, line, verdict(), HORIZONTAL_ALIGNMENT_CENTER, width, TEXT_SIZE, Ui.CREAM)
