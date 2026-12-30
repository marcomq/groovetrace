extends "res://tests/app_test.gd"
## Pictures of the real app for the store, for `./build.sh screenshots`: plays chords into the emulated microphone
## and writes a PNG of 1080×1920 for each screen to OUT.

const SIZE := Vector2i(1080, 1920)
var _out := OS.get_environment("OUT")


func _run() -> void:
	await process_frame
	Engine.max_fps = 60
	await open_app()
	app._intro.hide()
	root.borderless = true # with a frame macOS keeps it as low as the screen
	root.size = SIZE
	guitar.take_event.connect(func(kind: String, _s, _b, _t, _p, _c, _w, _st, _a) -> void:
		if kind == "took":
			_took += 1)
	await _plug(true)
	app._latency[app._route] = 0.0
	app._use_latency()

	await _record(times(_verse, 3.1))
	await _name_part(0, "Verse")
	await _add_layer(0, _tune([392.0, 440.0, 493.9, 587.3]))
	await _add_layer(0, _tune([98.0, 73.4, 82.4, 65.4]))
	await _stop()
	# Give the key detector a clear cadence even when the layers obscure the verse.
	await _record(times(strummed([G, D, G, C], BPM), 3.1))
	await _name_part(1, "Chorus")
	await _stop()
	await _record(times(strummed([C, G, D, G], BPM), 3.1))
	await _name_part(2, "Bridge")
	await _stop()

	await press(app._controls.play, "▶ Play song", _is("playing", 0))
	check(await until(func() -> bool: return app._dial.key_of(app._loop) == 1, 40.0), "the key is G")
	await _play_along()
	await _shot("1-loop")
	await _fretboard_shot()
	await _layers_shot()
	await _metronome_shot()
	await _effects_shot()
	print("Screenshots: ok" if _failures == 0 else "Screenshots: %d failed" % _failures)
	app.free()
	app = null
	quit(mini(_failures, 1))


func _name_part(slot: int, name: String) -> void:
	if app._name(slot) != name:
		await _open_part(slot)
		await press(button(app._part_menu, name), name, _named(slot, name))


func _add_layer(slot: int, sound: PackedFloat32Array) -> void:
	var n: int = app._layers(slot)
	await press(app._controls.layer, "+ Layer", app._is_layering)
	await play(sound)
	await press(app._controls.layer, "■ Done", func() -> bool: return app._layers(slot) == n + 1 and not app._is_layering())


## A plucked note on every beat, a bar each.
func _tune(notes: Array) -> PackedFloat32Array:
	return strummed(notes.map(func(freq: float) -> Array: return [freq]), BPM)


## The guitar goes on in real time, so that flower, notes and chords move as they do for a player.
func _play_along() -> void:
	guitar.player_speed(1.0)
	guitar.player_play(times(_verse, 6))
	await create_timer(3.3).timeout


func _shot(name: String) -> void:
	if not DisplayServer.window_can_draw():
		RenderingServer.force_draw(false)
	await frames(2)
	var image := root.get_texture().get_image()
	image.convert(Image.FORMAT_RGB8)
	check(image.get_size() == SIZE, "%s: %s" % [name, image.get_size()])
	check(image.save_png(_out.path_join(name + ".png")) == OK, "can't write " + name)


func _fretboard_shot() -> void:
	await press(app._fretboard_button, "Fretboard", func() -> bool: return app._fretboard.visible)
	await _play_along()
	await _shot("3-fretboard")
	await press(app._fretboard_button, "Fretboard", func() -> bool: return not app._fretboard.visible)


func _layers_shot() -> void:
	await _open_part(0)
	await press(button(app._part_menu, "Layers: mute, solo, export …"), "Layers", _shown(app._layers_dialog))
	await _play_along()
	await _shot("4-layers")
	await press(app._layers_dialog.get_ok_button(), "Layers: Close", _shown(app._layers_dialog, false))


## Strikes a little after the beat, as in `_laid_back`.
func _metronome_shot() -> void:
	await _metronome_on(true)
	guitar.player_speed(1.0)
	guitar.player_play(times(_verse, 6))
	var before: int = app._loop.strikes
	check(await until(func() -> bool: return app._loop.strikes >= before + 3, 10.0), "strikes are heard")
	var late: float = app._loop.strike_ms + (250.0 if app._loop.strike_offbeat else 0.0)
	guitar.set_knob("latency_ms", fposmod(late - 12.0, 500.0))
	await create_timer(12.0).timeout
	await _shot("2-metronome")
	guitar.set_knob("latency_ms", 0.0)
	await _metronome_on(false)


func _effects_shot() -> void:
	await _effects_open()
	await _play_along()
	await _shot("5-effects")
