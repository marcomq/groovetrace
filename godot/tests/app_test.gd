extends "res://tests/app_driver.gd"
## Uses the whole app as a player does and measures what it does to the sound: `./build.sh test-app`. Every
## control has to be pressed at least once. `./build.sh` wants the line "App tests: ok"; a script error ends a
## check early without failing the program.

const Settings = preload("res://settings.gd")
const TimingLane = preload("res://timing_lane.gd")
const Stepper = preload("res://stepper.gd")
const G := [98.0, 146.8, 196.0, 246.9]
const D := [146.8, 220.0, 293.7, 370.0]
const EM := [82.4, 123.5, 164.8, 246.9]
const C := [130.8, 164.8, 261.6, 329.6]
const AM := [110.0, 164.8, 220.0, 329.6]
const F := [87.3, 130.8, 174.6, 261.6]
const BPM := 120.0
## Seconds of a bar in 4/4 at `BPM`.
const BAR := 2.0
## Levels of what counts as sound, and as silence.
const LOUD := 0.002
const QUIET := 0.0002
## What can be pressed in which state: `on`, `off`, `hint` (pale, says what is missing), `-` (not shown).
## A new control or state gets its place here first.
const STATES := {
	"":                       "record layer play edit retake delete_part undo redo tempo tap auto meter",
	"no part":                "on     hint  off  -    -      -           -    -    on    on  on   on",
	"recording the first":    "on     off   off  -    -      -           -    -    off   off on   off",
	"a part plays":           "on     on    on   on   on     on          hint hint off   off off  -",
	"a layer is recorded":    "off    on    on   off  off    off         off  off  off   off off  -",
	"stopped":                "on     hint  on   on   hint   hint        hint hint on    on  on   -",
	"recording beside parts": "on     off   on   off  off    off         off  off  off   off off  -",
}
var _verse := strummed([G, D, EM, C], BPM)
var _chorus := strummed([AM, F, C, G], BPM)
var _took := 0


func _initialize() -> void:
	Engine.max_fps = 0
	OS.low_processor_usage_mode = false
	if not own_folder(OS.get_environment("RUN")):
		print("App tests: stopped, this is not the test's own folder: ", OS.get_user_data_dir())
		quit(1)
		return
	_run()


func _run() -> void:
	await process_frame
	await _start()
	# Each group can run on its own, at the same time as the others: `./build.sh` starts one Godot for each.
	var groups := [
		[_live_guitar, _tuner, _metronome, _auto_metronome, _silent_metronome, _fretboard],
		[_faders, _states],
		[_first_part, _trim, _fine_cut, _delete_undo_retake, _layers],
		[_names, _next_part, _part_menu, _edit_cut_and_tempo],
		[_order, _songs, _import, _mics, _defaults, _about],
		[_playing_settings, _pedal, _restart],
		[_take_settings, _tempo_range],
		[_latency],
	]
	var parts := []
	var group := OS.get_environment("GROUP").split("/", false)
	if group.is_empty():
		for g in groups:
			parts.append_array(g)
	elif check(int(group[1]) == groups.size(), "build.sh runs %s groups, there are %d" % [group[1], groups.size()]):
		parts = groups[int(group[0]) - 1]
	var names := parts.map(func(part: Callable) -> String: return part.get_method().trim_prefix("_"))
	var only := Array(OS.get_environment("ONLY").split(",", false)).map(
		func(name: String) -> String: return name.strip_edges().trim_prefix("_"))
	for name in only:
		check(name in names, "ONLY: no part is called '%s', there are: %s" % [name, ", ".join(names)])
	for part in parts:
		if only.is_empty() or part.get_method().trim_prefix("_") in only:
			var since := Time.get_ticks_msec()
			await part.call()
			print("%5.1f s  %s" % [(Time.get_ticks_msec() - since) / 1000.0, part.get_method().trim_prefix("_")])
	if not group.is_empty():
		print_controls()
	elif only.is_empty():
		for id in never_pressed():
			check(false, "never pressed: " + id)
	print("%d controls" % how_many())
	print("App tests: ok" if _failures == 0 else "App tests: %d failed" % _failures)
	app.free()
	app = null
	quit(mini(_failures, 1))


# --- What the player does again and again -----------------------------------------------------------------

func _start() -> void:
	var first := not FileAccess.file_exists(Settings.SETTINGS_PATH)
	await open_app()
	check(app._intro.visible == first, "the intro at the first start: %s" % first)
	guitar.take_event.connect(func(kind: String, _s, _b, _t, _p, _c, _w, _st, _a) -> void:
		if kind == "took":
			_took += 1)
	check(guitar.is_running() and not app._info.visible, "the app starts: " + app._info.text)
	await frames(3)
	look()
	if first:
		await press(button(app._intro, "Set sound delay …"), "Intro: set sound delay", _shown(app._latency_dialog))
		check(not app._intro.visible, "the intro makes room for the sound delay")
		await _close_latency()
		await _again_first()
	check(not app._intro.visible, "the intro comes only at the first start")


## The intro once more, now ended with its button; kept in the settings file, it stays away.
func _again_first() -> void:
	check(FileAccess.file_exists(Settings.SETTINGS_PATH), "the intro was shown: kept")
	app._intro.open()
	await press(app._intro.get_ok_button(), "Intro: Get started", _shown(app._intro, false))


func _is(key: String, value: Variant) -> Callable:
	return func() -> bool: return app._loop.get(key) == value


func _shown(dialog: Window, yes := true) -> Callable:
	return func() -> bool: return dialog.visible == yes


func _settings_open() -> void:
	if not app._settings_menu.visible:
		await press(button(app, "⚙"), "⚙", _shown(app._settings_menu))
	if not app._settings_menu._advanced.visible:
		await press(app._settings_menu._fold, "Advanced", func() -> bool: return app._settings_menu._advanced.visible)


func _settings_close() -> void:
	if app._settings_menu.visible:
		await press(app._settings_menu.get_ok_button(), "Settings: Done", _shown(app._settings_menu, false))


func _switch(key: String, on: bool) -> void:
	await _settings_open()
	if app._settings[key] != on:
		var c: CheckButton = app._settings_menu._controls[key]
		await press(c, "switch " + key, func() -> bool: return app._settings[key] == on and c.button_pressed == on)


func _number(key: String, value: int) -> void:
	await _settings_open()
	await _step(app._settings_menu._controls[key], value)
	check(app._settings[key] == value, "%s: set to %d, is %s" % [key, value, app._settings[key]])


## ●, `input`, ■ Done; the slot of the new part, -1 when there is none.
func _record(input: PackedFloat32Array) -> int:
	await press(app._controls.record, "● Record", func() -> bool: return app._take == "listening")
	return await _until_done(input)


## ↻, `input`, ■ Done.
func _retake(input: PackedFloat32Array) -> void:
	await press(app._controls.retake, "↻ Retake", func() -> bool: return app._take == "listening")
	await _until_done(input)


func _until_done(input: PackedFloat32Array) -> int:
	check(app._controls.record.text == "■ Done", "● becomes ■ Done")
	await play(input)
	var before := _took
	await press(app._controls.record, "■ Done", func() -> bool: return _took > before and app._take == "", 0.0, 15.0)
	return app._loop.playing


## Whether the first part has been cut to `bars` since this call. "took" comes last and makes the buttons anew.
func _cut_to(bars: int) -> Callable:
	var before := _took
	return func() -> bool: return _took > before and app._bars(0) == bars and app._loop.playing == 0


## For parts that need some and may run first: what `_first_part` and `_next_part` leave behind.
func _have_parts(count: int) -> void:
	for slot in range(app._song.order.size(), count):
		await _record(times([_verse, _chorus][slot], 3.1))


func _no_parts() -> bool:
	return app._song.order.is_empty()


func _delete_all() -> void:
	await _settings_open()
	await press(button(app._settings_menu, "Delete all parts"), "Delete all parts", _shown(app._confirm))
	await press(app._confirm.get_cancel_button(), "Delete all: No", _shown(app._confirm, false))
	check(not _no_parts(), "No deletes nothing")
	await _settings_open()
	await press(button(app._settings_menu, "Delete all parts"), "Delete all parts", _shown(app._confirm))
	await press(app._confirm.get_ok_button(), "Delete all: yes",
		func() -> bool: return _no_parts() and app._bars(0) == 0 and app._loop.playing == -1)


func _stop() -> void:
	if app._sounds():
		await press(app._controls.play, "■ Stop", _is("playing", -1))


func _effects_open() -> void:
	if not app._effects.visible:
		await press(button(app, "Effects"), "Effects", _shown(app._effects))


func _effects_close() -> void:
	await press(app._effects.get_ok_button(), "Effects: Close", _shown(app._effects, false))


func _fader(knob: String, value: float) -> void:
	await slide(app._effects._faders[knob], knob, value)


## The dialog fits the screen and leaves nothing empty below the faders. Hall and echo go off without it, too.
func _effects_in_view() -> void:
	var window := Rect2(app._effects.position, app._effects.size)
	check(Rect2(Vector2.ZERO, SCREEN).encloses(window), "the effects fit the screen: %s" % window)
	var close: Button = app._effects.get_ok_button()
	var faders: Control = app._effects._faders["output_gain_db"].get_parent()
	var free := close.global_position.y - faders.get_global_rect().end.y
	check(free < 60.0, "nothing empty below the faders: %d" % free)
	await _effects_close()
	var on: CheckButton = app._effects.on_switch
	for want in [false, true]:
		await press(app._effects_switch, "Effects on/off", func() -> bool: return on.button_pressed == want)
		check(guitar.get_knob("effects") == float(want), "the engine follows: %s" % guitar.get_knob("effects"))
	await _effects_open()


# --- The guitar itself ------------------------------------------------------------------------------------

## The switch decides, except that nobody hears the guitar over a loudspeaker: it would howl.
## − or + until `value` is there; a long way by holding it.
func _step(stepper: Stepper, value: int) -> void:
	while stepper.value != value:
		var from := stepper.value
		var way := absi(value - from)
		var b: Button = stepper._plus if value > from else stepper._minus
		var hold_s := 0.0
		if way > 6:
			var small := mini(way, Stepper.SMALL_STEPS)
			var steps := small + (way - small) / Stepper.BIG_STEP
			hold_s = Stepper.HOLD_S + (steps - 3) * Stepper.REPEAT_S
		var done := func() -> bool: return stepper.value != from if way > 6 else stepper.value == from + signi(value - from)
		if not await press(b, stepper._label.text + b.text, done, hold_s):
			return


func _metronome_on(on: bool) -> void:
	await press(app._metronome_button, "Metronome", func() -> bool: return app._metronome.visible == on)


func _auto_on(on: bool) -> void:
	if app._metronome._by_ear != on:
		await press(app._metronome._auto_button, "Auto", func() -> bool: return app._metronome._by_ear == on)


func _tuner() -> void:
	await press(button(app, "Tuner"), "Tuner", _shown(app._tuner))
	await _tune_strings([[82.41, "E2", "In tune"], [107.0, "A2", "Too low"], [251.0, "B3", "Too high"]])
	var instruments: OptionButton = app._tuner._instrument
	for want in [
		["Ukulele", "ukulele", [[392.0, "G4", "In tune"], [196.0, "G3", "In tune"], [255.0, "C4", "Too low"], [440.0, "A4", "In tune"]]],
		["Bass", "bass", [[41.2, "E1", "In tune"], [53.5, "A1", "Too low"], [98.0, "G2", "In tune"]]],
		["5-string bass", "bass5", [[30.87, "B0", "In tune"]]],
		["Guitar", "guitar", [[329.63, "E4", "In tune"]]],
	]:
		await press(instruments, "Tuner: instrument", func() -> bool: return instruments.get_popup().visible)
		await _choose(instruments.get_popup(), want[0])
		check(app._settings.instrument == want[1] and app._fretboard._strings().size() == app._tuner._strings().size(),
			"%s: the fretboard goes along" % want[0])
		await _tune_strings(want[2])
	check(await until(func() -> bool: return app._tuner._string == "", 10.0), "in silence it waits for a string")
	await press(app._tuner.get_ok_button(), "Tuner: Close", _shown(app._tuner, false))


## Plays each of [Hz, string, advice] until the tuner says so.
func _tune_strings(strings: Array) -> void:
	for string in strings:
		var tone := PackedFloat32Array()
		for i in 4 * RATE:
			tone.append(0.2 * sin(TAU * string[0] * i / RATE) + 0.1 * sin(TAU * 2.0 * string[0] * i / RATE))
		guitar.player_play(tone)
		check(await until(func() -> bool:
			return app._tuner._string == string[1] and app._tuner._advice.text.begins_with(string[2])),
			"%s Hz: %s, %s" % [string[0], app._tuner._note.text, app._tuner._advice.text])


## Without parts: it clicks at its tempo, is silent while the microphone records it, and the part takes its tempo.
func _metronome() -> void:
	await fade_away()
	await _metronome_on(true)
	check(await until(func() -> bool: return app._metronome._auto == app._metronome.Auto.LISTENING), "it starts with Auto")
	await _auto_on(false)
	check(await until(_is("bpm", 120.0)), "it starts at the tempo of the settings: %s" % app._loop.bpm)
	var clicks := await hear(BAR)
	check(level(clicks) > LOUD, "it clicks without a part")
	var before: int = app._loop.strikes
	await hear(BAR + 0.5, clicks)
	await frames(3)
	check(app._loop.strikes == before, "the metronome picked up by the microphone gives no timing feedback")
	await _dots_wait_for_the_sound()
	await _in_time()
	await press(app._metronome._tap, "Tap", func() -> bool: return app._metronome._taps.size() == 1)
	var tempo: Stepper = app._metronome._tempo
	await press(tempo._plus, "hold +", func() -> bool: return tempo.value > 122, 1.0)
	await _step(tempo, 120)
	check(await until(_is("bpm", 120.0)), "− and + set the tempo: %s" % app._loop.bpm)
	var meter: OptionButton = app._metronome._meter
	for beats in [3, 4]:
		await press(meter, "Time signature", _shown(meter.get_popup()))
		await _choose(meter.get_popup(), "%d/4" % beats)
		check(await until(_is("beats_per_bar", beats)), "%d/4: %s" % [beats, app._loop.beats_per_bar])
		check(app._settings.beats_per_bar == beats and meter.text == "%d/4" % beats, "it is kept and shown: " + meter.text)
	await _plug(false)
	await press(app._controls.record, "● Record", func() -> bool: return app._take == "listening")
	await hear(0.5)
	check(level(await hear(BAR)) < QUIET, "over the speaker it is silent while recording")
	check(app._metronome._lane.verdict() == "Over the speaker the click is silent while recording",
		"and says why: " + app._metronome._lane.verdict())
	check(app._metronome._tap.disabled, "the tempo stays while recording")
	await _until_done(times(_verse, 2.1))
	check(absf(app._loop.bpm - 120.0) < 0.01, "the part has the metronome's tempo: %s" % app._loop.bpm)
	check(app._metronome._meter.disabled, "the time signature is that of the part")
	await _metronome_on(false)
	await _plug(null)
	await _delete_all()


## Auto: silent until it knows the tempo; the meter it guessed can be put right with a tap, also during the take.
func _auto_metronome() -> void:
	await fade_away()
	await _plug(true)
	await _metronome_on(true)
	var metronome: Control = app._metronome
	var auto: Button = metronome._auto_button
	var lane: Control = metronome._lane
	var listens := func() -> bool: return metronome._auto == metronome.Auto.LISTENING
	await _auto_on(true)
	check(await until(listens), "Auto listens")
	await _metronome_on(false)
	await _metronome_on(true)
	check(await until(listens), "opened again, too")
	await hear(0.5)
	check(level(await hear(BAR)) < QUIET, "Auto waits in silence")
	check(lane.visible and lane.verdict().begins_with("Auto: just play"), "it says what to do: " + lane.verdict())
	var place := auto.global_position
	await press(auto, "Auto again", func() -> bool: return metronome._auto == metronome.Auto.OFF)
	await frames(3)
	check(auto.global_position == place, "the buttons stay where they are: %s, were %s" % [auto.global_position, place])
	check(lane.verdict() == "To see your hits, measure the sound delay", "then what is missing: " + lane.verdict())
	check(await until(_is("metronome", true)), "the click is back")
	check(await until(_is("bpm", 120.0)), "at the tempo it had: %s" % app._loop.bpm)
	var verse := strummed([G, D, EM, C], 96.0)
	await _plug(false)
	await press(auto, "Auto", listens)
	guitar.player_play(times(verse, 2.05))
	check(await until(func() -> bool: return lane.verdict().begins_with("Sounds like"), 5.0), "a guess: " + lane.verdict())
	check(not app._loop.metronome and listens.call(), "it may still correct itself, in silence")
	check(await until(_is("metronome", true), 12.0), "then the click joins in")
	guitar.player_play(PackedFloat32Array([0.0]))
	await fade_away()
	check(level(await hear(BAR)) > LOUD, "to be heard over the loudspeaker, too")
	await _plug(true)
	await press(auto, "Auto", listens)
	await press(app._controls.record, "● Record", func() -> bool: return app._take == "listening")
	guitar.player_play(times(verse, 2.05))
	check(await until(_is("metronome", true), 12.0), "the click joins in during the take")
	check(await until(func() -> bool: return lane.verdict().begins_with("Heard 96 BPM")), "it says so: " + lane.verdict())
	check(metronome._tempo.value == 96, "the tempo shows it: %d" % metronome._tempo.value)
	check(await until(func() -> bool: return metronome._auto == metronome.Auto.OFF), "now it is sure")
	check(metronome._by_ear, "and the button stays on")
	check(app._settings.beats_per_bar == 4, "4/4: %s" % app._settings.beats_per_bar)
	var meter: OptionButton = metronome._meter
	for beats in [3, 4]:
		await press(meter, "Time signature", _shown(meter.get_popup()))
		await _choose(meter.get_popup(), "%d/4" % beats)
		check(await until(_is("beats_per_bar", beats)), "%d/4 during the take: %s" % [beats, app._loop.beats_per_bar])
		check(not metronome._by_ear, "set by hand, Auto is off")
		metronome._heard = "Heard"
	await until(func() -> bool: return guitar.player_done(), 30.0)
	await press(app._controls.record, "■ Done", func() -> bool: return app._take == "")
	check(await until(func() -> bool: return app._loop.slot_bars[0] == 4), "the part has 4 bars: %s" % app._loop.slot_bars)
	check(absf(app._loop.bpm - 96.0) < 0.5, "and the tempo heard: %s" % app._loop.bpm)
	await _auto_beside_a_part(verse)
	metronome._heard = "Heard"
	metronome._heard_s = metronome.HEARD_S
	await _metronome_on(false)
	await frames(2)
	check(metronome._heard == "", "closed, it forgets what it heard")
	await _plug(null)
	await _delete_all()
	app._put("bpm", 120.0)


## The switch is only for the sound: Auto and the strikes go on. Opened during a take, nothing starts.
func _silent_metronome() -> void:
	await fade_away()
	await _plug(true)
	var metronome: Control = app._metronome
	var lane: Control = metronome._lane
	var sound := func(on: bool) -> void:
		await press(app._click_switch, "Click on/off", func() -> bool: return app._settings.click == on)
	await sound.call(false)
	check(not metronome.visible, "the switch opens nothing")
	await _metronome_on(true)
	await _auto_on(true)
	check(lane.verdict().begins_with("Auto: just play, it finds"), "no click is promised: " + lane.verdict())
	check(not app._route in app._latency, "the delay is not measured")
	guitar.player_play(times(strummed([G, D, EM, C], 96.0), 3.0))
	check(await until(_is("metronome", true), 12.0), "Auto finds the tempo in silence")
	check(metronome._tempo.value == 96, "the tempo shows it: %d" % metronome._tempo.value)
	var before: int = app._loop.strikes
	check(await until(func() -> bool: return app._loop.strikes >= before + 6 and not lane._marks.is_empty(), 10.0),
		"the strikes are shown")
	check(absf(app._loop.strike_ms) < 60.0, "near the beat Auto found: %.0f ms" % app._loop.strike_ms)
	guitar.player_play(PackedFloat32Array([0.0]))
	await fade_away()
	check(level(await hear(BAR)) < QUIET and app._loop.metronome, "it runs without a sound")
	await sound.call(true)
	var usual := await hear(2 * BAR)
	check(level(usual) > LOUD, "the switch brings the click back")
	await _settings_open()
	await slide(app._settings_menu._controls.click_volume, "click volume", 3.0)
	await _switch("click_accent", false)
	await _settings_close()
	var loud := await hear(2 * BAR)
	check(level(loud) > 2.0 * level(usual), "the click is louder: %.4f, before %.4f" % [level(loud), level(usual)])
	check(strength(loud, 1600.0) < strength(usual, 1600.0), "no beat stands out: %.5f, before %.5f" % [
		strength(loud, 1600.0), strength(usual, 1600.0)])
	await _settings_open()
	await slide(app._settings_menu._controls.click_volume, "click volume", 1.0)
	await _switch("click_accent", true)
	await _settings_close()
	await press(button(app, "Tuner"), "Tuner", _shown(app._tuner))
	check(await until(_is("metronome", false)), "quiet for the tuner")
	await press(app._tuner.get_ok_button(), "Tuner: Close", _shown(app._tuner, false))
	check(await until(_is("metronome", true)) and not metronome._joined, "then a click that joined nobody")
	await sound.call(false)
	check(await until(func() -> bool: return metronome._auto == metronome.Auto.LISTENING), "without a sound, Auto joins in anew")
	await sound.call(true)
	await _metronome_on(false)
	check(await until(_is("metronome", false)), "closed, it is off")
	check(level(await hear(BAR)) < QUIET, "and silent")

	var bpm: float = app._settings.bpm
	await press(app._controls.record, "● Record", func() -> bool: return app._take == "listening")
	await _metronome_on(true)
	guitar.player_play(times(_verse, 3.1))
	await until(func() -> bool: return guitar.player_done(), 40.0)
	check(not app._loop.metronome and metronome._auto == metronome.Auto.OFF, "opened during a take, it does not start")
	check(app._settings.bpm == bpm and lane.verdict() == "Only shown until the recording ends", "nor set a tempo: " + lane.verdict())
	await press(app._controls.record, "■ Done", func() -> bool: return app._take == "", 0.0, 15.0)
	check(await until(func() -> bool: return app._bars(0) == 4), "the part is as without it: %d bars" % app._bars(0))
	check(await until(_is("metronome", true)), "after the take it starts by itself")
	await _parts_are_no_strikes(lane)
	check(metronome._locked.visible and not metronome._take_along.visible, "while the part plays it says why the tempo stays")
	await _metronome_on(false)
	await _plug(null)
	await _delete_all()
	app._put("bpm", 120.0)


## A part plays. Over the speaker the microphone hears it too, and still only what the player strikes is shown.
func _parts_are_no_strikes(lane: Control) -> void:
	for headphones in [false, null, true]:
		await _plug(headphones)
		app._latency[app._route] = 200.0
		app._use_latency()
		guitar.player_echo(0.0 if headphones == true else 0.4, 200.0)
		await fade_away()
		await create_timer(2.0).timeout
		var before: int = app._loop.strikes
		await create_timer(5.0).timeout
		check(app._loop.running and app._loop.strikes - before <= 1,
			"headphones %s: the part alone: %d strikes" % [headphones, app._loop.strikes - before])
		var beats := {}
		before = app._loop.strikes
		guitar.player_play(_verse)
		await until(func() -> bool:
			beats[app._loop.heard_beat] = true
			return guitar.player_done(), 40.0)
		check(beats.size() == 4, "the beats run beside the part: %s" % [beats.keys()])
		check(app._loop.strikes - before > 8, "headphones %s: %d strikes" % [headphones, app._loop.strikes - before])
		check(lane.visible and lane.says == "" and not lane._marks.is_empty(), "they are shown: " + lane.verdict())
	guitar.player_echo(0.0, 0.0)
	app._latency.erase(app._route)
	app._use_latency()


## What of the metronome can be pressed, by what goes on: a button that is greyed out needs a reason to be here.
func _can_press(when: String, tempo: bool, tap: bool, auto: bool) -> void:
	var m: Control = app._metronome
	var can := [not m._tempo._plus.disabled, not m._tap.disabled, not m._auto_button.disabled]
	check(can == [tempo, tap, auto], "%s: +, Tap and Auto can be pressed: %s" % [when, can])


## The part has 96 BPM and plays. Stopped, Auto finds another tempo for the metronome alone.
func _auto_beside_a_part(verse: PackedFloat32Array) -> void:
	var m: Control = app._metronome
	var recorded: float = app._loop.bpm
	await frames(3)
	_can_press("a part plays", false, false, false)
	await _stop()
	await frames(3)
	_can_press("a part is there", true, true, true)
	await fade_away()
	await press(m._auto_button, "Auto beside a part", func() -> bool: return m._auto == m.Auto.LISTENING)
	guitar.player_play(times(strummed([G, D, EM, C], 120.0), 3.0))
	check(await until(func() -> bool: return m._found and app._loop.metronome, 12.0), "it finds the tempo beside a part")
	await frames(3)
	check(absf(app._loop.click_bpm - 120.0) < 1.5 and m._tempo.value == roundi(app._loop.click_bpm),
		"the click has the tempo played: %s, shown %d" % [app._loop.click_bpm, m._tempo.value])
	check(app._loop.bpm == recorded and absf(app._settings.bpm - 96.0) < 1.0, "the part and the settings keep theirs: %s, %s" % [
		app._loop.bpm, app._settings.bpm])
	guitar.player_play(PackedFloat32Array([0.0]))
	await press(m._auto_button, "Auto again beside a part", func() -> bool: return m._auto == m.Auto.LISTENING)
	await press(m._auto_button, "Auto off beside a part", func() -> bool: return m._auto == m.Auto.OFF)
	await press(app._controls.play, "▶ Play", _is("running", true))
	await frames(3)
	check(app._loop.click_bpm == recorded, "a part that plays has the click back: %s" % app._loop.click_bpm)
	_can_press("it plays again", false, false, false)


## The dots show the beat heard, not the one the engine is at: by the delay measured, else by the one reported.
func _dots_wait_for_the_sound() -> void:
	var behind := func(ms: float) -> bool:
		var engine: float = app._loop.beat + app._loop.beat_phase
		var heard: float = app._loop.heard_beat + app._loop.heard_phase
		var off: float = fposmod(engine - heard, 4.0) * 60_000.0 / app._loop.click_bpm - ms
		return absf(off) < 10.0
	guitar.player_latency(250)
	check(await until(func() -> bool: return behind.call(250.0)), "not measured: the dots are 250 ms late, as reported")
	app._latency[app._route] = 600.0
	check(await until(func() -> bool: return behind.call(600.0)), "measured: the dots are 600 ms late, over a beat")
	app._latency.erase(app._route)
	guitar.player_latency(0)
	check(await until(func() -> bool: return guitar.output_latency() == 0.0 and behind.call(0.0)), "no delay: no shift")


## Strikes a little slower than the click are marked in all the colours; steady ones beside the beat are in time.
func _in_time() -> void:
	check(await until(func() -> bool: return app._measure_button.visible), "it asks to measure over the speaker too")
	var strikes := _strikes(0.51, 55)
	var lane: Control = app._metronome._lane
	for known in [false, true]:
		if known:
			app._latency[app._route] = 0.0
			await frames(2)
		var before: int = app._loop.strikes
		var seen := {}
		var said := {}
		guitar.player_play(strikes)
		await until(func() -> bool:
			for mark in lane._marks:
				seen[mark[1]] = mark[0]
			said[lane.verdict().get_slice(":", 0)] = true
			return app._loop.strikes >= before + (45 if known else 10), 20.0)
		check(app._loop.strikes > before, "it hears the strikes")
		check(seen.has(TimingLane.FAR) == known, "delay known: %s, colours: %s" % [known, seen])
		check(said.has("To see your hits, measure the sound delay") == (not known), "it says what is missing: %s" % [said.keys()])
		check(not known or said.has("Slowing down against the click"), "slower than the click: %s" % [said.keys()])
		guitar.player_play(PackedFloat32Array([0.0]))
	await _laid_back()
	await _metronome_on(false)
	check(lane.verdict() == TimingLane.WAITING and lane._marks.is_empty(), "hidden, it forgets the strikes")
	await _metronome_on(true)
	app._latency.erase(app._route)


func _strikes(every: float, count: int) -> PackedFloat32Array:
	var sound := PackedFloat32Array()
	sound.resize(int(count * every * RATE) + RATE)
	for k in count:
		for i in 1000:
			sound[int(k * every * RATE) + i] = 0.4 * exp(-i / 200.0) * sin(TAU * 3000.0 * i / RATE)
	return sound


## A strike 30 ms after each beat.
func _laid_back() -> void:
	var before: int = app._loop.strikes
	guitar.player_play(_strikes(0.5, 39))
	await until(func() -> bool: return app._loop.strikes >= before + 3)
	var late: float = app._loop.strike_ms + (250.0 if app._loop.strike_offbeat else 0.0)
	guitar.set_knob("latency_ms", fposmod(late - 30.0, 500.0))
	before = app._loop.strikes
	await until(func() -> bool: return app._loop.strikes >= before + 25, 10.0)
	var lane: Control = app._metronome._lane
	var said: String = lane.verdict()
	check(said.begins_with("Steady, laid back") and absi(said.to_int() - 30) < 5, "30 ms late: " + said)
	check(lane._marks.back()[1] == TimingLane.IN_TIME, "always as late is in time")
	guitar.player_play(PackedFloat32Array([0.0]))
	guitar.set_knob("latency_ms", 0.0)


func _live_guitar() -> void:
	for on in [false, true, false]:
		await _switch("monitor", on)
		for headphones in [true, false, null]:
			var state := JSON.stringify({"kind": "headphones", "connected": headphones})
			check(guitar.publish("fx.control", state), "headphones: " + state)
			await fade_away()
			var sound := level(await hear(2.0, _verse.slice(0, 2 * RATE)))
			var want: bool = on and headphones != false
			check(sound > LOUD if want else sound < QUIET,
				"switch %s, headphones %s: level %.5f" % [on, headphones, sound])
	await _settings_close()


## One click into the microphone, and what comes back.
func _echoes() -> PackedFloat32Array:
	await fade_away()
	var noise := RandomNumberGenerator.new()
	noise.seed = 5
	var click := PackedFloat32Array()
	for i in 240:
		click.append(noise.randf_range(-0.5, 0.5) * (1.0 - i / 240.0))
	return await hear(4.0, click)


func _faders() -> void:
	await _switch("monitor", true)
	await _settings_close()
	await _effects_open()
	await _fader("reverb_mix", 0.0)
	await _fader("echo_mix", 0.0)
	var dry := await _echoes()
	check(level(dry, 0.05) < QUIET, "without hall and echo nothing follows: %.5f" % level(dry, 0.05))

	await _effects_in_view()

	await _fader("output_gain_db", -13.0)
	check(level(await _echoes(), 0.0, 0.05) < QUIET, "Volume at the bottom: silent")
	await _fader("output_gain_db", -12.0)
	var soft := await _echoes()
	await _fader("output_gain_db", 0.0)
	var strong := await _echoes()
	var gain := linear_to_db(level(strong, 0.0, 0.05) / level(soft, 0.0, 0.05))
	check(absf(gain - 12.0) < 1.5, "Volume from -12 to 0 dB: %.1f dB louder" % gain)

	await _fader("output_gain_db", 12.0)
	var boosted := await _echoes()
	check(level(boosted, 0.0, 0.05) > 1.5 * level(strong, 0.0, 0.05), "Volume above 0 dB: louder still")
	await _fader("output_gain_db", 0.0)
	for knob in ["low_db", "high_db"]:
		await _fader(knob, -12.0)
		var less := _brightness(await _echoes())
		await _fader(knob, 12.0)
		var more := _brightness(await _echoes())
		check(more > 1.1 * less if knob == "high_db" else less > 1.02 * more,
			"%s tilts the sound: %.3f, %.3f" % [knob, less, more])
		await _fader(knob, 0.0)

	await _fader("reverb_mix", 0.6)
	var hall := await _echoes()
	check(level(hall, 0.1, 1.0) > 20.0 * level(dry, 0.1, 1.0) + 1e-5, "Hall Mix: a tail")
	var effects_on: CheckButton = app._effects.on_switch
	await press(effects_on, "Effects off", func() -> bool: return not effects_on.button_pressed and effects_on.text == "Off")
	var off := await _echoes()
	check(level(off, 0.05) < QUIET, "effects off: no hall, %.5f" % level(off, 0.05))
	check(level(off, 0.0, 0.05) > LOUD, "effects off: the guitar itself stays")
	await press(effects_on, "Effects on", func() -> bool: return effects_on.button_pressed and effects_on.text == "On")
	for knob in ["room", "wood", "tone"]:
		await _fader(knob, 0.0)
		var low := await _echoes()
		await _fader(knob, 1.0)
		var high := await _echoes()
		var alike := likeness(low.slice(2400, RATE), high.slice(2400, RATE))
		check(alike < 0.9, "%s changes the hall: likeness %.2f" % [knob, alike])
		if knob == "tone":
			var dull := _brightness(low.slice(RATE / 4, RATE))
			var bright := _brightness(high.slice(RATE / 4, RATE))
			check(bright > 2.0 * dull, "Tone up is brighter: %.3f, %.3f" % [dull, bright])
	await _fader("decay_s", 0.5)
	var short := await _echoes()
	await _fader("decay_s", 6.0)
	var long := await _echoes()
	check(level(long, 1.5, 3.0) > 5.0 * level(short, 1.5, 3.0) + 1e-6, "Length: a longer tail")

	await _fader("reverb_mix", 0.0)
	await _fader("echo_mix", 0.8)
	# The echoes go from side to side: the left one hears the first, the third, ...
	await _fader("echo_feedback", 0.0)
	for ms in [250.0, 900.0]:
		await _fader("echo_ms", ms)
		var one := await _echoes()
		var at := (loudest(one, 0.1) - loudest(one, 0.0, 0.05)) / float(RATE) * 1000.0
		check(absf(at - app._effects._faders.echo_ms.value) < 15.0, "Echo Time %d: it comes after %d ms" % [ms, at])
		check(level(one, ms / 1000.0 + 0.1) < QUIET, "Repeat 0: only one echo")
	await _fader("echo_ms", 250.0)
	await _fader("echo_feedback", 0.7)
	var many := await _echoes()
	check(level(many, 0.7, 0.8) > LOUD, "Repeat: a third echo, %.5f" % level(many, 0.7, 0.8))
	await _fader("echo_mix", 0.0)
	await _effects_close()
	await _switch("monitor", false)
	await _settings_close()
	await fade_away()


## How much of it is high.
func _brightness(sound: PackedFloat32Array) -> float:
	var steps := PackedFloat32Array()
	for i in range(1, sound.size()):
		steps.append(sound[i] - sound[i - 1])
	return level(steps) / (level(sound) + 1e-9)


## The key of what was played, in the circle of fifths and on the fretboard, which a tap on the circle opens.
func _fretboard() -> void:
	var neck: Control = app._fretboard
	var open := func() -> bool: return neck.visible
	await press(app._fretboard_button, "Fretboard", open)
	check(neck._key == -1 and neck._major.disabled, "no key without a part")
	await _pick_key("D♭ / B♭m")
	check(neck._major.text == "D♭ major" and not neck._is_minor, "a key chosen by hand: " + neck._major.text)
	await press(neck._minor, "minor", func() -> bool: return neck._is_minor)
	await press(neck._major, "major", func() -> bool: return not neck._is_minor)
	check(app._settings.instrument == "guitar" and neck._strings().size() == 6, "it starts with the guitar")
	var instruments: PopupMenu = neck._instrument.get_popup()
	for want in [["Bass", "bass", 4], ["5-string bass", "bass5", 5], ["Ukulele", "ukulele", 4], ["Guitar", "guitar", 6]]:
		await press(neck._instrument, "Instrument", func() -> bool: return instruments.visible)
		await _choose(instruments, want[0])
		check(app._settings.instrument == want[1] and neck._strings().size() == want[2], "%s: %s" % [want[0], neck._strings()])
	check(neck._keys.selected == 0 and app._dial.key_of(app._loop) == 7, "it stays on auto, and the circle shows it")
	await _pick_key("Key: auto")
	check(neck._key == -1, "auto again: no key without a part")
	await _pick_key("D♭ / B♭m")
	await press(app._fretboard_button, "Fretboard", func() -> bool: return not neck.visible)

	await _record(times(strummed([G, D, G, C], BPM), 3.1))
	check(await until(func() -> bool: return app._dial.key_of(app._loop) == 1, 10.0), "G D G C is in G: %s" % app._loop.key)
	await _tap_wheel()
	check(neck.visible and neck._key == 1 and not neck._is_minor, "a tap on the circle shows G major: %s" % neck._key)
	check(app._dial._wheel.is_finite() and not app._dial.pedal.get_global_rect().intersects(neck.get_global_rect()),
		"the circle and the pedal stay in view")
	await _pick_key("D / Bm")
	check(neck._key == 2 and neck._keys.selected == 0, "the key heard is corrected: %s" % neck._key)
	await press(neck._minor, "minor", func() -> bool: return neck._is_minor)
	check(app._loop.key_minor == 1.0, "the circle shows the minor one, too")
	await _tap_wheel()
	check(not neck.visible, "another tap closes it")
	await _stop()
	await _delete_all()
	check(await until(func() -> bool: return app._dial.key_of(app._loop) == -1), "the next song has a key of its own")
	await _record(times(strummed([G, D, G, C], BPM), 3.1))
	check(await until(func() -> bool: return app._dial.key_of(app._loop) == 1, 10.0), "heard anew: %s" % app._loop.key)
	await _stop()
	await _delete_all()


func _pick_key(text: String) -> void:
	var menu: PopupMenu = app._fretboard._keys.get_popup()
	await press(app._fretboard._keys, "Key", func() -> bool: return menu.visible)
	await _choose(menu, text)


func _tap_wheel() -> void:
	await frames(3)
	var wheel: Vector2 = app._dial._wheel
	if check(wheel.is_finite(), "the circle of fifths is there"):
		await _touch(app._dial, wheel / app._dial.size, 0.0)
	await frames(3)


# --- Parts ------------------------------------------------------------------------------------------------

func _first_part() -> void:
	check(app._controls.play.disabled, "▶ Play song is off without a part")
	var slot := await _record(times(_verse, 3.1))
	check(slot == 0 and app._bars(0) == 4, "4 bars played 3 times are a loop of 4: %d" % app._bars(0))
	check(app._parts._part_buttons[0].visible, "the part has a button")
	await fade_away()
	var both := await hear(8 * BAR)
	var one := both.slice(0, both.size() / 2)
	var two := both.slice(both.size() / 2)
	check(level(one) > LOUD, "the loop plays: %.5f" % level(one))
	check(likeness(one, two) > 0.95, "it plays in a circle: %.2f" % likeness(one, two))
	await _stop()
	await fade_away()
	var after := level(await hear(1.0))
	check(after < QUIET, "■ Stop is silent: %.5f" % after)
	await press(app._controls.play, "▶ Play song", _is("playing", 0))
	await fade_away()
	check(level(await hear(2.0)) > LOUD, "▶ Play song sounds")
	check(not app._msg.text.contains("Stopped"), "while the song plays: " + app._msg.text)


## Ended between two bar lines, a take can be the shorter or the longer length.
func _trim() -> void:
	await _retake(times(_verse, 0.875))
	var suggested_bars: int = app._bars(0)
	var other: Button
	for b in app._choices.get_children():
		if b.text.ends_with(" bars") and int(b.text) != suggested_bars:
			other = b
	if check(other != null, "another length is offered than %d" % suggested_bars):
		var bars := int(other.text)
		await press(other, "other length", _cut_to(bars))
		var marked: Array = app._choices.get_children().filter(func(c: Control) -> bool: return c.text.begins_with("✓"))
		if check(marked.size() == 1 and int(marked[0].text) == bars, "the length it has now is marked"):
			var before := _took
			await press(marked[0], "the length it has", func() -> bool: return _took > before and app._loop.playing == 0)
			check(app._bars(0) == bars and not "Cutting" in app._msg.text, "it stays as it is: " + app._msg.text)
	check(button(app._choices, "Trim…") == null, "trimming is in Edit only")
	for how in ["cancel", "apply", "suggested"]:
		await _open_part(0)
		await press(button(app._part_menu, "Trim bars …"), "Trim …", func() -> bool: return _trim_dialog() != null)
		var dialog := _trim_dialog()
		if dialog == null:
			return
		var before: int = app._bars(0)
		var suggested := dialog.find_children("*", "Button", true, false).filter(
			func(b: Button) -> bool: return b.text.begins_with("Use suggested"))
		var steps := dialog.find_children("*", "HBoxContainer", true, false).filter(
			func(row: Node) -> bool: return row.get_script() == Stepper)
		match how:
			"cancel":
				await press(dialog.get_cancel_button(), "Trim: Cancel", func() -> bool: return _trim_dialog() == null)
				check(app._bars(0) == before, "Cancel trims nothing")
			"apply":
				await _step(steps[0], 2)
				await _step(steps[1], 3)
				await press(dialog.get_ok_button(), "Trim: Apply", _cut_to(2))
			"suggested":
				await press(suggested[0], "Trim: suggested", _cut_to(suggested_bars))
				await until(func() -> bool: return _trim_dialog() == null)
	await _retake(times(_verse, 3.1))


func _trim_dialog(of := "trim_dialog") -> ConfirmationDialog:
	for child in app.get_children():
		if child.get_script() == load("res://%s.gd" % of) and not child.is_queued_for_deletion():
			return child
	return null


func _open_fine_cut(slot := 0) -> ConfirmationDialog:
	await _open_part(slot)
	await press(button(app._part_menu, "Fine cut …"), "Fine cut …", func() -> bool: return _trim_dialog("fine_cut") != null)
	return _trim_dialog("fine_cut")


## Start and end by finger and by button; what the picture says is what plays then.
func _fine_cut() -> void:
	var cut := await _open_fine_cut()
	var length: int = cut._end - cut._start
	check(await until(func() -> bool: return cut._strikes.size() > 40), "it finds the strikes: %d" % cut._strikes.size())
	await press(cut._end_button, "End", func() -> bool: return cut._at_end)
	await press(button(cut, "− 10 ms"), "− 10 ms", func() -> bool: return cut._end - cut._start == length - 480)
	await press(cut._start_button, "Start", func() -> bool: return not cut._at_end)
	await press(button(cut, "+ 10 ms"), "+ 10 ms", func() -> bool: return cut._end - cut._start == length - 960)
	var place := func(at: int) -> Vector2: return Vector2(float(at) / cut._frames, 0.5)
	var beat := RATE / 2
	await _touch(cut._take, place.call(cut._start + 4 * beat + 3000), 0.0)
	check(cut._start in cut._strikes, "the finger snaps to a strike")
	await _touch(cut._take, place.call(cut._end - 4 * beat + 3000), 0.0)
	check(cut._at_end and cut._end in cut._strikes, "the end is taken when it is nearer")
	check(absi(cut._end - cut._start - 8 * beat) < 480, "2 of 4 bars: %d" % (cut._end - cut._start))
	await press(cut._snap, "Snap to strikes", func() -> bool: return not cut._snap.button_pressed)
	var before: int = cut._end
	await _drag(cut._close, Vector2(0.5, 0.5), Vector2(0.4, 0.5))
	check(absi(cut._end - before - int(0.06 * RATE)) < 500, "the sound pulled left by 60 ms: %d" % (cut._end - before))
	await hear(1.0)
	await press(button(cut, "▶ Play seam"), "▶ Play seam", _is("playing", -1))
	check(level(await hear(1.5)) > LOUD, "the seam is heard")
	var want := [cut._start, cut._end]
	await press(cut.get_ok_button(), "Fine cut: Apply", _cut_to(2))
	var now: Dictionary = guitar.fine_cut(0)
	check(now.start == want[0] and absi(now.end - want[1]) <= 4, "cut as chosen: %s, not %s" % [now, want])
	check(absf(app._loop.bpm - 60.0 * RATE * 8 / (want[1] - want[0])) < 0.01, "the tempo follows: %s" % app._loop.bpm)

	var one_bar := _cut_to(1)
	guitar.trim_take(0, guitar.trim_range(0).x, guitar.trim_range(0).x + 1)
	check(await until(one_bar), "one bar is left")
	cut = await _open_fine_cut()
	await press(cut.get_cancel_button(), "Fine cut: Cancel", func() -> bool: return _trim_dialog("fine_cut") == null)
	check(app._bars(0) == 1, "Cancel cuts nothing")
	await _retake(times(_verse, 3.1))


## Over `c`, both places as parts of its size.
func _drag(c: Control, from: Vector2, to: Vector2) -> void:
	var last := _place(c, from)
	for step in 12:
		var event: InputEventMouse
		if step == 0 or step == 11:
			event = InputEventMouseButton.new()
			event.button_index = MOUSE_BUTTON_LEFT
			event.pressed = step == 0
		else:
			event = InputEventMouseMotion.new()
			event.relative = _place(c, from.lerp(to, step / 10.0)) - last
		last = _place(c, from.lerp(to, mini(step, 10) / 10.0))
		event.button_mask = 0 if step == 11 else MOUSE_BUTTON_MASK_LEFT
		event.position = last
		event.global_position = last
		root.push_input(event, true)
		await process_frame


func _delete_undo_retake() -> void:
	await press(app._controls.delete_part, "✕ Delete", func() -> bool: return _no_parts() and app._bars(0) == 0)
	await fade_away()
	check(level(await hear(1.0)) < QUIET, "a deleted part is silent")
	await press(app._controls.undo, "↶ Undo", func() -> bool: return app._song.order == [0] and app._bars(0) == 4)
	await _stop()
	for missing in [[app._controls.retake, "Retake records"], [app._controls.delete_part, "Delete removes"]]:
		await press(missing[0], missing[1], func() -> bool: return app._msg.text.begins_with(missing[1]))
	check(app._song.order == [0] and app._take == "", "without a playing part they only say what is missing")
	await press(app._controls.play, "▶ Play song", _is("playing", 0))
	await fade_away()
	check(_chorusness(await hear(4 * BAR)) < 1.0, "Undo brings the sound back")
	await _retake(times(_chorus, 3.1))
	check(app._song.order == [0], "a retake is the same part: %s" % [app._song.order])
	await fade_away()
	check(_chorusness(await hear(4 * BAR)) > 1.5, "the retake sounds new")
	await press(app._controls.redo, "↷ with nothing to redo", func() -> bool: return app._msg.text == "There is nothing to redo.")
	await press(app._controls.undo, "↶ Undo", func() -> bool: return app._msg.text.contains("is back"))
	await _stop()
	await press(app._controls.play, "▶ Play song", _is("playing", 0))
	await fade_away()
	check(_chorusness(await hear(4 * BAR)) < 1.0, "Undo brings back what was there before the retake")


## The whole table `STATES`, each state reached the way a player gets there.
func _states() -> void:
	await _have_parts(1)
	await _delete_all()
	await _metronome_on(true)
	await _auto_on(true)
	await _in_state("no part")
	await press(app._controls.record, "● Record", func() -> bool: return app._take == "listening")
	await _in_state("recording the first")
	await _until_done(times(_verse, 3.1))
	await _in_state("a part plays")
	app._hinted_route = app._route
	await press(app._controls.layer, "+ Layer", func() -> bool: return app._is_layering())
	await _in_state("a layer is recorded")
	await _stop()
	await until(func() -> bool: return not app._sounds() and not app._loop.running)
	await _in_state("stopped")
	await press(app._controls.play, "▶ Play song", _is("playing", 0))
	await press(app._controls.record, "● Record", func() -> bool: return app._take == "listening")
	await _in_state("recording beside parts")
	await _open_part(0)
	await press(button(app._part_menu, "↻ Retake"), "↻ Retake while recording",
		func() -> bool: return app._msg.text == "Finish the recording first.")
	await _until_done(times(_chorus, 3.1))
	await _metronome_on(false)
	await _delete_all()


func _in_state(state: String) -> void:
	await frames(3)
	var expected: PackedStringArray = STATES[state].split(" ", false)
	for name in STATES[""].split(" ", false):
		var m: Control = app._metronome
		var c: Button = {"tempo": m._tempo._plus, "tap": m._tap, "auto": m._auto_button, "meter": m._meter}.get(name,
			app._controls.get(name))
		var can := "-" if not c.is_visible_in_tree() else "off" if c.disabled else "hint" if c.modulate.a < 1.0 else "on"
		check(can == expected[0], "%s, %s: %s, the table says %s" % [state, name, can, expected[0]])
		expected.remove_at(0)


## Above 1 it is the chorus, below 1 the verse: only the chorus has a low F, only the verse an E minor.
## Both tones go evenly into the 8 s of the loop, so it doesn't matter where in it the sound begins.
func _chorusness(sound: PackedFloat32Array) -> float:
	return strength(sound, 87.25) / strength(sound, 123.5)


func _has_layers(n: int) -> Callable:
	return func() -> bool: return app._layers(0) == n and not app._is_layering()


func _whistle() -> float:
	await fade_away()
	return strength(await hear(4 * BAR), 1760.0)


## A whistle over the verse is a layer: it comes with the loop, and off and on again by itself.
func _layers() -> void:
	# The reverb wavers, and with it the level of a steady tone.
	for knob in ["reverb_mix", "echo_mix"]:
		guitar.set_knob(knob, 0.0)
	var before := await _whistle()
	var tone := PackedFloat32Array()
	for i in int(4 * BAR * RATE):
		tone.append(0.1 * sin(TAU * 1760.0 * i / RATE))
	var layering := func() -> bool: return app._is_layering()
	await press(app._controls.layer, "+ Layer", layering)
	check(app._controls.record.disabled and app._controls.undo.disabled, "first the layer is ended")
	await play(tone)
	await press(app._controls.layer, "■ Done", _has_layers(1))
	var with := await _whistle()
	check(with > 20.0 * before, "the layer is heard: %.6f, before %.6f" % [with, before])
	check(_chorusness(await hear(4 * BAR)) < 1.0, "with the loop below")
	await press(app._controls.undo, "↶ Undo", _has_layers(0))
	var off := await _whistle()
	check(off < 0.1 * with, "Undo takes it off: %.6f" % off)
	await press(app._controls.redo, "↷", _has_layers(1))
	var again := await _whistle()
	check(absf(again / with - 1.0) < 0.02, "Redo puts it back: %.6f, %.6f" % [again, with])
	await _mute_solo_export(with)
	await press(app._controls.undo, "↶ Undo", _has_layers(0))
	await _plug(false)
	await press(app._controls.layer, "+ Layer over the speaker", func() -> bool: return app._msg.text.contains("headphones"))
	check(not app._is_layering(), "no layer over the speaker")
	await _plug(true)
	await until(func() -> bool: return guitar.headphones())
	await press(app._controls.layer, "+ Layer, not measured", _shown(app._latency_dialog))
	await _close_latency()
	await press(app._controls.layer, "+ Layer, not measured again", layering)
	await _stop()
	check(await until(_has_layers(1)), "Stop ends the layer")
	await _plug(null)
	await press(app._controls.play, "▶ Play song", _is("playing", 0))
	app._hinted_route = ""
	await press(app._controls.layer, "+ Layer, perhaps headphones, not measured", layering)
	check(app._msg.text.contains("may come late"), "it starts, with a hint: " + app._msg.text)
	await _stop()
	check(await until(_has_layers(2)), "a second layer")
	await press(app._controls.play, "▶ Play song", _is("playing", 0))
	await press(app._controls.undo, "↶ Undo", _has_layers(1))
	await press(app._controls.undo, "↶ Undo again", _has_layers(0))
	for knob in ["reverb_mix", "echo_mix"]:
		guitar.set_knob(knob, app._effects._faders[knob].value)


## The window with the layers of the part: a layer silenced, heard alone, and written as files of their own.
func _mute_solo_export(with: float) -> void:
	await _open_part(0)
	var open := button(app._part_menu, "Layers: mute, solo, export …")
	await press(open, "Part: Layers", _shown(app._layers_dialog))
	var rows: Node = app._layers_dialog._rows
	var switch := func(track: int, which: int) -> Button: return rows.get_child(track).get_child(2 + which)
	await press(switch.call(1, 0), "Mute", func() -> bool: return app._loop.slot_muted[0] == 2)
	var muted := await _whistle()
	check(muted < 0.1 * with, "the layer is muted: %.6f of %.6f" % [muted, with])
	await press(switch.call(1, 0), "Mute off", func() -> bool: return app._loop.slot_muted[0] == 0)
	await press(switch.call(0, 1), "Solo", func() -> bool: return app._loop.slot_solo[0] == 1)
	check(await _whistle() < 0.1 * with, "the loop alone")
	await press(app._layers_dialog.get_ok_button(), "Layers: Close", func() -> bool: return app._loop.slot_solo[0] == 0)
	check(await _whistle() > 0.8 * with, "closed, all is heard again")
	var path := OS.get_user_data_dir().path_join("layers.zip")
	# An interrupted export left a track of another song behind.
	DirAccess.make_dir_absolute(Exporter._layer_folder())
	FileAccess.open(Exporter._layer_folder().path_join("Layer 2.wav"), FileAccess.WRITE).close()
	app._exporter.path = path
	await _open_part(0)
	await press(open, "Part: Layers", _shown(app._layers_dialog))
	await press(button(app._layers_dialog, "Export layers …"), "Layers: Export",
		func() -> bool: return app._msg.text == "Exported: layers.zip", 0.0, 20.0)
	var zip := ZIPReader.new()
	check(zip.open(path) == OK, "layers.zip is a ZIP file")
	var files := Array(zip.get_files())
	files.sort()
	check(files == ["Layer 1.wav", "Loop.wav"], "a file for each: %s" % [files])
	var sizes := files.map(func(file: String) -> int: return zip.read_file(file).size())
	check(sizes.size() == 2 and sizes[0] == sizes[1] and sizes[0] > 48000, "as long as one another: %s" % [sizes])
	check(not DirAccess.dir_exists_absolute(Exporter._layer_folder()), "nothing is left behind")


func _open_part(slot: int) -> void:
	await press(app._parts._part_buttons[slot], "hold a part", _shown(app._part_menu), 0.7)


func _named(slot: int, name: String) -> Callable:
	return func() -> bool: return app._name(slot) == name and not app._part_menu.visible


func _names() -> void:
	await _have_parts(1)
	await press(app._controls.edit, "Edit", _shown(app._part_menu))
	await press(button(app._part_menu, "Bridge"), "Bridge", _named(0, "Bridge"))
	for name in ["Verse", "Chorus", "Solo", "Intro"]:
		await _open_part(0)
		await press(button(app._part_menu, name), name, _named(0, name))
	await _open_part(0)
	await type(app._part_menu._edit, "own name", "Riff", false)
	await press(button(app._part_menu, "Rename"), "own name: Rename", _named(0, "Riff"))
	await _open_part(0)
	await type(app._part_menu._edit, "own name", "Lick")
	check(_named(0, "Lick").call(), "own name and Enter: " + app._name(0))
	await _open_part(0)
	await press(app._part_menu.get_ok_button(), "Part: Close", _shown(app._part_menu, false))
	check(app._song_label.text == "Song: Lick", "the song shows the name: " + app._song_label.text)


## A second part, and the change from one to the other.
func _next_part() -> void:
	var slot := await _record(times(_chorus, 3.1))
	check(slot == 1 and app._bars(1) == 4 and app._song.order == [0, 1], "a second part: %s" % [app._song.order])
	await press(app._parts._part_buttons[0], "tap a part", _is("queued", 0))
	check(await until(_is("playing", 0), 10.0), "the tapped part comes")


func _part_menu() -> void:
	await fade_away()
	var before := level(await hear(4 * BAR))
	await _open_part(0)
	await slide(app._part_menu._volume, "part volume", 0.0)
	await press(app._part_menu.get_ok_button(), "Part: Close", _shown(app._part_menu, false))
	await fade_away()
	var silent := level(await hear(BAR))
	check(silent < QUIET, "volume 0 is silent: %.5f" % silent)
	await _open_part(0)
	await slide(app._part_menu._volume, "part volume", 2.0)
	await press(app._part_menu.get_ok_button(), "Part: Close", _shown(app._part_menu, false))
	await fade_away()
	var loud := level(await hear(4 * BAR)) / before
	check(loud > 1.7 and loud < 2.3, "volume 200 %% is twice as much: %.2f" % loud)
	await _open_part(0)
	await slide(app._part_menu._volume, "part volume", 1.0)
	await press(button(app._part_menu, "↻ Retake"), "↻ Retake",
		func() -> bool: return app._take == "listening")
	await _until_done(times(_verse, 3.1))
	check(app._song.order == [0, 1] and app._name(0) == "Lick", "recorded again under its name")
	await _open_part(1)
	await press(button(app._part_menu, "✕ Delete"), "Part: ✕ Delete", func() -> bool: return app._song.order == [0])
	await press(app._controls.undo, "↶ Undo", func() -> bool: return app._song.order == [0, 1])
	var path := OS.get_user_data_dir().path_join("part.wav")
	app._exporter.path = path
	await _open_part(1)
	await press(button(app._part_menu, "Export as WAV …"), "Part: Export",
		func() -> bool: return app._msg.text == "Exported: part.wav", 0.0, 20.0)
	_check_wav(path, 4 * BAR)


## Trim and tempo from Edit: the part recorded last has its whole take, the others what they hold.
func _edit_cut_and_tempo() -> void:
	check(app.guitar.trim_range(1) == Vector3i(0, 4, 0), "the older part has its own bars: %s" % app.guitar.trim_range(1))
	check(app.guitar.trim_range(0).y > 4, "the last take is there whole: %s" % app.guitar.trim_range(0))
	for bars in [2, 4]:
		await _open_part(1)
		await press(button(app._part_menu, "Trim bars …"), "Part: Trim …", func() -> bool: return _trim_dialog() != null)
		var dialog := _trim_dialog()
		if dialog == null:
			return
		if bars == 2:
			var steps := dialog.find_children("*", "HBoxContainer", true, false).filter(
				func(row: Node) -> bool: return row.get_script() == Stepper)
			await _step(steps[0], 2)
			await _step(steps[1], 3)
			await press(dialog.get_ok_button(), "Trim: Apply", func() -> bool: return app._bars(1) == 2, 0.0, 10.0)
			check(app.guitar.trim_range(1) == Vector3i(1, 4, 0), "all bars stay: %s" % app.guitar.trim_range(1))
		else:
			await press(button(dialog, "Use all 4 bars"), "Trim: all", func() -> bool: return app._bars(1) == 4, 0.0, 10.0)
		check(await until(_is("playing", 1), 10.0), "the trimmed part plays")
		await fade_away()
		check(level(await hear(BAR)) > LOUD, "and sounds")
	await _fine_cut_of_older_part()
	check(app._song.order == [0, 1], "the parts are the same: %s" % [app._song.order])
	var recorded: float = app._loop.bpm
	var can: Vector2i = app.guitar.tempo_range()
	check(can == Vector2i(ceili(recorded / 2.0), floori(recorded * 2.0)), "half to double %s BPM: %s" % [recorded, can])
	if app._loop.playing != 1:
		await press(app._parts._part_buttons[1], "tap a part", _is("playing", 1))
	app._retime(can.y + 1, 0)
	check(app._msg.text == "The parts can play from %d to %d BPM" % [can.x, can.y], app._msg.text)
	await hear(BAR)
	check(app._loop.playing == 1 and app._loop.bpm == recorded, "a tempo out of range leaves the part playing")
	for bpm in [roundi(recorded) + 20, roundi(recorded)]:
		await _open_part(1)
		await _step(app._part_menu._tempo, bpm)
		await press(app._part_menu._retime, "Part: tempo",
			func() -> bool: return roundi(app._loop.bpm) == bpm and app._loop.playing == 1, 0.0, 20.0)
		check(app._bars(0) == 4 and app._bars(1) == 4, "as many bars as before: %s" % [app._loop.slot_bars])
		await fade_away()
		check(level(await hear(BAR)) > LOUD, "it plays on at %d BPM" % bpm)
	check(app._loop.bpm == recorded, "back at the recorded tempo: %s, was %s" % [app._loop.bpm, recorded])
	await _transposed(recorded)


## An octave up and back, at the same tempo.
func _transposed(recorded: float) -> void:
	await fade_away()
	var low := func(sound: PackedFloat32Array) -> float: return strength(sound, 87.25) / level(sound)
	var tones := [low.call(await hear(4 * BAR))]
	for semitones in [12, 0]:
		await _open_part(1)
		await _step(app._part_menu._pitch, semitones)
		await press(app._part_menu._retime, "Part: pitch",
			func() -> bool: return app._loop.semitones == semitones and app._loop.playing == 1, 0.0, 20.0)
		await fade_away()
		tones.append(low.call(await hear(4 * BAR)))
	check(tones[1] < 0.5 * tones[0], "an octave up the low note is gone: %s" % [tones])
	check(absf(tones[2] / tones[0] - 1.0) < 0.3, "and back it is there again: %s" % [tones])
	check(app._loop.bpm == recorded, "the tempo stays")


## The take of part 1 is gone: it is cut out of the four bars it holds.
func _fine_cut_of_older_part() -> void:
	check(app.guitar.fine_cut(1).is_empty(), "its take is gone")
	app._choices_slot = 0
	app._choices.show()
	var cut := await _open_fine_cut(1)
	check(not app._choices.visible, "no lengths are offered for a take that is gone")
	if cut == null:
		return
	check(cut._whole_bars, "beside another part it stays whole bars")
	var length: int = cut._end - cut._start
	await press(cut._end_button, "older part: End", func() -> bool: return cut._at_end)
	await press(button(cut, "− 1 bar"), "older part: − 1 bar", func() -> bool: return cut._end - cut._start == length * 3 / 4)
	await press(button(cut, "+ 1 bar"), "older part: + 1 bar", func() -> bool: return cut._end - cut._start == length)
	await press(cut._start_button, "older part: Start", func() -> bool: return not cut._at_end)
	await press(button(cut, "+ 10 ms"), "older part: + 10 ms", func() -> bool: return cut._start == 480)
	var before := _took
	await press(cut.get_ok_button(), "older part: Apply", func() -> bool: return _took > before and app._loop.playing == 1)
	check(app._bars(1) == 4 and app.guitar.fine_cut(1).start == 480, "cut 10 ms later: %s" % app.guitar.fine_cut(1))
	await fade_away()
	check(level(await hear(BAR)) > LOUD, "and sounds")


func _check_wav(path: String, seconds: float) -> void:
	var wav := FileAccess.get_file_as_bytes(path)
	var data := 0
	for i in range(12, mini(wav.size(), 200)):
		if wav.slice(i, i + 4) == "data".to_ascii_buffer():
			data = i + 8
	if not check(wav.slice(8, 12) == "WAVE".to_ascii_buffer() and data > 36, path.get_file() + " is a WAV file"):
		return
	var length := (wav.size() - data) / float(wav.decode_u32(28))
	# A song goes on until its hall has died away.
	check(length > seconds - 0.1 and length < seconds + 4.0, "%s: %.1f s, not %.1f" % [path.get_file(), length, seconds])
	check(wav.slice(data).count(0) < (wav.size() - data) / 2, path.get_file() + " has sound")


# --- The song ---------------------------------------------------------------------------------------------

func _order() -> void:
	await _have_parts(2)
	await _stop()
	var song: RefCounted = app._song
	var menu: AcceptDialog = app._song_menu
	await press(button(app, "Arrange"), "Arrange", _shown(menu))
	await press(menu._entries.get_child(0), "×2", func() -> bool: return song.entries() == [[0, 2], [1, 1]])
	await press(menu._add.get_child(0), "add", func() -> bool: return song.entries() == [[0, 2], [1, 1], [0, 1]])
	await press(menu._entries.get_child(1), "hold removes",
		func() -> bool: return song.entries() == [[0, 2], [0, 1]], 0.7)
	await press(button(menu, "As recorded"), "As recorded", func() -> bool: return song.entries() == [[0, 1], [1, 1]])
	await press(menu._entries.get_child(0), "×2", func() -> bool: return song.entries() == [[0, 2], [1, 1]])
	await press(menu.get_ok_button(), "Arrange: Done", _shown(menu, false))
	check(app._song_label.text.contains("×2"), "the song shows ×2: " + app._song_label.text)
	var heard := await _parts_played(5)
	check(heard == [0, 0, 1, 0, 0], "the song plays as ordered: %s" % [heard])
	await _stop()

	# Endless leaves out only a part called Intro.
	await _open_part(0)
	await press(button(app._part_menu, "Intro"), "Intro", _named(0, "Intro"))
	await press(button(app, "Arrange"), "Arrange", _shown(menu))
	await press(menu._endless, "Endless", func() -> bool: return app._settings.endless)
	await press(menu.get_ok_button(), "Arrange: Done", _shown(menu, false))
	heard = await _parts_played(5)
	check(heard == [0, 0, 1, 1, 1], "Endless: the intro only once: %s" % [heard])
	await _stop()
	await press(button(app, "Arrange"), "Arrange", _shown(menu))
	await press(menu._endless, "Endless off", func() -> bool: return not app._settings.endless)
	await press(menu.get_ok_button(), "Arrange: Done", _shown(menu, false))
	heard = await _parts_played(4)
	check(heard == [0, 0, 1, 0], "not endless: the intro again: %s" % [heard])
	await _stop()


## Plays the song: which part sounds in each stretch of 4 bars.
func _parts_played(n: int) -> Array:
	await press(app._controls.play, "▶ Play song", func() -> bool: return app._loop.playing >= 0)
	var heard := []
	await hear(2 * BAR)
	for _i in n:
		heard.append(app._loop.playing)
		await hear(4 * BAR)
	return heard


## The song `name` is in the looper, complete.
func _opened(name: String) -> Callable:
	return func() -> bool: return app._song.name == name and not _no_parts() and not app._song.is_loading()


func _saved() -> Array:
	return Array(app._library.names())


func _open_songs() -> void:
	await press(button(app, "Library"), "Library", _shown(app._songs_menu))


func _songs() -> void:
	var menu: AcceptDialog = app._songs_menu
	await _open_songs()
	await press(menu.get_ok_button(), "Library: Close", _shown(menu, false))
	await _open_songs()
	await type(menu._edit, "song name", "One", false)
	await press(button(menu, "Save"), "Save", func() -> bool: return _saved() == ["One"])
	await _open_songs()
	await type(menu._edit, "song name", "Two")
	check(await until(func() -> bool: return _saved().size() == 2), "song name and Enter saves: %s" % [_saved()])
	# Saving over another song asks first.
	await _open_songs()
	await type(menu._edit, "song name", "One", false)
	await press(button(menu, "Save"), "Save over", _shown(app._confirm))
	await press(app._confirm.get_ok_button(), "Replace", func() -> bool: return app._msg.text == "Saved: \"One\"")

	var bars: int = app._bars(0)
	await _delete_part_of_song()
	await _open_songs()
	await press(button(menu, "One"), "open One", _shown(app._confirm))
	await press(app._confirm.get_ok_button(), "Open",
		func() -> bool: return app._song.order == [0, 1] and app._bars(0) == bars and not app._song.is_loading())
	check(app._song.entries() == [[0, 2], [1, 1]], "the song has its order back: %s" % [app._song.entries()])
	check(app._name(0) == "Intro", "and its names: " + app._name(0))
	await press(app._controls.play, "▶ Play song", _is("playing", 0))
	await fade_away()
	check(level(await hear(BAR)) > LOUD, "an opened song sounds")
	await _stop()

	await _open_songs()
	var row: Button = button(menu, "Two")
	await press(row.get_parent().get_child(1), "✕ of a song", _shown(app._confirm))
	await press(app._confirm.get_ok_button(), "Delete the song", func() -> bool: return _saved() == ["One"])
	var path := OS.get_user_data_dir().path_join("song.wav")
	app._exporter.path = path
	await _open_songs()
	guitar.player_speed(20.0)
	await press(menu._export, "Export song", func() -> bool: return app._msg.text == "Exported: song.wav", 0.0, 60.0)
	guitar.player_speed(SPEED)
	_check_wav(path, 12 * BAR)


func _delete_part_of_song() -> void:
	await _stop()
	await press(app._parts._part_buttons[0], "tap a part", _is("playing", 0))
	await press(app._controls.delete_part, "✕ Delete", func() -> bool: return app._song.order == [1])


## A finished song: verse and chorus twice, written by the test.
func _import() -> void:
	var tune := PackedFloat32Array()
	for part in [_verse, _chorus, _verse, _chorus]:
		tune.append_array(times(part, 2.0))
	var path := OS.get_user_data_dir().path_join("Tune.wav")
	_write_wav(path, tune)
	app._importer.path = path
	var dialog: ConfirmationDialog = app._importer._dialog
	await _choose_import(dialog)
	await press(dialog.get_cancel_button(), "Import: Cancel", _shown(dialog, false))
	check(_saved() == ["One"], "Cancel imports nothing")

	await _choose_import(dialog)
	await type(dialog._edit, "import name", "Whole", false)
	await press(dialog.get_ok_button(), "As one song", _shown(app._confirm), 0.0, 20.0)
	await press(app._confirm.get_ok_button(), "Open", _opened("Whole"), 0.0, 20.0)
	check(absi(app._bars(0) - 32) <= 1, "as one song it is one loop of 32 bars: %d" % app._bars(0))

	await _choose_import(dialog)
	var found: int = dialog.sections().size()
	check(found >= 2, "sections are found: %d" % found)
	await _preview(dialog)
	await _import_menu(dialog)
	await type(dialog._edit, "import name", "Pieces", false)
	await press(dialog._parts_button, "As parts", _shown(app._confirm), 0.0, 20.0)
	await press(app._confirm.get_ok_button(), "Open", _opened("Pieces"), 0.0, 20.0)
	await press(app._controls.play, "▶ Play song", func() -> bool: return app._loop.playing >= 0)
	await fade_away()
	check(level(await hear(BAR)) > LOUD, "an imported song sounds")
	await _stop()
	await _fine_cut_of_imported_part()
	await _open_songs()
	await press(button(app._songs_menu, "One"), "open One", _shown(app._confirm))
	await press(app._confirm.get_ok_button(), "Open", _opened("One"))


## Its section may be found at the wrong place: the song before and after it is still there.
func _fine_cut_of_imported_part() -> void:
	var bars: int = app._bars(1)
	var cut := await _open_fine_cut(1)
	if cut == null:
		return
	var from: int = cut._start
	check(from >= cut._bar and cut._frames >= cut._end + cut._bar,
		"the song is there around the part: %d to %d of %d" % [from, cut._end, cut._frames])
	await press(cut._end_button, "imported part: End", func() -> bool: return cut._at_end)
	await press(button(cut, "+ 1 bar"), "imported part: + 1 bar", func() -> bool: return cut._end - cut._start == (bars + 1) * cut._bar)
	await press(cut._start_button, "imported part: Start", func() -> bool: return not cut._at_end)
	await press(button(cut, "− 10 ms"), "imported part: − 10 ms", func() -> bool: return cut._start == from - 480)
	var before := _took
	await press(cut.get_ok_button(), "imported part: Apply", func() -> bool: return _took > before and app._loop.playing == 1)
	check(app._bars(1) == bars + 1, "it is a bar longer: %d" % app._bars(1))
	await fade_away()
	check(level(await hear(BAR)) > LOUD, "and sounds")
	await _stop()


func _choose_import(dialog: Window) -> void:
	await _open_songs()
	await press(button(app._songs_menu, "Import a song (WAV, MP3) …"), "Import", _shown(dialog), 0.0, 60.0)


## ▶ of a section plays it.
func _preview(dialog: Window) -> void:
	await fade_away()
	var rows: Array = dialog._list.get_children()
	await press(rows[0].get_child(1), "▶ of a section", func() -> bool: return guitar.player_loudness() > LOUD)


## Tapped, a section can get another name, alone or with those like it, or be joined with the next.
func _import_menu(dialog: Window) -> void:
	var sections: Array = dialog.sections()
	var names := func() -> Array: return dialog.sections().map(func(s: Dictionary) -> String: return s.name)
	var section := func() -> Button: return dialog._list.get_child(0).get_child(0)
	var alike := sections.filter(func(s: Dictionary) -> bool: return s.group == sections[0].group).size()
	check(alike > 1, "the verse is found twice: %s" % [names.call()])
	await press(section.call(), "a section", _shown(dialog._menu))
	await _choose(dialog._menu, "Bridge")
	check(names.call().count("Bridge") == alike, "all alike are renamed: %s" % [names.call()])
	await press(section.call(), "a section", _shown(dialog._menu))
	await _choose(dialog._menu, "Rename all %d that sound like it" % alike)
	await _choose(dialog._menu, "Solo")
	check(names.call().count("Solo") == 1 and names.call()[0] == "Solo", "only this one: %s" % [names.call()])
	var before: int = dialog.sections().size()
	await press(section.call(), "a section", _shown(dialog._menu))
	await _choose(dialog._menu, "Join with the next section")
	check(dialog.sections().size() == before - 1, "joined: %s" % [names.call()])


## Takes the entry `text` of an open menu.
func _choose(menu: PopupMenu, text: String) -> void:
	for i in menu.item_count:
		if menu.get_item_text(i) == text:
			menu.set_focused_item(i)
			await key(KEY_ENTER)
			await frames(3)
			return
	check(false, "the menu has no \"%s\"" % text)


static func _write_wav(path: String, sound: PackedFloat32Array) -> void:
	var data := PackedByteArray()
	data.resize(2 * sound.size())
	for i in sound.size():
		data.encode_s16(2 * i, int(clampf(3.0 * sound[i], -1.0, 1.0) * 32767.0))
	var wav := AudioStreamWAV.new()
	wav.format = AudioStreamWAV.FORMAT_16_BITS
	wav.mix_rate = RATE
	wav.data = data
	wav.save_to_wav(path)


# --- Settings ---------------------------------------------------------------------------------------------

func _volume(slot: int, gain: float) -> void:
	await _open_part(slot)
	await slide(app._part_menu._volume, "part volume", gain)
	await press(app._part_menu.get_ok_button(), "Part: Close", _shown(app._part_menu, false))


## The click, and the fade on Stop.
func _playing_settings() -> void:
	await _have_parts(2)
	await _stop()
	await fade_away()
	await _volume(0, 0.0)
	await press(app._parts._part_buttons[0], "tap a part", _is("playing", 0))
	await fade_away()
	check(level(await hear(BAR)) < QUIET, "no click without the metronome")
	await _metronome_on(true)
	check(level(await hear(BAR)) > LOUD, "the click is heard while a part plays")
	check(app._metronome._tap.disabled, "the parts set the tempo now")
	_fits_with_all_parts()
	await press(app._controls.play, "■ Stop", func() -> bool: return not app._loop.running and not app._sounds())
	var tempo: Stepper = app._metronome._tempo
	var of_parts: float = app._loop.bpm
	check(tempo.value == roundi(of_parts), "without a part playing it starts at their tempo: %d" % tempo.value)
	await _step(tempo, tempo.value - 3)
	check(await until(_is("click_bpm", float(tempo.value))), "and can be set: %s" % app._loop.click_bpm)
	check(app._loop.bpm == of_parts, "the parts keep theirs: %s" % app._loop.bpm)
	await press(app._parts._part_buttons[0], "tap a part", _is("playing", 0))
	check(await until(_is("click_bpm", of_parts)), "a part takes it along again: %s" % app._loop.click_bpm)
	await _faster(of_parts)
	await _metronome_on(false)
	await hear(0.5)
	check(level(await hear(BAR)) < QUIET, "and gone again")
	await _volume(0, 1.0)

	await _switch("fade_out", true)
	await _settings_close()
	await fade_away()
	await press(app._controls.play, "■ Stop fades", _is("fading", true))
	var sound := await hear(4.5)
	check(level(sound, 0.5, 1.5) > LOUD, "it still sounds after a second")
	check(not app._loop.fading, "and ends after 4 seconds")
	await press(app._controls.play, "▶ Play song", func() -> bool: return app._loop.playing >= 0)
	await press(app._controls.play, "■ Stop fades", _is("fading", true))
	await press(app._controls.play, "■ Stop again", func() -> bool: return not app._sounds(), 0.0, 0.2)
	for fades in [false, true]:
		await press(app._controls.play, "▶ Play song", func() -> bool: return app._loop.playing >= 0)
		if fades:
			await press(app._controls.play, "■ Stop fades", _is("fading", true))
		await press(button(app, "Tuner"), "Tuner", _shown(app._tuner))
		check(await until(func() -> bool: return not app._sounds(), 0.5), "the tuner hears no part, fading before: %s" % fades)
		await press(app._tuner.get_ok_button(), "Tuner: Close", _shown(app._tuner, false))
	await _switch("fade_out", false)
	await _settings_close()


## With the metronome open and all 16 parts there is nothing to scroll.
func _fits_with_all_parts() -> void:
	var buttons: Array = app._parts._part_buttons
	var there := buttons.filter(func(b: Button) -> bool: return b.visible).size()
	var rows := func(count: int) -> int: return ceili(count / float(app._parts.columns))
	var missing: float = (rows.call(buttons.size()) - rows.call(there)) * (buttons[0].size.y + 8.0)
	var need: float = app._pedal_body.get_combined_minimum_size().y + missing
	var room: float = 1280.0 - 2 * app.PEDAL_PAD - app.PEDAL_MARGIN - 40
	check(need <= room, "all of it fits on the screen: %d of %d" % [need, room])
	print("height with 16 parts and metronome: %d of %d" % [need, room])


## All parts at another tempo, and back at the one they were recorded at.
func _faster(of_parts: float) -> void:
	var tempo: Stepper = app._metronome._tempo
	var along: Button = app._metronome._take_along
	var bars: Array = Array(app._loop.slot_bars)
	check(along.disabled, "while a part plays the parts keep their tempo")
	for bpm in [roundi(of_parts) + 30, roundi(of_parts)]:
		await _stop()
		check(await until(func() -> bool: return not app._sounds()), "it is quiet")
		check(along.disabled, "they have that tempo already: " + along.text)
		await _step(tempo, bpm)
		await press(along, "Play the parts at a tempo", func() -> bool: return roundi(app._loop.bpm) == bpm, 0.0, 20.0)
		check(await until(func() -> bool: return app._msg.text == "The parts play at %d BPM now" % bpm), app._msg.text)
		check(Array(app._loop.slot_bars) == bars, "the parts have as many bars as before: %s" % [app._loop.slot_bars])
		await press(app._parts._part_buttons[0], "tap a part", _is("playing", 0))
		check(await _click_bpm(bpm), "the click has the tempo of the parts")
		await _metronome_on(false)
		await _volume(0, 1.0)
		await fade_away()
		check(level(await hear(BAR)) > LOUD, "the part sounds at %d BPM" % bpm)
		await _volume(0, 0.0)
		await _metronome_on(true)
	check(app._loop.bpm == of_parts, "back at the recorded tempo: %s, was %s" % [app._loop.bpm, of_parts])
	await fade_away()


## The metronome as heard, with nothing else sounding: whether its clicks are as far apart as `bpm` says.
func _click_bpm(bpm: int) -> bool:
	await fade_away()
	var sound := await hear(8.0)
	var at: Array[int] = []
	for i in sound.size():
		if absf(sound[i]) > LOUD and (at.is_empty() or i - at[-1] > RATE / 5):
			at.append(i)
	if at.size() < 4:
		return false
	var heard := 60.0 * RATE * (at.size() - 1) / (at[-1] - at[0])
	print("click: %.2f BPM of %d" % [heard, bpm])
	return absf(heard / bpm - 1.0) < 0.005


func _pedal() -> void:
	var actions := {
		"pedal_play": func() -> bool: return app._loop.playing == 0,
		"pedal_layer": func() -> bool: return app._is_layering(),
		"pedal_next": func() -> bool: return app._loop.queued == 1 or app._loop.playing == 1,
		"pedal_record": func() -> bool: return app._take == "listening",
	}
	check(actions.size() == app._pedal.ACTIONS.size(), "every pedal action has a test")
	await _by_foot(actions)
	await _settings_open()
	await _new_key("pedal_play", KEY_A)
	await _new_key("pedal_next", KEY_B)
	await _new_key("pedal_layer", KEY_D)
	await _new_key("pedal_record", KEY_PAGEUP)
	await _new_key("pedal_record", KEY_ESCAPE, KEY_PAGEUP)
	await _new_key("pedal_record", KEY_A)
	check(app._settings.pedal_play == KEY_NONE, "a key does one thing: the action that had it has none")
	await _new_key("pedal_play", KEY_C)
	await _settings_close()
	await _by_foot(actions)


func _new_key(action: String, code: Key, want := KEY_NONE) -> void:
	var b: Button = app._settings_menu._controls[action]
	await press(b, action + ": change", func() -> bool: return b.text == "Press a key …")
	await key(code)
	check(app._settings[action] == (want if want != KEY_NONE else code), "%s has its key" % action)


func _by_foot(actions: Dictionary) -> void:
	await _stop()
	for action in actions:
		check(not actions[action].call(), action + ": already so")
		await key(app._settings[action])
		check(await until(actions[action]), "%s by key %s" % [action, OS.get_keycode_string(app._settings[action])])
		if action == "pedal_layer":
			await key(app._settings[action])
			check(await until(_has_layers(1)), "the pedal ends the layer")
			await press(app._controls.undo, "↶ Undo", _has_layers(0))
	await play(times(_verse, 2.0))
	var parts: int = app._song.order.size()
	await key(app._settings.pedal_record)
	check(await until(func() -> bool: return app._song.order.size() == parts + 1 and app._take == "", 15.0),
		"the pedal ends the take")
	await press(app._controls.delete_part, "✕ Delete", func() -> bool: return app._song.order.size() == parts)


## Everything is as it was left: after the audio broke off, and after the app was closed.
func _restart() -> void:
	await _volume(0, 0.5)
	await _switch("quantize", false)
	await _settings_close()
	await _effects_open()
	await _fader("room", 0.8)
	await press(app._effects.on_switch, "Effects off", func() -> bool: return not app._effects.on_switch.button_pressed)
	await _effects_close()
	await hear(1.0)
	var before := _state()
	for how in ["the audio", "the app"]:
		if how == "the audio":
			app._save_session()
			guitar.start()
		else:
			await close_app()
			await _start()
		check(await until(func() -> bool: return app._song.order.size() == 2 and not app._song.is_loading()),
			"the parts are back after %s started again" % how)
		await frames(20)
		check(str(_state()) == str(before), "after %s started again: %s, not %s" % [how, _state(), before])
		check(is_equal_approx(guitar.get_knob("room"), before.knobs.room), "the engine has the knobs")
		check(guitar.get_knob("effects") == 0.0, "the effects stay off")
		await press(app._controls.play, "▶ Play song", _is("playing", 0))
		await fade_away()
		check(level(await hear(BAR)) > LOUD / 2.0, "the parts sound after %s started again" % how)
		await _stop()
	await _switch("quantize", true)
	await _settings_close()


func _state() -> Dictionary:
	return {"settings": app._settings.duplicate(), "knobs": app._effects.values(), "song": app._song.entries(),
		"names": [app._name(0), app._name(1)], "bars": Array(app._loop.slot_bars),
		"gain": snappedf(app._gain(0), 0.01), "title": app._song.name}


## The settings for how a take is cut, each on a first part.
func _take_settings() -> void:
	await _alone()
	await _switch("repeats", false)
	await _settings_close()
	await _record(times(_verse, 2.0))
	check(app._bars(0) == 8, "repeats off: both passes stay, 8 bars: %d" % app._bars(0))
	await _alone()
	await _switch("repeats", true)

	await _meter("2/4", 2)
	await _settings_close()
	await _record(times(_verse, 3.1))
	check(app._loop.beats_per_bar == 2 and app._bars(0) == 8, "in 2/4 it is 8 bars: %d" % app._bars(0))
	await _alone()
	await _meter("4/4", 4)

	await _switch("quantize", false)
	await _settings_close()
	# It ends with the tap: at full speed a slow computer taps a second late.
	guitar.player_speed(1.0)
	await _record(times(_verse, 0.84))
	guitar.player_speed(SPEED)
	check(absf(_loop_s() - 6.72) < 0.7, "not rounded: %.2f s as played" % _loop_s())
	await _alone()
	await _switch("quantize", true)

	await _number("take_minutes", 1)
	await _switch("repeats", false)
	await _settings_close()
	guitar.player_speed(12.0)
	await _record(times(_verse, 9.0))
	guitar.player_speed(SPEED)
	check(_loop_s() > 45.0 and _loop_s() < 63.0, "of 72 s the last minute is kept: %.0f s" % _loop_s())
	await _alone()
	await _number("take_minutes", 10)
	await _switch("repeats", true)
	await _settings_close()


func _tempo_range() -> void:
	await _alone()
	# The range is where the beat is looked for first: the same strums are slow quarters or fast ones.
	var eighths := strummed([G, G, D, D, EM, EM, C, C], 2.0 * BPM)
	await _number("min_bpm", 170)
	check(app._settings.max_bpm == 170.0, "the fastest tempo goes along: %s" % app._settings.max_bpm)
	await _number("max_bpm", 90)
	check(app._settings.min_bpm == 90.0, "the slowest tempo goes along: %s" % app._settings.min_bpm)
	for tempo in [[40, 100, 60], [170, 300, 240], [80, 160, 120]]:
		var order := ["max_bpm", "min_bpm"] if tempo[0] > app._settings.max_bpm else ["min_bpm", "max_bpm"]
		for key_ in order:
			await _number(key_, tempo[0] if key_ == "min_bpm" else tempo[1])
		await _settings_close()
		await _record(times(eighths if tempo[2] == 240 else _verse, 3.1))
		check(absf(app._loop.bpm - tempo[2]) < 3.0, "tempo from %d to %d: %.0f BPM, not %d" % [
			tempo[0], tempo[1], app._loop.bpm, tempo[2]])
		await _alone()
	await _settings_close()


func _loop_s() -> float:
	return app._bars(0) * app._loop.beats_per_bar * 60.0 / app._loop.bpm


func _meter(text: String, beats: int) -> void:
	var meter: OptionButton = app._settings_menu._controls.beats_per_bar
	await press(meter, "Time signature", _shown(meter.get_popup()))
	await _choose(meter.get_popup(), text)
	check(app._settings.beats_per_bar == beats and meter.text == text, "%s: %s" % [text, app._settings.beats_per_bar])


## Without parts, in the settings.
func _alone() -> void:
	if not _no_parts():
		await _delete_all()
	await _settings_open()


func _measure(what: String, says: String) -> void:
	var dialog: AcceptDialog = app._latency_dialog
	await press(dialog._measure, what, func() -> bool:
		return not dialog._measure.disabled and dialog._status.text.contains(says), 0.0, 20.0)


func _close_latency() -> void:
	await press(app._latency_dialog.get_ok_button(), "Sound delay: Close", _shown(app._latency_dialog, false))


func _plug(headphones: Variant) -> void:
	check(guitar.publish("fx.control", JSON.stringify({"kind": "headphones", "connected": headphones})), "headphones")


## The result is there, but the audio starts with another microphone before anyone asked for it.
func _measured_before_a_restart() -> void:
	var before := str(app._latency)
	var route: String = app._route
	guitar.player_echo(3.0, 200.0)
	app._latency_dialog._measure.pressed.emit()
	OS.delay_msec(3000)
	guitar.set_mic_source("usb")
	guitar.start()
	check(app._route != route, "another microphone is another route: " + app._route)
	await frames(10)
	check(str(app._latency) == before, "a delay measured before the restart is not kept: %s" % app._latency)
	check(not app._latency_dialog._measure.disabled, "it can be measured again")
	guitar.set_mic_source("builtin")
	guitar.start()
	check(await until(func() -> bool: return app._route == route), "back on the first route: " + app._route)
	guitar.player_echo(0.0, 0.0)


## Measured by the tones, kept for the devices, and used: a take plays on that much earlier.
func _latency() -> void:
	await _alone()
	await _settings_close()
	await _plug(null)
	await frames(20)
	check(not app._measure_button.visible, "without headphones it doesn't ask to measure")
	await _plug(true)
	check(await until(func() -> bool: return app._measure_button.visible), "with headphones it asks to measure")
	await press(app._measure_button, "Measure the sound delay", _shown(app._latency_dialog))
	await _measure("Measure, unheard", "not heard clearly")
	check(app._latency.is_empty() and guitar.get_knob("latency_ms") == 0.0, "no guess: %s" % app._latency)
	guitar.player_latency(150)
	for ms in [800.0, 200.0]:
		guitar.player_echo(3.0 if ms == 200.0 else 0.2, ms)
		await _measure("Measure %d ms" % ms, "Delay: %d ms" % ms)
		check(await until(func() -> bool: return absf(guitar.get_knob("latency_ms") - ms) < 1.0),
			"%d ms: the engine has %s" % [ms, guitar.get_knob("latency_ms")])
	guitar.player_echo(0.0, 0.0)
	await create_timer(1.5).timeout
	check(guitar.input_clipped() > 0, "the last tones were too loud for the microphone")
	check(not app._info.text.contains("clips"), "no hint about the guitar for them: %s" % app._info.text)
	var loud := PackedFloat32Array()
	loud.resize(100)
	loud.fill(1.2)
	guitar.player_play(loud)
	var info: String = app._info.text
	check(await until(func() -> bool: return app._info.text.contains("clips")), "a guitar too loud gets the hint")
	guitar.player_play(PackedFloat32Array([0.0]))
	check(await until(func() -> bool: return app._info.text == info, app.CLIPS_S + 3.0), "and it goes again: " + app._info.text)
	check(app._latency_dialog._status.text.contains("800, 200 ms"), app._latency_dialog._status.text)
	await _close_latency()
	check(not app._measure_button.visible, "once measured it doesn't ask again")
	var saved := {}
	Settings.restore({}, {}, saved, {})
	check(str(saved) == str(app._latency) and saved.size() == 1, "it is saved: %s" % saved)
	var moved := await _strikes_moved_by_delay()
	check(absf(moved - 200.0) < 15.0, "strikes count 200 ms earlier: %d ms" % moved)
	await _settings_open()
	check(app._settings_menu._delay.text.contains("200 ms"), app._settings_menu._delay.text)
	await _settings_close()
	await _later_mode()
	await _changed_delay()
	await _settings_open()
	await press(button(app._settings_menu, "Measure …"), "Measure again", _shown(app._latency_dialog))
	await _measured_before_a_restart()
	await _close_latency()


## A microphone that lost samples goes on in a later mode: that has its own delay, and the other one is kept.
func _later_mode() -> void:
	var asks := func() -> bool: return app._measure_button.visible
	var knob := func(ms: float) -> bool: return absf(guitar.get_knob("latency_ms") - ms) < 1.0
	guitar.player_relaxed(true)
	check(await until(asks), "in the later mode it asks to measure")
	check(app._settings.mic_relaxed, "the phone is remembered")
	check(knob.call(200.0), "until then the other delay counts: %s" % guitar.get_knob("latency_ms"))
	guitar.player_echo(3.0, 230.0)
	await press(app._measure_button, "Measure the later mode", _shown(app._latency_dialog))
	await _measure("Measure, 230 ms", "Delay: 230 ms")
	guitar.player_echo(0.0, 0.0)
	await _close_latency()
	check(await until(knob.bind(230.0)), "its own delay: %s" % guitar.get_knob("latency_ms"))
	guitar.player_relaxed(false)
	check(await until(knob.bind(200.0)), "the other one is kept: %s" % guitar.get_knob("latency_ms"))
	guitar.player_relaxed(true)
	check(await until(knob.bind(230.0)) and not asks.call(), "once measured it doesn't ask again")
	guitar.player_relaxed(false)
	check(await until(knob.bind(200.0)), "back again: %s" % guitar.get_knob("latency_ms"))
	var saved := {}
	check(await until(func() -> bool:
		Settings.restore(saved, {}, {}, {})
		return saved.get("mic_relaxed", false)), "it is saved for the next start")
	app._settings.mic_relaxed = false
	guitar.set_mic_relaxed(false)


## A headset that says it is later than when it was measured is to be measured again, until it is back.
func _changed_delay() -> void:
	var asks := func() -> bool: return app._measure_button.visible
	guitar.player_latency(155)
	check(not await until(asks, 8.0), "5 ms more are nothing to ask for")
	guitar.player_latency(210)
	check(await until(asks, 15.0), "60 ms more: it asks to measure again")
	check("changed" in app._measure_button.text and "changed" in app._msg.text, app._measure_button.text)
	await _settings_open()
	check(app._settings_menu._delay.text.contains("changed since"), app._settings_menu._delay.text)
	await _settings_close()
	guitar.player_latency(150)
	check(await until(func() -> bool: return not asks.call(), 15.0), "back as it was, it doesn't ask")
	check(not "changed" in app._msg.text, "nor does the message stay: " + app._msg.text)
	guitar.player_latency(210)
	check(await until(asks, 15.0), "it asks again")
	guitar.player_echo(3.0, 200.0)
	await press(app._measure_button, "Measure the changed delay", _shown(app._latency_dialog))
	await _measure("Measure, still 200 ms", "Delay: 200 ms")
	guitar.player_echo(0.0, 0.0)
	await _close_latency()
	check(not asks.call() and not "changed" in app._msg.text, "measured, the message is gone: " + app._msg.text)
	guitar.player_latency(300)
	check(not await until(asks, 12.0), "a report that was wrong about the delay is not believed again")
	guitar.player_latency(0)
	check(await until(func() -> bool: return guitar.output_latency() == 0.0), "it reports nothing any more")


## How much earlier in the beat the metronome takes strikes for the measured delay than without one, in ms.
func _strikes_moved_by_delay() -> float:
	await _alone()
	await _settings_close()
	await _metronome_on(true)
	await _auto_on(false)
	check(await until(func() -> bool: return app._loop.bpm > 0.0), "the metronome runs")
	var beat := 60.0 / float(app._loop.bpm)
	guitar.player_play(_strikes(beat, 30))
	var measured: float = guitar.get_knob("latency_ms")
	var places := []
	for ms in [0.0, measured]:
		guitar.set_knob("latency_ms", ms)
		var before: int = app._loop.strikes
		await until(func() -> bool: return app._loop.strikes >= before + 4)
		places.append(app._loop.strike_ms + (beat * 500.0 if app._loop.strike_offbeat else 0.0))
	guitar.player_play(PackedFloat32Array([0.0]))
	await _metronome_on(false)
	return fposmod(places[0] - places[1], beat * 1000.0)


## The settings offer the connected microphones; the parts stay, and each microphone has its own latency.
func _mics() -> void:
	await _alone()
	await _settings_close()
	await _record(times(_verse, 2.0))
	await _stop()
	await _plug(true)
	app._on_latency(300.0)
	app._song_key.choose(8, app._loop)
	await _settings_open()
	var mics: OptionButton = app._settings_menu._mic
	for mic in [["back", "built-in, back"], ["usb", "USB"], ["headset", "headset"], ["builtin", "built-in"]]:
		await press(mics, "Microphone", _shown(mics.get_popup()))
		await _choose(mics.get_popup(), mic[1])
		check(await until(func() -> bool: return guitar.mic_source() == mic[0]), "%s is used: %s" % [mic[1], guitar.mic_source()])
		check(app._settings.mic_source == mic[0], "it is kept: %s" % app._settings.mic_source)
		check(await until(func() -> bool: return app._song.order.size() == 1 and not app._is_busy()), "the part is back")
		check(await until(_is("key", 8)), "in the key the player chose: %s" % app._loop.key)
		var want := 300.0 if mic[0] == "builtin" else 0.0
		check(await until(func() -> bool: return is_equal_approx(guitar.get_knob("latency_ms"), want)),
			"%s: its own latency, %s" % [mic[0], guitar.get_knob("latency_ms")])
		check(await until(func() -> bool: return app._measure_button.visible == (want == 0.0)), "%s: asks to measure only when needed" % mic[0])
	check(mics.text == "built-in", "the settings show the one in use: " + mics.text)
	await press(mics, "Microphone", _shown(mics.get_popup()))
	await _choose(mics.get_popup(), "USB")
	check(await until(func() -> bool: return guitar.mic_source() == "usb"), "chosen in the settings: " + guitar.mic_source())
	check(app._settings.mic_source == "usb" and mics.text == "USB", "the settings show it: " + mics.text)


func _defaults() -> void:
	await _switch("monitor", true)
	await slide(app._settings_menu._controls.click_volume, "click volume", 2.0)
	await press(button(app._settings_menu, "Restore defaults"), "Restore defaults", _shown(app._confirm))
	await press(app._confirm.get_ok_button(), "Restore defaults: yes",
		func() -> bool: return str(app._settings) == str(Settings.DEFAULTS))
	for key_ in app._settings_menu._controls:
		var c: Control = app._settings_menu._controls[key_]
		if c is CheckButton:
			check(c.button_pressed == Settings.DEFAULTS[key_], "the switch shows the default: " + key_)
		elif c is HSlider:
			check(c.value == Settings.DEFAULTS[key_], "the slider shows the default: " + key_)
	check(await until(func() -> bool: return guitar.mic_source() == "builtin"), "the built-in microphone is back")
	check(not app._latency.is_empty(), "what was measured stays")
	for knob in app._effects.values():
		var r: PackedFloat32Array = guitar.knob_range(knob)
		check(absf(guitar.get_knob(knob) - r[2]) <= 0.006 * (r[1] - r[0]), "%s is back: %s, not %s" % [
			knob, guitar.get_knob(knob), r[2]])
	await _settings_close()
	await fade_away()
	check(level(await hear(2.0, _verse.slice(0, 2 * RATE))) < QUIET, "the guitar is silent again")


## A bass player from before there were more instruments keeps the bass.
func _older_settings() -> void:
	app._save_settings()
	var cfg := ConfigFile.new()
	check(cfg.load(Settings.SETTINGS_PATH) == OK, "the settings are there")
	cfg.erase_section_key("app", "instrument")
	for bass in [true, false]:
		cfg.set_value("app", "bass", bass)
		cfg.save(Settings.SETTINGS_PATH)
		var restored := {}
		Settings.restore(restored, {}, {}, {})
		check(restored.instrument == ("bass" if bass else "guitar"), "bass %s: %s" % [bass, restored.instrument])
	app._save_settings()


## The welcome tips again, the privacy policy and the licenses.
func _about() -> void:
	_older_settings()
	var menu: AcceptDialog = app._settings_menu
	await _settings_open()
	await press(button(menu, "Show the welcome tips"), "Show the welcome tips", _shown(app._intro))
	await press(app._intro.get_ok_button(), "Welcome tips: Get started", _shown(app._intro, false))
	# Heard here, not by the browser.
	var opened := []
	for connection in menu.show_privacy_policy.get_connections():
		menu.show_privacy_policy.disconnect(connection.callable)
	menu.show_privacy_policy.connect(func() -> void: opened.append(true))
	await _settings_open()
	await press(button(menu, "Privacy policy"), "Privacy policy", func() -> bool: return not opened.is_empty())
	await press(button(menu, "Licenses"), "Licenses", _shown(app._licenses))
	var first: Node = app._licenses._list.get_child(0)
	await press(first.get_child(0), "Licenses: unfold", func() -> bool: return first.get_child_count() == 2)
	await press(app._licenses.get_ok_button(), "Licenses: Done", _shown(app._licenses, false))
