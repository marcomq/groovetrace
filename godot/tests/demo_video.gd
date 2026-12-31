extends "res://tests/app_driver.gd"
## Plays on the real app in a window, for `./build.sh demo-video`: fingers with a visible mark, a recorded guitar
## in the emulated microphone. Writes frames, their times and the sound to OUT; the clock is that of the sound.

const BPM := 100
const BAR := 2.4
## A part's length.
const PART := 4 * BAR
## Seconds from where the guitar begins: the verse twice and once alone, a layer of bass and tune, and all of it.
const LAYER := 3 * PART
const VERSE_END := LAYER + 3 * PART
## The same for the chorus, whose layer is only a tune, and then the song.
const CHORUS := VERSE_END + BAR
const CHORUS_LAYER := CHORUS + 3 * PART
const SONG := CHORUS_LAYER + 2 * PART + 1.6
## The cuts that leave 35 s of it, on bar lines: from, to, and how long the sound before fades out.
const SHORT := [
	[-2.5, -1.8, 0.01],
	[2 * BAR, PART + 3 * BAR, 0.01],
	[2 * PART + BAR, LAYER - BAR, 0.01],
	[LAYER + 2 * BAR, SONG - 0.6, 0.4],
	[SONG + PART, SONG + PART + 3 * BAR, 0.01],
]
## How long the guitar plays on after ■ Done, until the loop has taken over.
const PLAY_ON := 1.25
var _out := OS.get_environment("OUT")
var _stems := OS.get_environment("STEMS")
var _mark := Mark.new()
var _filming := false
## The second the guitar begins at.
var _zero := 3.0
## All the sound but what is on the tape now, which began at frame `_taped_from` of the device.
var _sound := PackedFloat32Array()
var _taped_from := 0
## Left out of the video, [from, to] in seconds: at both ends the same is played.
var _cuts := []
var _times := PackedStringArray()
## Where the finger goes and when: second, x, y as parts of the picture.
var _touches := PackedStringArray()
var _saving: Array[int] = []


## Where the finger is: a ring that closes in, filled while it presses.
class Mark extends Node2D:
	var near := 0.0
	var down := false

	func _draw() -> void:
		if near <= 0.0:
			return
		var r := lerpf(75.0, 38.0, near)
		draw_circle(Vector2.ZERO, r, Color(1, 1, 1, 0.55 if down else 0.18 * near))
		draw_arc(Vector2.ZERO, r, 0.0, TAU, 48, Color(1, 1, 1, near), 5.0, true)

	func show_as(near_: float, down_: bool) -> void:
		near = near_
		down = down_
		queue_redraw()


func _initialize() -> void:
	OS.low_processor_usage_mode = false
	if _out == "" or _stems == "" or not own_folder("_demo"):
		print("demo_video: OUT and STEMS are needed, and the demo's own folder: ", OS.get_user_data_dir())
		quit(1)
		return
	_run()


func _run() -> void:
	await process_frame
	DisplayServer.window_set_vsync_mode(DisplayServer.VSYNC_DISABLED)
	Engine.max_fps = 30
	await open_app()
	app._intro.hide()
	if OS.get_environment("VIDEO") == "social":
		root.borderless = true # with a frame macOS keeps it as low as the screen
		root.size = 2 * SCREEN
	guitar.player_speed(1.0)
	var layer := CanvasLayer.new()
	layer.layer = 1100 # above the dialogs, which Godot draws at 1024
	layer.add_child(_mark)
	root.add_child(layer)
	app._latency[app._route] = 0.0
	app._use_latency()
	app._put("monitor", true)
	guitar.publish("fx.control", JSON.stringify({"kind": "headphones", "connected": true}))
	guitar.take_event.connect(func(kind: String, slot: int, bars: int, bpm: float, passes: int, choices: PackedInt32Array,
			why: String, _start: int, _available: int) -> void:
		_log("take %s slot %d, %d bars, %.2f BPM, %d passes, choices %s %s" % [kind, slot, bars, bpm, passes, choices, why]))
	guitar.loop_event.connect(func(kind: String, slot: int, bars: int, why: String) -> void:
		_log("loop %s slot %d, %d %s" % [kind, slot, bars, why]))
	check(await until(func() -> bool: return guitar.headphones()), "headphones")
	await create_timer(1.0).timeout

	_play_next(PackedFloat32Array())
	_film()
	if OS.get_environment("VIDEO") == "metronome":
		await _perform_to_the_click()
	else:
		await _perform()
	_filming = false
	await frames(2)
	_sound.append_array(guitar.player_tape())
	for task in _saving:
		WorkerThreadPool.wait_for_task_completion(task)
	_write("frames.txt", "\n".join(_times).to_utf8_buffer())
	_write("cuts.txt", "\n".join(_cuts.map(func(cut: Array) -> String: return " ".join(cut.map(str)))).to_utf8_buffer())
	_write("touches.txt", "\n".join(_touches).to_utf8_buffer())
	_write("sound.f32", _sound.to_byte_array())
	print("Demo: ok" if _failures == 0 else "Demo: %d failed" % _failures)
	app.free()
	app = null
	quit(mini(_failures, 1))


# --- The performance --------------------------------------------------------------------------------------

## Plays `input` into the microphone from now on. The sound underway at that moment is lost: it has to be silent.
func _play_next(input: PackedFloat32Array) -> void:
	var tape: PackedFloat32Array = guitar.player_tape()
	var from: int = guitar.player_play(input)
	if not _times.is_empty():
		_sound.append_array(tape)
		_sound.resize(_sound.size() + from - _taped_from - tape.size())
	_taped_from = from


## `stem` over and over for `seconds`, fading out at the end.
func _put(input: PackedFloat32Array, stem: PackedFloat32Array, at_s: float, seconds: float) -> void:
	var from := roundi(at_s * RATE)
	var n := roundi(seconds * RATE)
	var fade := RATE / 20
	for i in n:
		input[from + i] += stem[i % stem.size()] * minf(1.0, float(n - i) / fade)


func _stem(name: String) -> PackedFloat32Array:
	var wav := FileAccess.get_file_as_bytes(_stems.path_join(name + ".wav"))
	var at := 12
	while at + 8 <= wav.size():
		var size := wav.decode_u32(at + 4)
		if wav.slice(at, at + 4) == "data".to_ascii_buffer():
			return wav.slice(at + 8, at + 8 + size).to_float32_array()
		at += 8 + size + size % 2
	check(false, "no sound in %s/%s.wav" % [_stems, name])
	return PackedFloat32Array([0.0])


func _playing(slot: int) -> Callable:
	return func() -> bool: return app._loop.playing == slot


func _listening() -> bool:
	return app._take == "listening"


## Verse and chorus with their layers, the song, and the hall.
func _perform() -> void:
	var input := PackedFloat32Array()
	input.resize(int((_zero + SONG) * RATE))
	_put_verse(input, _zero)
	_put(input, _stem("chorus"), _zero + CHORUS, 2 * PART + PLAY_ON)
	_put(input, _stem("chorus-melody"), _zero + CHORUS_LAYER, PART)
	_play_next(input)
	if OS.get_environment("VIDEO") == "social":
		_cuts = SHORT.map(func(cut: Array) -> Array: return [_zero + cut[0], _zero + cut[1], cut[2]])
	else:
		for from in [0.0, CHORUS]:
			_cuts.append([_zero + from + 1.5 * BAR, _zero + from + 1.5 * BAR + PART])

	await _tap(-1.2, app._controls.record, "● Record", _listening)
	await _verse()
	await _tap(VERSE_END - 0.2, app._controls.play, "■ Stop", _playing(-1))
	await _tap(CHORUS - 1.0, app._controls.record, "● Record", _listening)
	await _tap(CHORUS + 2 * PART + 0.15, app._controls.record, "■ Done", _part_of(1))
	await _tap(CHORUS_LAYER - 1.0, app._controls.layer, "+ Layer", app._is_layering)
	await _tap(CHORUS_LAYER + PART + 0.2, app._controls.layer, "■ Done", _layer_on(1))
	await _tap(CHORUS_LAYER + 2 * PART - 0.2, app._controls.play, "■ Stop", _playing(-1))
	await _tap(SONG, app._controls.play, "▶ Play song", _playing(0))
	await _tap(SONG + BAR, button(app, "Effects"), "Effects", func() -> bool: return app._effects.visible)
	await _pull(SONG + 1.75 * BAR, "reverb_mix", 0.55)
	await _pull(SONG + 3 * BAR, "decay_s", 4.0)
	await _tap(SONG + 5 * BAR, app._effects.get_ok_button(), "Effects", func() -> bool: return not app._effects.visible)
	await _tap(SONG + 2 * PART - 0.1, app._controls.play, "■ Stop", _playing(-1))
	await _until_s(_zero + SONG + 2 * PART + 3.5)


## The verse to the click, which goes off for the last pass.
func _perform_to_the_click() -> void:
	await _tap(-1.5, app._metronome_button, "Metronome", func() -> bool: return app._metronome.visible)
	await _hold_minus()
	await create_timer(1.0).timeout
	var downbeat := await _a_downbeat()
	_zero = downbeat + 3 * BAR
	_cuts.append([downbeat - 0.3, downbeat - 0.3 + 2 * BAR])
	var input := PackedFloat32Array()
	input.resize(int((LAYER + 2 * PART) * RATE))
	_put_verse(input, 0.0)
	await _play_at(input, _zero)

	await _tap(-1.4, app._controls.record, "● Record", _listening)
	await _verse()
	await _tap(LAYER + 2 * PART + 0.9 * BAR, app._metronome_button, "Metronome off", func() -> bool: return not app._metronome.visible)
	await _tap(VERSE_END + PART - 0.2, app._controls.play, "■ Stop", _playing(-1))
	await _until_s(_zero + VERSE_END + PART + 2.5)


func _put_verse(input: PackedFloat32Array, at_s: float) -> void:
	_put(input, _stem("verse"), at_s, 2 * PART + PLAY_ON)
	_put(input, _stem("verse-bass"), at_s + LAYER, PART)
	_put(input, _stem("verse-melody"), at_s + LAYER + PART, PART)


## From the first note to the finished layer.
func _verse() -> void:
	await _tap(2 * PART + 0.15, app._controls.record, "■ Done", _part_of(0))
	await _tap(LAYER - 1.0, app._controls.layer, "+ Layer", app._is_layering)
	await _tap(LAYER + 2 * PART + 0.2, app._controls.layer, "■ Done", _layer_on(0))


func _hold_minus() -> void:
	var tempo: Control = app._metronome._tempo
	if not await _reach(tempo._minus, "−"):
		return
	await _approach(_place(tempo._minus, Vector2(0.5, 0.5)))
	_finger(_mark.position, true)
	await until(func() -> bool: return tempo.value <= BPM)
	_finger(_mark.position, false)
	_leave()
	check(await until(func() -> bool: return app._loop.click_bpm == BPM), "the click goes at %s" % app._loop.click_bpm)
	_log("%d BPM" % tempo.value)


## The second of the last click that began a bar: those are the higher ones.
func _a_downbeat() -> float:
	await _until_s(_now() + 1.5 * BAR)
	var tape: PackedFloat32Array = guitar.player_tape()
	var i := tape.size() - RATE / 20
	while i > 0:
		if absf(tape[i]) > 0.02:
			while level(tape, float(i - 480) / RATE, float(i) / RATE) > 0.001:
				i -= 48
			var click := tape.slice(i, i + 1440)
			if strength(click, 1600.0) > strength(click, 1000.0):
				return float(_sound.size() + i) / RATE
		i -= 24
	check(false, "the metronome clicks")
	return _now()


## `input` begins at second `at_s` to the millisecond, although nobody knows how much sound is underway.
func _play_at(input: PackedFloat32Array, at_s: float) -> void:
	var beat := BAR / 4
	await until(func() -> bool:
		var into := fposmod(_now() - at_s, beat)
		return into > 0.15 * beat and into < 0.35 * beat)
	_play_next(PackedFloat32Array())
	var step := 0
	for _try in 20:
		var before := _sound.size()
		var lead := PackedFloat32Array()
		lead.resize(roundi(at_s * RATE) - before - step)
		_play_next(lead + input)
		if absi(_sound.size() - before - step) <= RATE / 1000:
			return
		step = _sound.size() - before
	check(false, "the guitar begins on the click")


func _part_of(slot: int) -> Callable:
	return func() -> bool: return app._take == "" and app._loop.playing == slot and app._bars(slot) == 4


func _layer_on(slot: int) -> Callable:
	return func() -> bool: return app._layers(slot) == 1 and not app._is_layering()


func _now() -> float:
	return float(_sound.size() + guitar.player_heard()) / RATE


func _until_s(at_s: float) -> void:
	check(await until(func() -> bool: return _now() >= at_s, 120.0), "the audio runs")


func _log(what: String) -> void:
	print("%7.2f  %s" % [_now(), what])


## The finger is on `c` at second `at_s` after the guitar began.
func _tap(at_s: float, c: Control, what: String, done: Callable) -> void:
	await _until_s(_zero + at_s - APPROACH_S - 0.1)
	await press(c, what, done)
	_log(what)


# --- The finger -------------------------------------------------------------------------------------------

const APPROACH_S := 0.35
const PRESS_S := 0.15


func _touch(c: Control, at: Vector2, hold_s: float) -> void:
	await _approach(_place(c, at))
	_finger(_mark.position, true)
	await create_timer(maxf(hold_s, PRESS_S)).timeout
	_finger(_mark.position, false)
	await process_frame
	_leave()


func _approach(place: Vector2) -> void:
	_mark.position = place
	var part := place / root.get_visible_rect().size
	_touches.append("%.4f %.4f %.4f" % [_now(), part.x, part.y])
	var tween := create_tween()
	tween.tween_method(func(near: float) -> void: _mark.show_as(near, false), 0.0, 1.0, APPROACH_S)
	await tween.finished


func _leave() -> void:
	create_tween().tween_method(func(near: float) -> void: _mark.show_as(near, false), 1.0, 0.0, 0.25)


func _finger(place: Vector2, down: bool) -> void:
	_mark.position = place
	_mark.show_as(1.0, down)
	var event := InputEventMouseButton.new()
	event.button_index = MOUSE_BUTTON_LEFT
	event.button_mask = MOUSE_BUTTON_MASK_LEFT if down else 0
	event.pressed = down
	event.position = place
	event.global_position = place
	root.push_input(event, true)


## Drags the fader of `knob` to `value` within a second, from second `at_s` on.
func _pull(at_s: float, knob: String, value: float) -> void:
	await _until_s(_zero + at_s - APPROACH_S)
	var slider: VSlider = app._effects._faders[knob]
	if not await _reach(slider, knob):
		return
	var grip := slider.get_theme_icon("grabber").get_size().y
	var place := func(v: float) -> Vector2:
		var part := (v - slider.min_value) / (slider.max_value - slider.min_value)
		return _place(slider, Vector2(0.5, 1.0 - (part * (slider.size.y - grip) + grip / 2.0) / slider.size.y))
	var from := slider.value
	await _approach(place.call(from))
	_finger(_mark.position, true)
	for step in range(1, 31):
		var next: Vector2 = place.call(lerpf(from, value, smoothstep(0.0, 1.0, step / 30.0)))
		var move := InputEventMouseMotion.new()
		move.button_mask = MOUSE_BUTTON_MASK_LEFT
		move.relative = next - _mark.position
		move.position = next
		move.global_position = next
		_mark.position = next
		root.push_input(move, true)
		await process_frame
	_finger(_mark.position, false)
	_leave()
	check(absf(slider.value - value) <= 0.05 * (slider.max_value - slider.min_value), "%s: %s, not %s" % [knob, slider.value, value])
	_log("%s %.2f" % [knob, slider.value])


# --- The film ---------------------------------------------------------------------------------------------

## Each picture is the one drawn in the frame before. Behind other windows Godot draws nothing by itself.
func _film() -> void:
	_filming = true
	await process_frame
	var drawn_at := _now()
	while _filming:
		await process_frame
		# Saving takes longer than drawing: what is cut out leaves time for it.
		if _cuts.any(func(cut: Array) -> bool: return drawn_at > cut[0] + 0.3 and drawn_at < cut[1] - 0.3):
			drawn_at = _now()
			continue
		if not DisplayServer.window_can_draw():
			RenderingServer.force_draw(false)
		var image := root.get_texture().get_image()
		var name := "%05d.jpg" % _times.size()
		_times.append("%s %.4f" % [name, drawn_at])
		drawn_at = _now()
		_saving.append(WorkerThreadPool.add_task(func() -> void: image.save_jpg(_out.path_join(name), 0.95)))


func _write(name: String, bytes: PackedByteArray) -> void:
	var file := FileAccess.open(_out.path_join(name), FileAccess.WRITE)
	if check(file != null, "can't write " + name):
		file.store_buffer(bytes)
