extends SceneTree
## Checks the screens without sound: every script loads, every dialog fits a phone the first time it opens, and
## the buttons that matter do something. `./build.sh test` runs it and wants the last line, "UI tests: ok":
## a script error ends a check early without failing the program.

const SCREEN := Vector2i(720, 1280)
const SECTION := {"name": "Verse", "group": 0, "start": 0.0, "end": 8.0, "bars": 4}
const SONG := {"bpm": 116.0, "seconds": 187.0, "sections": [SECTION, SECTION, SECTION]}
var _guitar := FakeGuitar.new()
var _failures := 0


## Stands in for `GuitarNode`: remembers what it was asked to do.
class FakeGuitar extends Node:
	signal imported(song: Dictionary, error: String)
	signal latency_measured(ms: float, error: String)
	signal pitch(freq: float, clarity: float)
	func metronome(on: bool) -> void: calls.append(["metronome", on])
	func auto_metronome(on: bool) -> void: calls.append(["auto", on])
	func tempo(bpm: float, _beats_per_bar: int) -> void: calls.append(["tempo", bpm])
	var calls := []
	var problem := ""

	func max_layers() -> int: return 8
	func part_names() -> PackedStringArray: return ["Intro", "Verse", "Chorus", "Bridge", "Solo"]
	func import_parts_problem() -> String: return problem
	func import_sections(_sections: Array) -> void: pass
	func import_close() -> void: calls.append(["import_close"])
	func save_song(_dir: String, _name: String) -> String: return "disk full"
	func backing_stop() -> void: pass
	func retake(slot: int) -> void: calls.append(["retake", slot])
	func undo() -> void: calls.append(["undo"])
	func redo() -> void: calls.append(["redo"])
	func layer() -> void: calls.append(["layer"])
	func headphones() -> bool: return false
	func loudspeaker() -> bool: return true
	func tempo_range() -> Vector2i: return Vector2i(60, 240)
	func take() -> void: calls.append(["take"])
	func loop_command(command: String, name: String) -> void: calls.append([command, name])
	func trim_take(slot: int, first: int, last: int) -> void: calls.append(["trim", slot, first, last])
	## 20 s at 1000 frames a second; a bar is 2 s.
	var cut := {"take": 7, "frames": 20000, "rate": 1000.0, "start": 2000, "end": 10000, "free": true}
	func fine_cut(_slot: int) -> Dictionary: return cut
	func fine_cut_strikes(_slot: int) -> PackedInt32Array: return [2000, 2500, 3010, 9500, 10000]
	var gone := false
	## [from, to, points] of the last wave.
	var waved := []
	func fine_cut_wave(_slot: int, from: int, to: int, points: int) -> PackedFloat32Array:
		waved = [from, to, points]
		var wave := PackedFloat32Array()
		wave.resize(points)
		return wave
	func fine_cut_plan(_slot: int, start: int, end: int) -> Dictionary:
		var bars := maxi(roundi((end - start) / 2000.0), 1)
		if gone or (cut.free and end > 20000) or end - start < 1000:
			return {}
		return {"start": start, "end": end if cut.free else start + 2000 * bars, "bars": bars, "bpm": 120.0}
	func cut_take(slot: int, start: int, end: int, take: int) -> void: calls.append(["cut", slot, start, end, take])
	func play_seam(slot: int, start: int, end: int) -> bool:
		calls.append(["seam", slot, start, end])
		return true


## The songs on disk, with an arrangements.cfg that can't be written.
class BrokenLibrary extends "res://library.gd":
	var marks := []

	func names() -> PackedStringArray: return []
	func _mark_session(kept: bool) -> void: marks.append(kept)
	func _store(_section: String, _name: String, _with: Song) -> String: return "disk full"


func _initialize() -> void:
	root.add_child(_guitar)
	_run()


func _run() -> void:
	await process_frame
	# Headless, the first frame puts the window back to 64 x 64.
	root.size = SCREEN
	_scripts_load()
	_dropouts()
	_delay_watch()
	_paint()
	await _import_dialog()
	await _part_menu()
	await _layers_dialog()
	await _song_menu()
	await _songs_menu()
	await _other_dialogs()
	await _looper_buttons()
	_copying()
	_loading_a_song()
	await _failed_saves()
	print("UI tests: ok" if _failures == 0 else "UI tests: %d failed" % _failures)
	quit(mini(_failures, 1))


func _scripts_load() -> void:
	for file in DirAccess.get_files_at("res://"):
		if file.get_extension() == "gd":
			var script: GDScript = load("res://" + file)
			_check(script != null and script.can_instantiate(), "%s loads" % file)


func _paint() -> void:
	const Ui = preload("res://ui.gd")
	var b := Button.new()
	Ui.paint(b, Ui.PEDAL)
	var style := b.get_theme_stylebox("normal")
	Ui.paint(b, Ui.PEDAL)
	_check(b.get_theme_stylebox("normal") == style, "the same look again costs nothing")
	Ui.paint(b, Ui.ALARM)
	_check((b.get_theme_stylebox("normal") as StyleBoxFlat).bg_color == Ui.ALARM, "another one is painted")
	b.free()


func _dropouts() -> void:
	var tells := func(bad: Callable) -> bool:
		var dropouts: RefCounted = preload("res://dropouts.gd").new()
		var count := 0
		var told := false
		for tenth in 300:
			count += 3 if bad.call(tenth / 10) else 0
			told = dropouts.update(count, 0.1) or told
		return told
	_check(tells.call(func(_s: int) -> bool: return true), "dropouts all the time are too many")
	_check(not tells.call(func(s: int) -> bool: return s < 3), "those at the start don't count")
	_check(not tells.call(func(s: int) -> bool: return s % 5 == 0), "nor do single ones")
	var larger := preload("res://dropouts.gd").larger
	_check(larger.call(192, 192) == 384, "twice as large next")
	_check(larger.call(256, 192) == 384, "also when the device made it 256")
	_check(larger.call(192, 384) == 0, "asked for already, from the next start on")
	_check(larger.call(128, 384) == 0, "the device takes no more")
	_check(larger.call(384, 384) == 0 and larger.call(512, 192) == 0, "large enough")
	_check(larger.call(0, 192) == 0, "the platform chooses")


func _delay_watch() -> void:
	var asks := func(watch: RefCounted, ms: float) -> bool:
		for tenth in 100:
			watch.update("Headset", ms, 0.1)
		return watch.moved
	var measured_at := func(ms: float) -> RefCounted:
		var watch: RefCounted = preload("res://delay_watch.gd").new()
		watch.on_measured("Headset", ms, 0.0)
		return watch
	var watch: RefCounted = measured_at.call(150.0)
	_check(asks.call(watch, 210.0), "60 ms more reported: measure again")
	watch.on_measured("Headset", 210.0, 55.0)
	_check(not asks.call(watch, 210.0) and asks.call(watch, 150.0), "it was right, and is believed again")
	watch = measured_at.call(150.0)
	_check(asks.call(watch, 90.0), "60 ms less reported: measure again")
	watch.on_measured("Headset", 90.0, -55.0)
	_check(asks.call(watch, 150.0), "it was right about less, too")
	watch = measured_at.call(25.0)
	_check(asks.call(watch, 200.0), "175 ms more reported: measure again")
	watch.on_measured("Headset", 25.0, 3.0)
	_check(not asks.call(watch, 200.0), "the delay was the same: the report is not believed again")
	watch.on_measured("Headset", 25.0, 0.0)
	_check(not asks.call(watch, 200.0), "nor after another measurement")
	watch = measured_at.call(150.0)
	_check(asks.call(watch, 210.0) and not asks.call(watch, 150.0), "it is back where it was")
	watch.on_measured("Headset", 150.0, 0.0)
	_check(asks.call(watch, 210.0), "measured again there, it is still believed")


func _import_dialog() -> void:
	var dialog: ConfirmationDialog = preload("res://import_dialog.gd").new()
	dialog.setup(_guitar)
	root.add_child(dialog)
	var open := func() -> void: dialog.open("Tune", SONG.duplicate(true))
	_guitar.problem = "There are 19 different parts; the looper holds 16. Join some, or give them the same name."
	await _fits("Import, not as parts", dialog, open)
	_check(_button(dialog, "As parts").disabled, "As parts is off when the song has a problem")
	_guitar.problem = ""
	await _press(dialog, open, "As parts", dialog.as_parts, ["Tune"])
	await _press(dialog, open, "As one song", dialog.one_song, ["Tune"])
	await _press(dialog, open, "Cancel", dialog.given_up, [])
	var long := SONG.duplicate(true)
	for k in 12:
		long.sections.append(SECTION.duplicate())
	await _scrolls("Import", dialog, func() -> void: dialog.open("Tune", long))
	open.call()
	dialog._join(0)
	var names: Array = dialog._song.sections.map(func(s: Dictionary) -> String: return s.name)
	_check(names == ["Verse 2", "Verse"], "joined sections are a part of their own: %s" % [names])
	dialog.hide()
	dialog.free()


func _part_menu() -> void:
	var menu: AcceptDialog = preload("res://part_menu.gd").new()
	menu.setup(_guitar)
	root.add_child(menu)
	var open := func() -> void: menu.open(2, "Riff", 1.0, 100.4, 0, 4, 0)
	await _fits("Part", menu, open)
	await _press(menu, open, "Chorus", menu.name_changed, [2, "Chorus"])
	await _press(menu, open, "Rename", menu.name_changed, [2, "Riff"])
	await _press(menu, open, "Trim bars …", menu.trim, [2])
	await _press(menu, open, "Fine cut …", menu.fine_cut, [2])
	open.call()
	_check(menu.title == "Edit Riff" and menu._retime.disabled, "the parts have this tempo already")
	menu._tempo.value += 5
	var tempos := []
	menu.tempo_chosen.connect(func(bpm: int, semitones: int) -> void: tempos.append([bpm, semitones]))
	menu._retime.pressed.emit()
	_check(tempos == [[105, 0]] and not menu.visible, "the tempo chosen: %s" % [tempos])
	open.call()
	for wanted in [[250, 240], [30, 60]]:
		menu._tempo.value = wanted[0]
		_check(menu._tempo.value == wanted[1], "%d BPM can't be chosen: %d" % [wanted[0], menu._tempo.value])
	_check(menu._tempo_range.text == "The parts can play from 60 to 240 BPM", menu._tempo_range.text)
	open.call()
	menu._pitch.value -= 3
	_check(menu._retime.text == "Play all parts at 100 BPM, -3 semitones", menu._retime.text)
	menu._retime.pressed.emit()
	_check(tempos[-1] == [100, -3], "the pitch chosen alone: %s" % [tempos])
	var layered := func() -> void: menu.open(2, "Riff", 1.0, 100.4, 2, 4, 1)
	await _fits("Part with layers", menu, layered)
	await _press(menu, layered, "Layers: mute, solo, export …", menu.layers, [2])
	layered.call()
	_check(menu._retime.disabled, "the parts have this pitch already")
	menu._pitch.value = 0
	_check(not menu._retime.disabled, "and can go back")
	_check(menu._trim.disabled and menu._fine_cut.disabled and menu._no_cuts.visible, "a part with layers can't be cut")
	await _press(menu, open, "↻ Retake", menu.retake, [2])
	await _press(menu, open, "✕ Delete", menu.delete, [2])
	await _press(menu, open, "Export as WAV …", menu.export, [2])
	var volumes := []
	menu.volume.connect(func(slot: int, gain: float) -> void: volumes.append([slot, gain]))
	menu.open(2, "Riff", 0.02, 100.4, 0, 1, 0)
	_check(menu._trim.disabled and not menu._fine_cut.disabled, "one bar can only be cut finely")
	_check(volumes.is_empty(), "opening a part leaves its volume: %s" % [volumes])
	menu._volume.value = 0.5
	_check(volumes == [[2, 0.5]], "the slider sets the volume: %s" % [volumes])
	menu.free()


func _layers_dialog() -> void:
	var dialog: AcceptDialog = preload("res://layers_dialog.gd").new()
	dialog.setup()
	root.add_child(dialog)
	var loop := {"slot_layers": [0, 8], "slot_muted": [0, 0b100], "slot_solo": [0, 0]}
	var open := func() -> void: dialog.open(1, "Riff", Color.RED, loop)
	await _fits("Layers", dialog, open)
	await _press(dialog, open, "Export layers …", dialog.export, [1])
	open.call()
	var asked := []
	dialog.mute.connect(func(_slot: int, track: int, on: bool) -> void: asked.append(["mute", track, on]))
	dialog.solo.connect(func(_slot: int, track: int, on: bool) -> void: asked.append(["solo", track, on]))
	_check(dialog._rows.get_child_count() == 9, "the loop and eight layers")
	dialog._rows.get_child(2).get_child(2).pressed.emit()
	dialog._rows.get_child(0).get_child(3).pressed.emit()
	_check(asked == [["mute", 2, false], ["solo", 0, true]], "mute and solo: %s" % [asked])
	loop.slot_solo[1] = 1
	dialog.refresh(loop)
	asked.clear()
	dialog.hide()
	_check(asked == [["solo", 0, false]], "solo ends with the window: %s" % [asked])
	loop.slot_solo[1] = 0
	open.call()
	asked.clear()
	dialog._rows.get_child(1).get_child(3).pressed.emit()
	dialog.hide()
	_check(asked == [["solo", 1, true], ["solo", 1, false]], "closed before the next refresh: %s" % [asked])
	dialog.free()


func _song_menu() -> void:
	var song := preload("res://song.gd").new()
	for slot in 16:
		song.add(slot)
	var menu: AcceptDialog = preload("res://song_menu.gd").new()
	menu.setup(song, func(slot: int) -> String: return "Part %d" % slot)
	root.add_child(menu)
	var open := func() -> void: menu.open(true)
	await _fits("Arrange", menu, open)
	await _press(menu, open, "+ Part 3", menu.changed, [])
	_check(song.entries().back() == [3, 1], "+ Part 3 puts it at the end of the song")
	for k in 20:
		song.arranged.append([k % 16, 1])
	var before := str(song.entries())
	await _scrolls("Arrange", menu, open)
	_check(str(song.entries()) == before, "scrolling leaves the order as it is")
	menu.free()


func _songs_menu() -> void:
	var menu: AcceptDialog = preload("res://songs_menu.gd").new()
	root.add_child(menu)
	var open := func() -> void: menu.open("Mine", false, ["Old"])
	await _fits("Library", menu, open)
	await _scrolls("Library", menu, func() -> void:
		menu.open("Mine", false, range(12).map(func(k: int) -> String: return "Song %d" % k)))
	await _press(menu, open, "Save", menu.save_requested, ["Mine"])
	await _press(menu, open, "Old", menu.open_requested, ["Old"])
	await _press(menu, open, "✕", menu.delete_requested, ["Old"])
	await _press(menu, open, "Export song as WAV …", menu.export_requested, [])
	await _press(menu, open, "Import a song (WAV, MP3) …", menu.import_requested, [])
	menu.free()


func _other_dialogs() -> void:
	var settings: AcceptDialog = preload("res://settings_menu.gd").new()
	settings.setup(preload("res://settings.gd").DEFAULTS.duplicate())
	root.add_child(settings)
	settings.show_mics(["builtin", "x"], ["system default", "A USB microphone with quite a long name, as some of them have"])
	settings.mic_chosen.connect(func(source: String) -> void: settings._settings.mic_source = source)
	settings._mic.item_selected.emit(1)
	settings.refresh()
	_check(settings._mic.selected == 1, "the microphone chosen is shown")
	settings.show_mics(["builtin"], ["system default"])
	_check(settings._mic.selected == 0, "the default is shown while the one chosen is not connected")
	settings.show_mics(["builtin", "x"], ["system default", "A USB microphone with quite a long name, as some of them have"])
	await _fits("Settings", settings, settings.open)
	settings._fold.pressed.emit()
	await _fits("Settings, advanced", settings, settings.open)
	await _scrolls("Settings", settings, settings.open)
	await _press(settings, settings.open, "Delete all parts", settings.delete_all, [])
	await _press(settings, settings.open, "Measure …", settings.measure_delay, [])
	await _press(settings, settings.open, "Restore defaults", settings.restore_defaults, [])
	await _press(settings, settings.open, "Show the welcome tips", settings.show_intro, [])
	await _press(settings, settings.open, "Privacy policy", settings.show_privacy_policy, [])
	await _press(settings, settings.open, "Licenses", settings.show_licenses, [])
	_one_key_at_a_time(settings)
	settings.free()

	var intro: AcceptDialog = preload("res://intro.gd").new()
	intro.setup()
	root.add_child(intro)
	await _fits("Intro", intro, intro.open)
	await _press(intro, intro.open, "Set sound delay …", intro.set_delay, [])
	intro.free()

	var licenses: AcceptDialog = preload("res://licenses_dialog.gd").new()
	licenses.setup()
	root.add_child(licenses)
	await _fits("Licenses", licenses, licenses.open)
	await _scrolls("Licenses", licenses, licenses.open)
	var godot: Node = licenses._list.get_child(0)
	_button(godot, "Godot Engine").pressed.emit()
	_check(godot.get_child(1).text == Engine.get_license_text(), "a tap unfolds the license")
	await _fits("Licenses, unfolded", licenses, licenses.open)
	licenses.free()

	var latency: AcceptDialog = preload("res://latency_dialog.gd").new()
	latency.setup(_guitar)
	root.add_child(latency)
	await _fits("Sound delay", latency, latency.open.bind(true, false))
	await _fits("Sound delay, nobody knows how it is heard", latency, latency.open.bind(false, false))
	await _press(latency, latency.open.bind(false, true), "Measure", latency.start_requested, [])
	_guitar.latency_measured.emit(-1.0, "")
	await _fits("Sound delay, not heard", latency, func() -> void: latency.popup_centered(Vector2i(640, 560)))
	latency.free()

	var trim: ConfirmationDialog = preload("res://trim_dialog.gd").new()
	trim.setup(_guitar, 2, "Riff", 0, 4, 8, 4)
	root.add_child(trim)
	await _fits("Trim", trim, func() -> void: trim.popup_centered_clamped(Vector2i(640, 350), 0.95))
	trim.popup_centered_clamped(Vector2i(640, 350), 0.95)
	_guitar.calls.clear()
	_button(trim, "Apply and play").pressed.emit()
	_check(_guitar.calls == [["trim", 2, 0, 4]], "Apply and play trims: %s" % [_guitar.calls])
	await _fine_cut()

	var tuner: AcceptDialog = preload("res://tuner_dialog.gd").new()
	tuner.setup(_guitar, "banjo")
	root.add_child(tuner)
	await _fits("Tuner", tuner, tuner.open)
	tuner.open()
	for heard in [[82.41, "E2", "In tune"], [108.0, "A2", "Too low"], [150.0, "D3", "Too high"], [329.0, "E4", "In tune"]]:
		for _i in 5:
			_guitar.pitch.emit(heard[0], 0.95)
		_guitar.pitch.emit(heard[0] * 2.0, 0.95)
		_guitar.pitch.emit(200.0, 0.5)
		_check(tuner._string == heard[1] and tuner._advice.text.begins_with(heard[2]), "%s Hz: %s, %s" % [
			heard[0], tuner._string, tuner._advice.text])
	_check(tuner._labels.size() == 6, "an unknown instrument is the guitar")
	for bass in [["bass", 4], ["bass5", 5]]:
		tuner.show_instrument(bass[0])
		_check(tuner._labels.size() == bass[1], "%s has %d strings" % bass)
		for heard in [[41.2, "E1", "In tune"], [53.5, "A1", "Too low"], [98.0, "G2", "In tune"]]:
			for _i in 5:
				_guitar.pitch.emit(heard[0], 0.95)
			_check(tuner._string == heard[1] and tuner._advice.text.begins_with(heard[2]), "%s, %s Hz: %s, %s" % [
				bass[0], heard[0], tuner._string, tuner._advice.text])
	tuner.show_instrument("ukulele")
	for heard in [[392.0, "G4", "In tune", 0], [194.0, "G3", "Too low", 0], [261.63, "C4", "In tune", 1], [333.0, "E4", "Too high", 2], [440.0, "A4", "In tune", 3]]:
		for _i in 5:
			_guitar.pitch.emit(heard[0], 0.95)
		_check(tuner._string == heard[1] and tuner._advice.text.begins_with(heard[2]), "ukulele, %s Hz: %s, %s" % [
			heard[0], tuner._string, tuner._advice.text])
		_check(tuner._labels.map(func(l: Label) -> bool: return l.get_theme_color("font_color").a == 1.0).find(true) == heard[3],
			"the string %s stands out" % heard[1])
	_check(tuner._labels.size() == 4, "the ukulele has four strings")
	_check(tuner.note_name(440.0) == "A4" and tuner.note_name(82.41) == "E2", "notes have their names")
	tuner.free()

	var metronome: Control = preload("res://metronome.gd").new()
	metronome.setup(_guitar, 120.0)
	root.add_child(metronome)
	var chosen := []
	metronome.tempo_chosen.connect(func(bpm: float) -> void: chosen.append(bpm))
	for at in [0, 5000, 5600, 6200, 6800]:
		metronome.tap(at)
	_check(chosen == [100.0], "four taps 0.6 s apart are 100 BPM: %s" % [chosen])
	_guitar.calls.clear()
	metronome.on_groove(96.2, 3, false)
	_check(chosen.size() == 1, "without Auto nothing changes")
	metronome._toggle_auto()
	metronome.on_groove(97.0, 4, false)
	_check(metronome._auto == metronome.Auto.LISTENING and not metronome._clicks, "a guess is silent")
	_check(metronome._heard == "Sounds like 97 BPM, 4/4: keep playing", metronome._heard)
	metronome.on_groove(96.2, 3, true)
	_check(chosen[-1] == 96.2 and metronome._clicks, "Auto takes the tempo heard: %s" % [chosen])
	_check(metronome._heard == "Heard 96 BPM, 3/4? Tap 3/4 to change it", metronome._heard)
	metronome.tap(20000)
	metronome.tap(20500)
	_check(_guitar.calls == [["metronome", false], ["auto", true]] and not metronome._by_ear,
		"tapping ends it: %s" % [_guitar.calls])
	metronome.hide()
	metronome._clicks = false
	_guitar.calls.clear()
	metronome.on_groove(96.2, 3, true)
	metronome.refresh({"slot_bars": [0], "running": false, "bpm": 96.2, "click_bpm": 96.2, "beats_per_bar": 3, "strikes": 0},
		{"beats_per_bar": 3, "bpm": 96.2, "click": true}, false, false, false, false, 0.1)
	_check(_guitar.calls == [["metronome", false]], "a click that joins in too late is turned off: %s" % [_guitar.calls])
	metronome.show()
	var loop := {"slot_bars": [4], "running": false, "bpm": 120.0, "click_bpm": 120.0, "beats_per_bar": 4, "strikes": 0}
	for wanted in [[250, true, "Parts: 60 to 240 BPM"], [240, false, "Play the parts at 240 BPM"]]:
		metronome.refresh(loop, {"beats_per_bar": 4, "bpm": 120.0, "click": true}, true, false, false, false, 0.1)
		metronome._tempo.value = wanted[0]
		metronome.refresh(loop, {"beats_per_bar": 4, "bpm": 120.0, "click": true}, true, false, false, false, 0.1)
		_check(metronome._tempo.value == wanted[0], "the click goes to %d BPM" % wanted[0])
		_check(metronome._take_along.disabled == wanted[1] and metronome._take_along.text == wanted[2],
			"at %d BPM: %s" % [wanted[0], metronome._take_along.text])
	metronome.free()
	_timing_lane()


func _fine_cut() -> void:
	var cut := func(free: bool) -> ConfirmationDialog:
		_guitar.cut.free = free
		_guitar.calls.clear()
		var dialog: ConfirmationDialog = preload("res://fine_cut.gd").new()
		dialog.setup(_guitar, 2, "Riff", _guitar.cut)
		root.add_child(dialog)
		return dialog
	var fine: ConfirmationDialog = cut.call(true)
	var open := func() -> void: fine.popup_centered_clamped(Vector2i(680, 900), 0.95)
	await _fits("Fine cut", fine, open)
	open.call()
	await process_frame
	var x := func(frame: int) -> float: return fine._take.size.x * frame / 20000.0
	fine._drag_take(x.call(2700), 0.0)
	_check([fine._start, fine._end, fine._at_end] == [2500, 10000, false], "the start snaps to a strike: %s" % fine._start)
	fine._drag_take(x.call(9300), 0.0)
	_check([fine._start, fine._end, fine._at_end] == [2500, 9500, true], "the end is nearer: %s" % fine._end)
	_button(fine, "+ 10 ms").pressed.emit()
	_check(fine._end == 9510, "10 ms later: %s" % fine._end)
	fine._drag_close(0.0, 0.1 * fine._close.size.x)
	_check(fine._end == 9450, "the sound pulled to the right: the end is earlier: %s" % fine._end)
	_button(fine, "Start").pressed.emit()
	fine._snap.button_pressed = false
	fine._drag_take(x.call(2700), 0.0)
	_check(absi(fine._start - 2700) < 40, "without snapping it is where the finger is: %s" % fine._start)
	fine._move_to(9400)
	_check(absi(fine._start - 2700) < 40, "a loop too short is not taken: %s" % fine._start)
	_button(fine, "▶ Play seam").pressed.emit()
	_button(fine, "Apply and play").pressed.emit()
	_check(_guitar.calls == [["seam", 2, fine._start, 9450], ["cut", 2, fine._start, 9450, 7]], "%s" % [_guitar.calls])

	fine = cut.call(false)
	var whole := fine
	await _fits("Fine cut in whole bars", fine, func() -> void: whole.popup_centered_clamped(Vector2i(680, 900), 0.95))
	fine.popup_centered_clamped(Vector2i(680, 900), 0.95)
	await process_frame
	fine._move_to(2510)
	_check([fine._start, fine._end] == [2510, 10510], "whole bars: the end comes along: %s %s" % [fine._start, fine._end])
	_button(fine, "End").pressed.emit()
	_button(fine, "− 1 bar").pressed.emit()
	_check([fine._start, fine._end] == [2510, 8510], "the end moves by a bar: %s %s" % [fine._start, fine._end])
	fine._drag_take(fine._take.size.x * 10400 / 20000.0, 1.0)
	_check([fine._start, fine._end] == [2510, 10510], "dragged, it takes the nearest bar: %s %s" % [fine._start, fine._end])
	fine._drag_close(0.0, 0.1 * fine._close.size.x)
	_check([fine._start, fine._end] == [2450, 10450], "pulled closely, the loop comes along: %s %s" % [fine._start, fine._end])
	fine._drag_close(0.0, -0.1 * fine._close.size.x)
	_button(fine, "Start").pressed.emit()
	fine._move_to(-5)
	_check(fine._start == 2510, "nothing before the take: %s" % fine._start)
	var ok: Button = fine.get_ok_button()
	fine._move_to(13000)
	_check(fine._end == 21000 and not ok.disabled, "whole bars may end after the take: %s" % fine._end)
	_guitar.gone = true
	fine._show()
	_check(ok.disabled, "the take is gone")
	_guitar.gone = false
	fine._show()
	_check(not ok.disabled, "a cut that can be played can be applied")
	fine.canceled.emit()
	await process_frame

	fine = cut.call(true)
	fine.popup_centered_clamped(Vector2i(680, 900), 0.95)
	for at in [[100, 0, 400], [10000, 9700, 10300], [19900, 19600, 20000]]:
		fine._start = at[0]
		_guitar.waved = []
		fine._close.queue_redraw()
		await process_frame
		await process_frame
		var points := int(fine._close.size.x * (at[2] - at[1]) / 600.0)
		_check(_guitar.waved == [at[1], at[2], points], "the sound around %d keeps its scale: %s" % [at[0], _guitar.waved])
	fine.canceled.emit()
	await process_frame


## Strikes as players play them, at 120 BPM.
func _timing_lane() -> void:
	var played := func(strikes: Array, offbeats := []) -> Control:
		var lane: Control = preload("res://timing_lane.gd").new()
		for i in strikes.size():
			lane.strike(strikes[i], false, 500.0)
			if i < offbeats.size():
				lane.strike(offbeats[i], true, 500.0)
		return lane
	var scatter := [4, -9, 6, 12, -5, -12, 8, -3, 10, -7, 2, -11]
	for case in [
		[scatter, "Steady, on the beat"],
		[scatter.map(func(ms: int) -> int: return ms + 30), "Steady, laid back: 3# ms behind the beat"],
		[scatter.map(func(ms: int) -> int: return ms - 30), "Steady, pushing: #"],
		[scatter.map(func(ms: int) -> int: return ms * 5), "Uneven, "],
		[range(12).map(func(i: int) -> int: return scatter[i] + 6 * i), "Slowing down"],
		[range(12).map(func(i: int) -> int: return scatter[i] - 6 * i), "Speeding up"],
		[[0, 0, 0], "Play along"],
	]:
		var lane: Control = played.call(case[0])
		_check(lane.verdict().begins_with(case[1].get_slice("#", 0)), "%s: %s" % [case[1], lane.verdict()])
		lane.free()
	var lane: Control = played.call(scatter.map(func(ms: int) -> int: return ms + 30),
		scatter.map(func(ms: int) -> int: return ms + 70))
	_check(lane.strike(33.0, false, 500.0) == lane.IN_TIME, "late as always is in time")
	_check(lane.strike(0.0, false, 500.0) == lane.BESIDE, "on the beat is early for this player")
	_check(lane.strike(-60.0, false, 500.0) == lane.FAR, "far beside")
	_check(lane.strike(75.0, true, 500.0) == lane.IN_TIME, "the eighths swing as they did")
	_check(lane.strike(115.0, true, 500.0).a < 0.5, "between the eighths nothing is judged")
	lane.free()
	lane = preload("res://timing_lane.gd").new()
	for ms in scatter:
		lane.strike(ms + 30.0, true, 500.0)
	_check(lane.verdict().begins_with("Steady, laid back") and lane.verdict().ends_with("behind the offbeat"),
		"only offbeats: " + lane.verdict())
	lane.clear()
	for i in lane.ENOUGH:
		_check(lane.verdict() == lane.WAITING, "too few offbeats: %d" % i)
		lane.strike(30.0, true, 500.0)
	_check(lane.verdict() == "Steady, laid back: 30 ms behind the offbeat", "enough offbeats: " + lane.verdict())
	lane.free()
	lane = preload("res://timing_lane.gd").new()
	for k in 60:
		var eighths := roundi(k * 510.0 / 250.0)
		lane.strike(k * 510.0 - eighths * 250.0, eighths % 2 == 1, 500.0)
		_check(k % 50 < 12 or lane.verdict().begins_with("Slowing down") or lane._shown().size() < 8,
			"always slower, strike %d: %s" % [k, lane.verdict()])
	lane.advance(4.0, 0.1)
	_check(lane._marks.is_empty(), "marks go after four bars")
	lane.advance(0.0, 7.0)
	_check(lane.verdict() == lane.WAITING, "after a pause it starts anew")
	lane.free()


func _one_key_at_a_time(settings: AcceptDialog) -> void:
	var buttons := preload("res://pedal.gd").ACTIONS.keys().map(func(a: String) -> Button: return settings._controls[a])
	buttons[0].pressed.emit()
	buttons[1].pressed.emit()
	var waiting := buttons.map(func(b: Button) -> bool: return b.is_processing_input())
	_check(waiting == [false, true, false, false], "only the key tapped last waits: %s" % [waiting])


func _copying() -> void:
	var exporter := preload("res://exporter.gd")
	var from := OS.get_user_data_dir().path_join("ui_test_from.bin")
	var to := OS.get_user_data_dir().path_join("ui_test_to.bin")
	var bytes := PackedByteArray()
	bytes.resize(exporter.COPY_BYTES + 7)
	bytes.fill(42)
	var file := FileAccess.open(from, FileAccess.WRITE)
	file.store_buffer(bytes)
	file.close()
	_check(exporter.copy(from, to) == "", "a file is copied")
	_check(FileAccess.get_file_as_bytes(to) == bytes, "the copy is the same")
	_check(exporter.copy(from, to.path_join("nowhere")) != "", "a copy that can't be written is an error")
	_check(exporter.copy(from + ".missing", to) != "", "a missing source is an error")
	_check(FileAccess.get_file_as_bytes(to) == bytes, "a failed copy leaves the file that was there")
	bytes.fill(7)
	file = FileAccess.open(from, FileAccess.WRITE)
	file.store_buffer(bytes)
	file.close()
	_check(exporter.copy(from, to) == "", "a file is replaced")
	_check(FileAccess.get_file_as_bytes(to) == bytes, "the new file is there")
	_check(not FileAccess.file_exists(to + ".saving"), "nothing else is left behind")
	var mine := FileAccess.open(to + ".saving", FileAccess.WRITE)
	mine.store_string("mine")
	mine.close()
	_check(exporter.copy(from, to) == "", "a file is replaced beside a file of that name")
	_check(FileAccess.get_file_as_string(to + ".saving") == "mine", "a file of the player's stays as it was")
	_check(not FileAccess.file_exists(to + ".saving2"), "nothing else is left behind then either")
	for path in [from, to, to + ".saving"]:
		DirAccess.remove_absolute(path)


## The arrangement on disk and the loops may differ, e.g. when the app was stopped between writing the two.
func _loading_a_song() -> void:
	var song := preload("res://song.gd").new()
	song.begin_loading({"order": [2, 5, 0], "song": [[5, 2], [2, 1]]}, "Old", [0, 1, 2])
	for slot in [0, 1]:
		song.loaded(slot)
		_check(song.is_loading(), "a loop is still on its way")
	song.loaded(2)
	_check(not song.is_loading(), "the song is there without the loop it doesn't have")
	_check(song.order == [2, 0, 1], "a loop the order doesn't know comes last: %s" % [song.order])
	_check(song.entries() == [[2, 1]], "only parts with a loop play: %s" % [song.entries()])


func _failed_saves() -> void:
	var song := preload("res://song.gd").new()
	var library := BrokenLibrary.new(_guitar, song)
	song.add(0)
	library.save_session()
	_check(library.marks.is_empty(), "a failed save keeps the last session: %s" % [library.marks])
	song.clear()
	library.save_session()
	_check(library.marks == [false], "an empty session is not restored: %s" % [library.marks])

	var importer: Node = preload("res://importer.gd").new()
	root.add_child(importer)
	importer.setup(_guitar, library, {})
	importer._dialog._song = SONG.duplicate(true)
	var name := "ui_test %d" % OS.get_process_id()
	var folder := library.songs_dir().path_join(name)
	DirAccess.make_dir_recursive_absolute(folder)
	FileAccess.open(folder.path_join("song.json"), FileAccess.WRITE).close()
	var saved := []
	importer.saved.connect(func(n: String) -> void: saved.append(n))
	_guitar.calls.clear()
	importer._save(name, func(_dir: String, _name: String) -> Dictionary:
		return {"error": "", "song": PackedInt32Array([0, 2])})
	await process_frame
	_check(importer._dialog.visible and importer._dialog._problem.visible, "the review is open again, with the error")
	_check(saved.is_empty() and _guitar.calls.is_empty(), "the import goes on: %s %s" % [saved, _guitar.calls])
	_check(not DirAccess.dir_exists_absolute(folder), "no song without its arrangement stays")
	importer.free()


## The looper's buttons on the main screen, built without the rest of it: that would start the app.
func _looper_buttons() -> void:
	var main: Control = preload("res://main.gd").new()
	main.guitar = _guitar
	main._slot_names = PackedStringArray(["Verse", "Chorus"])
	main._loop = {"playing": 1, "undo": 0, "redo": 1, "slot_bars": PackedInt32Array([4, 8])}
	var pedal := VBoxContainer.new()
	pedal.size.x = SCREEN.x - 124
	root.add_child(pedal)
	main._build_looper(pedal)
	main._show_buttons()
	await process_frame
	await process_frame
	_check(pedal.size.x <= SCREEN.x - 124, "the looper's rows fit the pedal: %s" % pedal.size.x)
	var top := _button(pedal, "Edit Chorus").global_position.y
	var expected := {
		"↻ Retake": ["retake", 1], "✕ Delete": ["clear", "Chorus"], "↶ Undo": ["undo"], "↷": ["redo"],
		"● Record": ["take"], "+ Layer": ["layer"], "■ Stop": ["stop", ""],
	}
	for text in expected:
		var button := _button(pedal, text)
		_guitar.calls.clear()
		if button != null:
			button.pressed.emit()
		_check(_guitar.calls == [expected[text]], "%s asks for %s: %s" % [text, expected[text], _guitar.calls])
	for text in ["↻ Retake", "✕ Delete", "↶ Undo", "↷"]:
		_check(_button(pedal, text).global_position.y == top, "%s is in one row with Edit" % text)
	var positions := [main._controls.record.position.x, main._controls.layer.position.x, main._controls.play.position.x]
	main._loop.slot_layers = PackedInt32Array([0, _guitar.max_layers()])
	main._show_buttons()
	_guitar.calls.clear()
	_button(pedal, "+ Layer").pressed.emit()
	_check(_guitar.calls.is_empty() and main._msg.text.contains("8 layers"), "a full part takes no more layers: " + main._msg.text)
	_check(main._controls.layer.modulate.a < 1.0, "and + Layer looks like it")
	main._loop.erase("slot_layers")
	main._show_buttons()
	main._choices.show()
	_button(pedal, "+ Layer").pressed.emit()
	main._show_buttons()
	_check(main._choices.visible, "the cuts stay while no layer is recorded")
	main._loop = {"playing": 1, "layering": true, "slot_bars": PackedInt32Array([4, 8])}
	main._show_buttons()
	_check(_button(pedal, "■ Done") == main._controls.layer and main._controls.record.disabled, "a layer is ended before anything else")
	_check(not main._choices.visible, "no other cut while a layer is recorded")
	main._loop = {"playing": -1, "fading": true}
	main._show_buttons()
	await process_frame
	await process_frame
	_check(main._controls.layer.visible and main._controls.layer.modulate.a < 1.0, "the middle pedal keeps its place")
	_guitar.calls.clear()
	main._controls.layer.pressed.emit()
	_check(_guitar.calls.is_empty() and main._msg.text.contains("play one first"), "it says what is missing: " + main._msg.text)
	_check(positions == [main._controls.record.position.x, main._controls.layer.position.x, main._controls.play.position.x],
		"transport positions stay fixed")
	_check(_button(pedal, "■ Stop") != null, "a part fading out can be stopped")
	for missing in [["retake", "play one first"], ["delete_part", "play one first"], ["undo", "nothing to undo"], ["redo", "nothing to redo"]]:
		var b: Button = main._controls[missing[0]]
		_guitar.calls.clear()
		b.pressed.emit()
		_check(_guitar.calls.is_empty() and main._msg.text.contains(missing[1]), "%s says what is missing: %s" % [missing[0], main._msg.text])
		_check(b.modulate.a < 1.0, "%s looks like it" % missing[0])
	main._on_loop_event("queued", 1, 0, "")
	main._on_loop_event("playing", 1, 0, "")
	_check(main._msg.text == "Playing. Tap ■ to stop.", "the queued hint clears on playback")
	main._message("Saved")
	main._on_loop_event("playing", 0, 0, "")
	_check(main._msg.text == "Saved", "playback leaves unrelated messages alone")
	main._loop = {"playing": -1}
	main._show_buttons()
	for locale: String in ["en"] + Array(TranslationServer.get_loaded_locales()):
		TranslationServer.set_locale(locale)
		await process_frame
		await process_frame
		for b: Button in [main._controls.record, main._controls.layer, main._controls.play]:
			var font := b.get_theme_font("font")
			var fs := b.get_theme_font_size("font_size")
			var width := font.get_string_size(b.tr(b.text), HORIZONTAL_ALIGNMENT_LEFT, -1, fs).x
			var padding := b.get_theme_stylebox("normal").get_minimum_size().x
			_check(width + padding <= b.size.x, "%s: %s fits its pedal" % [locale, b.tr(b.text)])
	TranslationServer.set_locale("en")
	var queued := {"slot_bars": PackedInt32Array([1, 16]), "queued": 1}
	main._parts.refresh(queued, ["Verse", "Chorus"], 0.0)
	var next: Button = main._parts._part_buttons[1]
	var bright := next.get_theme_stylebox("normal") as StyleBoxFlat
	_check(next.text.begins_with("▶"), "the queued part is marked even without colour")
	main._parts.refresh(queued, ["Verse", "Chorus"], 0.75)
	var dim := next.get_theme_stylebox("normal") as StyleBoxFlat
	_check(bright.bg_color == dim.bg_color and bright.border_color != dim.border_color, "only the border blinks")
	main._parts.refresh({"slot_bars": PackedInt32Array([1, 16])}, ["Verse", "A part with quite a long name"], 0.0)
	_check(main._parts._part_buttons[0].text == "Verse\n1 bar", "a part shows its length: %s" % main._parts._part_buttons[0].text)
	var full := PackedInt32Array()
	full.resize(16)
	full.fill(16)
	var names := PackedStringArray()
	for i in 16:
		names.append("A part with a long name %d" % i)
	main._parts.refresh({"slot_bars": full}, names, 0.0)
	await process_frame
	await process_frame
	_check(pedal.size.x <= SCREEN.x - 124, "16 parts of long names fit the pedal: %s" % pedal.size.x)
	var last: Button = main._parts._part_buttons[15]
	_check(last.visible and last.position.y == 3 * (last.size.y + 8), "16 parts are 4 rows: %s" % last.position)
	full.append(1)
	names.append("Extra")
	main._parts.refresh({"slot_bars": full}, names, 0.0)
	_check(main._parts._part_buttons.size() == full.size(), "the engine sets capacity, not the palette")
	pedal.free()
	for unused in main.get_property_list():
		var value: Variant = main.get(unused.name) if unused.usage & PROPERTY_USAGE_SCRIPT_VARIABLE else null
		if is_instance_valid(value) and value is Node and value != _guitar and value.get_parent() == null:
			value.free()
	main.free()


# --- What the checks are made of --------------------------------------------------------------------------

func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("FAILED: ", what)


## Opens `dialog` twice: the first time, its texts were never laid out before.
func _fits(what: String, dialog: AcceptDialog, open: Callable) -> void:
	for locale: String in ["en"] + Array(TranslationServer.get_loaded_locales()):
		TranslationServer.set_locale(locale)
		for time in ["first", "second"]:
			open.call()
			for frame in 3:
				await process_frame
			var shown := "%s (%s, the %s time)" % [what, locale, time]
			var place := Rect2i(dialog.position, dialog.size)
			_check(Rect2i(Vector2i.ZERO, SCREEN).encloses(place), "%s fits: %s" % [shown, place])
			var ok := dialog.get_ok_button().get_global_rect()
			_check(Rect2(Vector2.ZERO, dialog.size).encloses(ok), "%s shows its buttons: %s" % [shown, ok])
			for page: ScrollContainer in dialog.find_children("*", "ScrollContainer", true, false):
				_check(not page.get_h_scroll_bar().visible, "%s is not too wide: %s" % [shown, _widest(page)])
			dialog.hide()
			await process_frame
	TranslationServer.set_locale("en")


## A finger that pulls a button of the list up scrolls the list, and doesn't press the button.
func _scrolls(what: String, dialog: AcceptDialog, open: Callable) -> void:
	open.call()
	for frame in 3:
		await process_frame
	var page: ScrollContainer = dialog.find_children("*", "ScrollContainer", true, false)[0]
	var seen := page.get_global_rect()
	var buttons := page.find_children("*", "Button", true, false).filter(func(b: Button) -> bool:
		return b.is_visible_in_tree() and not b is OptionButton and seen.encloses(b.get_global_rect()))
	_check(page.get_v_scroll_bar().visible and not buttons.is_empty(), what + " has something to scroll")
	if buttons.is_empty():
		return
	var pressed := []
	for b: Button in buttons:
		b.pressed.connect(func() -> void: pressed.append(b.text))
	Input.emulate_touch_from_mouse = true # else there is no finger to scroll with
	var at := Vector2(dialog.position) + (buttons.back() as Button).get_global_rect().get_center()
	for step in 8:
		var event: InputEventMouse
		if step in [1, 7]:
			event = InputEventMouseButton.new()
			event.button_index = MOUSE_BUTTON_LEFT
			event.pressed = step == 1
		else:
			event = InputEventMouseMotion.new()
			event.relative = Vector2(0, -30 if step > 1 else 0)
			at += event.relative
		event.button_mask = MOUSE_BUTTON_MASK_LEFT if step in range(1, 7) else 0
		event.position = at
		event.global_position = at
		root.push_input(event, true)
		await process_frame
	Input.emulate_touch_from_mouse = false
	_check(page.scroll_vertical > 60, "%s scrolls by finger: %d" % [what, page.scroll_vertical])
	_check(pressed.is_empty(), "%s: scrolling presses nothing: %s" % [what, pressed])
	dialog.hide()
	await process_frame


## The rows of `page` that need more than its width.
func _widest(page: ScrollContainer) -> Array:
	var room := page.size.x - page.get_v_scroll_bar().size.x
	var rows := page.find_children("*", "Container", true, false).filter(func(row: Container) -> bool:
		return row.is_visible_in_tree() and row.get_combined_minimum_size().x > room)
	return rows.map(func(row: Container) -> Array:
		return [row.get_combined_minimum_size().x, row.get_children().map(func(c: Node) -> String: return tr(str(c.get("text"))))])


## Opens `dialog`, presses the button `text`, and wants `answer` with exactly `values`.
func _press(dialog: Window, open: Callable, text: String, answer: Signal, values: Array) -> void:
	open.call()
	await process_frame
	var heard := []
	var hear := func(...args: Array) -> void: heard.append(args)
	answer.connect(hear)
	var button := _button(dialog, text)
	if button != null and not button.disabled:
		button.pressed.emit()
	answer.disconnect(hear)
	_check(heard == [values], "\"%s\" sends %s%s: %s" % [text, answer.get_name(), values, heard])
	dialog.hide()
	await process_frame


## The visible button that says `text`, also among the ones a dialog brings along; `null` without one.
func _button(parent: Node, text: String) -> Button:
	for child in parent.get_children(true):
		if child.is_queued_for_deletion() or (child is CanvasItem and not child.visible):
			continue
		if child is Button and child.text == text:
			return child
		var found := _button(child, text)
		if found != null:
			return found
	return null
