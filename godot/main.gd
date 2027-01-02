extends Control
## A flower that moves with the sound (flower.gdshader) above a pedal with the looper: two big buttons
## (● record; ▶ song, ■ stop while a loop plays), one button per recorded part (tap: play it next; hold:
## edit it) and a row of tools: tuner, metronome, fretboard, effects. Everything else is under ⚙, saved in settings.cfg, with
## "back to default".
## The record button listens: tap, play, tap again whenever; the app finds the loop and plays it on in time.
## + Layer adds what is played to the part that plays, pass after pass, until it is tapped again.

const RECORD_AUDIO := "android.permission.RECORD_AUDIO"
const HEADER_HEIGHT := 68
## Narrow enough for both switches beside the longest names.
const HEADER_FONT := 18
const HEADER_GAP := 5
const SWITCH_WIDTH := 50
const CLIPS := "The input clips: move the phone a bit away from the guitar."
## So long after the last time the input clipped, the hint goes.
const CLIPS_S := 5.0
const HEADER_COLOR := Color(0.01, 0.17, 0.18)
## Between the pedal and the edge of the screen, and between the pedal's edge and its controls.
const PEDAL_MARGIN := 16
const PEDAL_PAD := 20
## The flower's colour: idle and while recording.
const IDLE := Color(0.03, 0.4, 0.41)
const RECORDING := Color(0.9, 0.15, 0.1)
const Ui = preload("res://ui.gd")
const DelayWatch = preload("res://delay_watch.gd")
const Dropouts = preload("res://dropouts.gd")
const Settings = preload("res://settings.gd")
const Song = preload("res://song.gd")
const Library = preload("res://library.gd")
const Parts = preload("res://parts.gd")
const PRIVACY_URL := "https://github.com/marcomq/groovetrace/blob/main/PRIVACY.md"
const SLOT_COLORS = Parts.SLOT_COLORS
## How long a loop fades out with "Fade out on Stop".
const FADE_OUT_S := 4.0
const DELAY_CHANGED := "The sound delay has changed, as it happens over Bluetooth.\nMeasure it again to stay in time."
## Marks a route whose microphone runs in the later mode.
const RELAXED := " | relaxed"
const STOPPED := "Stopped. ● for a new part, ▶ for the song."
const CHANGING := "Changing the parts …"
const MICS := {"builtin": "built-in", "back": "built-in, back", "usb": "USB", "headset": "headset"}
@onready var guitar: Node = $Guitar
@onready var visual: ColorRect = $Visual
var _settings := Settings.DEFAULTS.duplicate()
var _knobs := {}
## The measured latency in ms for each `_route`: what plays, and which microphone hears it.
var _latency := {}
## The devices in use, and `RELAXED` while the microphone runs in the later mode.
var _route := ""
var _devices := ""
## The route the first + Layer asked to measure for: it asks once, then it does without.
var _asked_route := ""
## The one it was only hinted for, as nobody can tell whether these are headphones.
var _hinted_route := ""
var _mic_sources := PackedStringArray()
var _mic_check := 0.0
var _dirty := false
var _save_in := 0.0
## Seconds until the loops are kept as the session, after a part or the song changed; below 0 nothing waits.
var _session_in := -1.0
var _info: Label
var _audio_hint: Label
var _measure_button: Button
var _dial := preload("res://dial.gd").new()
var _tint := IDLE
var _lamp: Panel
var _analyzer := preload("res://analyzer.gd").new()
var _loop := {}
var _slot_names := PackedStringArray()
var _names_in := 0.0
var _parts := Parts.new()
var _controls := preload("res://looper_panel.gd").new()
var _take := ""
var _blink := 0.0
enum Notice { OTHER, STOPPED, QUEUED, DELAY_CHANGED, DELETED }
var _notice := Notice.OTHER
var _msg: Label
var _choices: HBoxContainer
## The part `_choices` are for.
var _choices_slot := -1
## The part whose fine cut opens as soon as the engine has it, -1 for none.
var _cut_slot := -1
## The tempo and pitch all parts get once it is quiet, 0 BPM for none; then `_resume` goes on with what played.
var _new_bpm := 0
var _new_semitones := 0
var _resume := Callable()
var _song := Song.new()
var _library: Library
var _song_label: Label
@onready var _part_menu := preload("res://part_menu.gd").new()
var _layers_dialog := preload("res://layers_dialog.gd").new()
var _song_menu := preload("res://song_menu.gd").new()
var _songs_menu := preload("res://songs_menu.gd").new()
var _settings_menu := preload("res://settings_menu.gd").new()
var _intro := preload("res://intro.gd").new()
var _licenses := preload("res://licenses_dialog.gd").new()
var _latency_dialog := preload("res://latency_dialog.gd").new()
@onready var _tuner := preload("res://tuner_dialog.gd").new()
@onready var _metronome := preload("res://metronome.gd").new()
var _metronome_button: Button
var _exporter := preload("res://exporter.gd").new()
var _importer := preload("res://importer.gd").new()
var _pedal := preload("res://pedal.gd").new()
var _effects := preload("res://effects.gd").new()
@onready var _fretboard := preload("res://fretboard.gd").new()
var _fretboard_button: Button
var _song_key := preload("res://song_key.gd").new()
var _effects_switch: Button
var _click_switch: Button
var _fretboard_open := false
var _top: Control
var _confirm: ConfirmationDialog
var _confirmed := Callable()
## What to say while the loops of an opened song come in; empty once something new is recorded.
var _opened := ""
var _clipped := 0
var _clip_check := 0.0
var _clips_for := 0.0
## What the hint about clipping stands in place of.
var _info_before := ""
var _mic_breaks := Vector2i.ZERO
var _dropouts := Dropouts.new()
## Dropouts since the audio started: each new one goes to the log.
var _breaks := 0
var _delay_watch := DelayWatch.new()
## The pedal scrolls once its content is taller than the screen (all parts, metronome open).
var _pedal_scroll: ScrollContainer
var _pedal_body: VBoxContainer
## Height of the camera at the top of the screen, which nothing may lie under.
var _camera := 0.0


func _ready() -> void:
	_find_kanji()
	_fit_window()
	var first_start := not FileAccess.file_exists(Settings.SETTINGS_PATH)
	Settings.restore(_settings, _knobs, _latency, _delay_watch.reported)
	_settings.buffer_frames = maxi(_settings.buffer_frames, Dropouts.SMALLEST)
	guitar.set_mic_source(_settings.mic_source)
	guitar.set_buffer_frames(_settings.buffer_frames)
	guitar.set_mic_relaxed(_settings.mic_relaxed)
	_library = Library.new(guitar, _song)
	visual.material.set_shader_parameter("dots", _random_dots())
	_build_ui()
	if first_start:
		_intro.open()
	guitar.started.connect(_on_started)
	guitar.failed.connect(func(msg: String) -> void:
		printerr("guitar_pal: ", msg)
		_show_info(tr("Error: %s") % msg)
		if "microphone: " in msg and _settings.mic_source != Settings.DEFAULTS.mic_source:
			_give_up_mic()
			guitar.start.call_deferred())
	guitar.loop_event.connect(_on_loop_event)
	guitar.take_event.connect(_on_take_event)
	if OS.get_name() == "Android":
		_halve_flower()
		get_tree().on_request_permissions_result.connect(_on_permission_result)
		if OS.request_permission(RECORD_AUDIO):
			guitar.start()
	else:
		guitar.start()


## By itself Godot takes a font on macOS that lacks them.
func _find_kanji() -> void:
	if OS.get_name() == "macOS" and TranslationServer.get_locale().begins_with("ja"):
		var japanese := SystemFont.new()
		japanese.font_names = ["Hiragino Sans"]
		ThemeDB.fallback_font.fallbacks = [japanese]


## What the flower's shader makes its noise of.
func _random_dots() -> ImageTexture:
	const SIZE := 64
	var random := RandomNumberGenerator.new()
	random.seed = 1
	var image := Image.create(SIZE, SIZE, false, Image.FORMAT_RH)
	for y in SIZE:
		for x in SIZE:
			image.set_pixel(x, y, Color(random.randf(), 0.0, 0.0))
	return ImageTexture.create_from_image(image)


## Draws the flower at half the screen's resolution: at the full one a phone takes 80 ms for each picture of it.
func _halve_flower() -> void:
	var half := SubViewport.new()
	var fit := func() -> void: half.size = get_window().size / 2
	fit.call()
	get_window().size_changed.connect(fit)
	add_child(half)
	visual.reparent(half)
	var picture := TextureRect.new()
	picture.texture = half.get_texture()
	picture.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	picture.mouse_filter = Control.MOUSE_FILTER_IGNORE
	picture.set_anchors_preset(Control.PRESET_FULL_RECT)
	add_child(picture)
	move_child(picture, 0)


func _process(delta: float) -> void:
	var mat := visual.material as ShaderMaterial
	_analyzer.update(guitar, mat, delta)
	var on := Color(0.35, 1.0, 0.55) if guitar.is_running() else Color(0.2, 0.2, 0.2)
	var lamp := _lamp.get_theme_stylebox("panel") as StyleBoxFlat
	if lamp.bg_color != on:
		lamp.bg_color = on
	_loop = guitar.loop_state()
	_song_key.apply(_loop)
	_add_heard_beat()
	_retime_when_quiet()
	if _layers_dialog.visible:
		_layers_dialog.refresh(_loop)
	_show_fine_cut()
	_metronome.refresh(_loop, _settings, _tuner.visible or _latency_dialog.visible, _is_busy() or _sounds(),
		_route in _latency, _take != "" or _is_layering(), delta)
	_show_dial(mat, delta)
	_show_fretboard()
	_blink = fmod(_blink + delta * 2.0, 1.0)
	_names_in -= delta
	if _names_in <= 0.0:
		_names_in = 0.25
		var names: PackedStringArray = guitar.slot_names()
		if names != _slot_names:
			_slot_names = names
			_show_song()
	var breaks: Vector2i = guitar.mic_breaks()
	if breaks != _mic_breaks:
		_mic_breaks = breaks
		print("guitar_pal: microphone interrupted: %d gaps, %d skips" % [breaks.x, breaks.y])
	_check_dropouts(delta)
	_check_mic_mode()
	_check_delay(delta)
	if _clips_for > 0.0:
		_clips_for -= delta
		if _clips_for <= 0.0:
			_show_info(_info_before)
	_clip_check -= delta
	if _latency_dialog.is_measuring():
		_clipped = guitar.input_clipped() # its own tones, not the guitar
	elif _clip_check <= 0.0:
		_clip_check = 1.0
		var clipped: int = guitar.input_clipped()
		if clipped > _clipped:
			if _clips_for <= 0.0:
				_info_before = _info.text
			_show_info(CLIPS)
			_clips_for = CLIPS_S
		_clipped = clipped
	_mic_check -= delta
	if _mic_check <= 0.0:
		_mic_check = 2.0
		# On desktop, looking for microphones may open each of them: only at a start and for the settings.
		if OS.get_name() == "Android":
			_find_mics()
		_use_mic()
	if _dirty:
		_save_in -= delta
		if _save_in <= 0.0:
			_save_settings()
	if _session_in >= 0.0:
		_session_in -= delta
		if _session_in < 0.0:
			if _is_busy():
				_session_in = 1.0
			else:
				_save_session()
	_parts.refresh(_loop, _slot_names, _blink)
	_show_audio_buttons()
	_show_buttons()
	_fit_pedal()


func _is_busy() -> bool:
	return _take != "" or _song.is_loading() or _is_layering()


func _is_layering() -> bool:
	return _loop.get("layering", false)


## Godot opens the microphone itself once the permission is granted. Some phones feed only one recording, and ours
## would stay silent. `AudioServer` closes only what it has opened, so it is made to take that one over first.
func _release_godot_mic() -> void:
	ProjectSettings.set_setting("audio/driver/enable_input", true)
	AudioServer.set_input_device_active(true)
	AudioServer.set_input_device_active(false)
	ProjectSettings.set_setting("audio/driver/enable_input", false)


func _on_permission_result(permission: String, granted: bool) -> void:
	if permission == RECORD_AUDIO:
		if granted:
			_release_godot_mic()
			guitar.start()
		else:
			_show_info("Microphone off.")


# --- Settings ---------------------------------------------------------------------------------------------

func _save_settings() -> void:
	_dirty = false
	Settings.save(_settings, _effects.values(), _latency, _delay_watch.reported)


func _changed() -> void:
	_dirty = true
	_save_in = 1.0


## Kept right away, not only when the app is left: it may be stopped without being told.
func _session_changed() -> void:
	_session_in = 1.0


func _put(key: String, value: Variant) -> void:
	_settings[key] = value
	_changed()
	_apply_settings()


## Hands the settings to the engine.
func _apply_settings() -> void:
	var take := {}
	for key in ["quantize", "repeats", "beats_per_bar", "min_bpm", "max_bpm", "take_minutes"]:
		take[key] = _settings[key]
	guitar.take_settings(take)
	guitar.set_knob("monitor", 1.0 if _settings.monitor else 0.0)
	guitar.click(_settings.click)
	guitar.set_knob("click_volume", _settings.click_volume)
	guitar.set_knob("click_accent", 1.0 if _settings.click_accent else 0.0)
	_click_switch.queue_redraw()
	guitar.stop_fade(FADE_OUT_S if _settings.fade_out else 0.0)


func _restore_defaults() -> void:
	_settings.merge(Settings.DEFAULTS, true)
	guitar.set_buffer_frames(_settings.buffer_frames)
	guitar.set_mic_relaxed(_settings.mic_relaxed)
	_effects.restore_defaults()
	_fretboard.show_instrument(_settings.instrument)
	_tuner.show_instrument(_settings.instrument)
	_settings_menu.refresh()
	_apply_settings()
	_save_settings()
	_use_mic()


# --- Microphone and latency -------------------------------------------------------------------------------

func _find_mics() -> void:
	_mic_sources = guitar.mic_sources()
	var names := PackedStringArray()
	for source in _mic_sources:
		names.append(_mic_name(source))
	_settings_menu.show_mics(_mic_sources, names)


## On desktop a microphone goes by its device name, and "builtin" is the one chosen in the system.
func _mic_name(source: String) -> String:
	if source == "builtin" and not "back" in _mic_sources and OS.get_name() != "Android":
		return tr("system default")
	return tr(MICS.get(source, source))


## Goes on to the next connected microphone.
func _choose_mic(source: String) -> void:
	_put("mic_source", source)
	if _is_busy():
		_message("The microphone changes once the recording is done.")
	_use_mic()


## The microphone chosen can't be used: back to the default, and not tried again.
func _give_up_mic() -> void:
	_message(tr("The microphone \"%s\" can't be used.") % _mic_name(_settings.mic_source))
	_settings.mic_source = Settings.DEFAULTS.mic_source
	guitar.set_mic_source(_settings.mic_source)
	_settings_menu.refresh()
	_changed()


## Starts the audio again when the microphone chosen is connected but not the one in use.
func _use_mic() -> void:
	if not guitar.is_running() or _is_busy() or guitar.mic_source() == _settings.mic_source \
			or not _settings.mic_source in _mic_sources:
		return
	if not _library.save_session():
		_message("The microphone stays: the parts could not be saved.")
		_put("mic_source", guitar.mic_source())
		return
	guitar.set_mic_source(_settings.mic_source)
	guitar.start()


## A phone too slow for the buffer in use gets a larger one, from the next start of the audio on: now it would
## interrupt the player. 0 frames: the platform chooses, and looks after it.
func _check_dropouts(delta: float) -> void:
	var count: int = guitar.output_breaks()
	if count > _breaks:
		print("guitar_pal: %s dropout, %d since the audio started, playing: %s" \
			% [Time.get_time_string_from_system(), count, _sounds()])
	_breaks = count
	var too_many := _dropouts.update(count, delta)
	var frames: int = guitar.buffer_frames()
	var larger := Dropouts.larger(frames, _settings.buffer_frames)
	if not too_many or larger == 0:
		return
	_settings.buffer_frames = larger
	_changed()
	guitar.set_buffer_frames(_settings.buffer_frames)
	print("guitar_pal: %d dropouts, %d frames from the next start on" % [count, _settings.buffer_frames])
	_message("The sound drops out: this device needs a larger buffer.\nClose the app and open it again, then measure the sound delay.")


## A microphone that lost samples goes on in a mode that is later, which has a delay of its own. This phone starts in it
## from now on, until the defaults are restored: losing samples comes back.
func _check_mic_mode() -> void:
	var route: String = _devices + (RELAXED if guitar.mic_relaxed() else "")
	if route == _route or _is_busy():
		return
	print("guitar_pal: another sound delay from now on: %s" % route)
	_route = route
	if guitar.mic_relaxed() and not _settings.mic_relaxed:
		_settings.mic_relaxed = true
		guitar.set_mic_relaxed(true)
		_changed()
	_delay_watch.on_started()
	_use_latency()


## What was measured for the devices in use; in the later mode, until it is measured, that of the other: closer than none.
func _known_latency(unknown: float) -> float:
	return _latency.get(_route, _latency.get(_devices, unknown))


func _check_delay(delta: float) -> void:
	if not _delay_watch.update(_route, guitar.output_latency(), delta):
		return
	print("guitar_pal: sound delay %s: the output reports %d ms, %d ms when measured" % [
		"changed" if _delay_watch.moved else "is back", roundi(guitar.output_latency()), roundi(_delay_watch.reported[_route])])
	_use_latency()
	if _delay_watch.moved:
		_message(DELAY_CHANGED, Notice.DELAY_CHANGED)


func _open_latency() -> void:
	if _is_busy():
		_message("Finish the recording first.")
	else:
		_latency_dialog.open(guitar.headphones(), guitar.loudspeaker())


func _open_tuner() -> void:
	if _is_busy():
		_message("Finish the recording first.")
	else:
		_stop_loops()
		guitar.backing_stop()
		_tuner.open()


func _toggle_metronome() -> void:
	if _metronome.visible:
		_metronome.hide()
	else:
		_metronome.open(_take != "" or _is_layering())
	_paint_tool(_metronome_button, _metronome.visible)


func _set_tempo(bpm: float) -> void:
	_put("bpm", bpm)


func _measure_latency() -> void:
	_stop_loops()
	guitar.backing_stop()
	guitar.measure_latency()


func _on_latency(ms: float) -> void:
	var reports: float = guitar.output_latency()
	print("guitar_pal: sound delay measured: %d ms, the output reports %d ms" % [roundi(ms), roundi(reports)])
	_delay_watch.on_measured(_route, reports, ms - _latency.get(_route, ms))
	_latency[_route] = ms
	_save_settings()
	_use_latency()


## Hands the engine what was measured for the devices in use.
func _use_latency() -> void:
	guitar.set_knob("latency_ms", _known_latency(0.0))
	var changed: bool = _delay_watch.moved
	var delay := tr("not measured")
	if _route in _latency:
		delay = (tr("%d ms, changed since") if changed else tr("%d ms")) % roundi(_latency[_route])
	_settings_menu.show_delay(delay)
	if _notice == Notice.DELAY_CHANGED and not changed:
		_message(tr("Sound delay: %s") % delay)
	_measure_button.text = "Sound delay changed: measure again …" if changed else "Measure the sound delay …"


## `heard_beat` and `heard_phase`: the beat that reaches the ear now. The engine is ahead of it by the sound delay: the
## measured one, else what the output reports.
func _add_heard_beat() -> void:
	var late_ms: float = _known_latency(guitar.output_latency())
	var at: float = _loop.beat + _loop.beat_phase - late_ms * _loop.click_bpm / 60_000.0
	at = fposmod(at, maxf(_loop.beats_per_bar, 1.0))
	_loop.heard_beat = int(at)
	_loop.heard_phase = fmod(at, 1.0)


# --- Building the screen ----------------------------------------------------------------------------------

func _build_ui() -> void:
	_build_top()
	var body := _build_pedal()
	_build_header(body)
	_build_looper(body)
	_build_menus()
	_build_confirm()


func _build_menus() -> void:
	_part_menu.setup(guitar)
	_part_menu.name_changed.connect(_name_part)
	_part_menu.volume.connect(func(slot: int, gain: float) -> void:
		guitar.part_volume(slot, gain)
		_session_changed())
	_part_menu.tempo_chosen.connect(_retime)
	_part_menu.trim.connect(_trim_part)
	_part_menu.fine_cut.connect(_open_fine_cut)
	_part_menu.retake.connect(_retake)
	_part_menu.delete.connect(_delete)
	_part_menu.export.connect(func(slot: int) -> void: _exporter.export_part(slot, _name(slot)))
	add_child(_part_menu)
	_part_menu.layers.connect(func(slot: int) -> void:
		_layers_dialog.open(slot, _name(slot), SLOT_COLORS[slot % SLOT_COLORS.size()], _loop))

	_layers_dialog.setup()
	_layers_dialog.mute.connect(func(slot: int, track: int, on: bool) -> void:
		guitar.mute(slot, track, on)
		_session_changed())
	_layers_dialog.solo.connect(guitar.solo)
	_layers_dialog.export.connect(func(slot: int) -> void: _exporter.export_layers(slot, _name(slot)))
	add_child(_layers_dialog)

	_song_menu.setup(_song, _name)
	_song_menu.changed.connect(func() -> void:
		_session_changed()
		_show_song())
	_song_menu.endless_toggled.connect(func(on: bool) -> void: _put("endless", on))
	add_child(_song_menu)

	_settings_menu.setup(_settings)
	_settings_menu.changed.connect(_put)
	_settings_menu.mic_chosen.connect(_choose_mic)
	_settings_menu.about_to_popup.connect(_find_mics)
	_settings_menu.delete_all.connect(func() -> void: _ask("Delete all parts?", "Delete all", _delete_all))
	_settings_menu.restore_defaults.connect(func() -> void:
		_ask("Restore all settings and effects to their defaults?\nThe parts stay.", "Restore", _restore_defaults))
	_settings_menu.show_intro.connect(_intro.open)
	_settings_menu.show_privacy_policy.connect(OS.shell_open.bind(PRIVACY_URL))
	_settings_menu.show_licenses.connect(_licenses.open)
	add_child(_settings_menu)

	_licenses.setup()
	add_child(_licenses)

	_songs_menu.save_requested.connect(_save_as)
	_songs_menu.open_requested.connect(_open)
	_songs_menu.delete_requested.connect(func(name: String) -> void:
		_ask(tr("Delete \"%s\"?\nThis can't be undone.") % name, "Delete", func() -> void: _delete_song(name)))
	_songs_menu.export_requested.connect(func() -> void: _exporter.export_song(_song.to_flat(), _song.name))
	add_child(_songs_menu)

	_songs_menu.import_requested.connect(_importer.choose)

	_importer.setup(guitar, _library, _settings)
	_importer.message.connect(_message)
	_importer.saved.connect(_open)
	_importer.listening.connect(_stop_loops)
	add_child(_importer)

	_pedal.setup(_settings)
	_pedal.pressed.connect(_on_pedal)
	add_child(_pedal)

	_settings_menu.measure_delay.connect(_open_latency)
	_latency_dialog.setup(guitar)
	_latency_dialog.start_requested.connect(_measure_latency)
	_latency_dialog.measured.connect(_on_latency)
	add_child(_latency_dialog)
	_intro.setup()
	_intro.set_delay.connect(_open_latency)
	_intro.visibility_changed.connect(func() -> void:
		if not _intro.visible:
			_save_settings()) # the file tells that it was shown
	add_child(_intro)
	_tuner.setup(guitar, _settings.instrument)
	_tuner.instrument_chosen.connect(func(instrument: String) -> void:
		_put("instrument", instrument)
		_fretboard.show_instrument(instrument))
	add_child(_tuner)

	_exporter.setup(guitar)
	_exporter.message.connect(_message)
	add_child(_exporter)


## How much of the screen's top the phone's camera takes.
func _camera_height() -> float:
	if not OS.has_feature("mobile"):
		return 0.0
	var to_page := get_viewport_rect().size.y / DisplayServer.window_get_size().y
	return DisplayServer.get_display_safe_area().position.y * to_page


## The device info at the top, and the dial behind everything.
func _build_top() -> void:
	var top := Ui.column(self, 5)
	_top = top
	var place := func() -> void:
		top.set_anchors_and_offsets_preset(Control.PRESET_TOP_WIDE, Control.PRESET_MODE_MINSIZE, 24)
		_camera = _camera_height()
		top.position.y += _camera
	place.call()
	get_viewport().size_changed.connect(place)
	# A container grows with its labels but does not shrink again by itself.
	top.minimum_size_changed.connect(func() -> void: top.set_deferred("size", Vector2(top.size.x, 0.0)))
	_dial.listen(guitar)
	_dial.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_dial.wheel_tapped.connect(_toggle_fretboard)
	_dial.top = top
	add_child(_dial)
	move_child(_dial, top.get_index())
	_fretboard.setup(_settings.instrument)
	_fretboard.instrument_chosen.connect(func(instrument: String) -> void:
		_put("instrument", instrument)
		_tuner.show_instrument(instrument))
	_fretboard.key_chosen.connect(func(fifth: int) -> void: _song_key.choose(fifth * 7 % 12 if fifth >= 0 else -1, _loop))
	_fretboard.minor_chosen.connect(func(minor: bool) -> void: _song_key.choose_minor(minor, _loop))
	add_child(_fretboard)
	var brand := Ui.row(top)
	brand.alignment = BoxContainer.ALIGNMENT_CENTER
	_lamp = Panel.new()
	_lamp.custom_minimum_size = Vector2(16, 16)
	_lamp.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	_lamp.add_theme_stylebox_override("panel", Ui.box(Color(0.2, 0.2, 0.2), 8, Color(0, 0, 0, 0.6), 2, 0))
	brand.add_child(_lamp)
	var title := Ui.label(brand, "GrooveTrace", 26)
	title.add_theme_color_override("font_color", Ui.CREAM)
	title.autowrap_mode = TextServer.AUTOWRAP_OFF
	_info = Ui.label(top, "Starting audio…")
	_info.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_info.add_theme_color_override("font_color", Ui.CREAM)
	_audio_hint = Ui.label(top, "", 20)
	_audio_hint.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_audio_hint.add_theme_color_override("font_color", Color(0.78, 0.87, 0.83))
	_audio_hint.hide()


## Below the title, only while there is something to say about the audio.
func _show_info(text: String) -> void:
	_clips_for = 0.0
	_info.text = text
	_info.visible = text != ""


## The green box at the bottom; returns the scrolling column that holds all controls.
func _build_pedal() -> VBoxContainer:
	var pedal := PanelContainer.new()
	pedal.set_anchors_and_offsets_preset(Control.PRESET_BOTTOM_WIDE, Control.PRESET_MODE_MINSIZE, PEDAL_MARGIN)
	pedal.grow_vertical = Control.GROW_DIRECTION_BEGIN
	pedal.add_theme_stylebox_override("panel", Ui.box(Color(Ui.PEDAL, 0.92), 40, Ui.PEDAL.darkened(0.5), 6, PEDAL_PAD))
	add_child(pedal)
	_dial.pedal = pedal
	_pedal_scroll = ScrollContainer.new()
	_pedal_scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	pedal.add_child(_pedal_scroll)
	_pedal_body = Ui.column(_pedal_scroll, 10)
	_pedal_body.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	return _pedal_body


## The row of tools; below it the metronome.
func _build_header(parent: Node) -> void:
	var head := Ui.row(parent, HEADER_GAP)
	_build_tool(head, "Tuner", _open_tuner)
	var metronome := _build_switched(head, "Metronome", _toggle_metronome, "Click on or off",
		func() -> bool: return _settings.click, func() -> void: _put("click", not _settings.click))
	_metronome_button = metronome[0]
	_click_switch = metronome[1]
	_fretboard_button = _build_tool(head, "Fretboard", _toggle_fretboard)
	_build_effects(head)
	var settings := Ui.big(head, "⚙", HEADER_COLOR, _settings_menu.open)
	settings.custom_minimum_size = Vector2(SWITCH_WIDTH, HEADER_HEIGHT)
	settings.size_flags_horizontal = Control.SIZE_SHRINK_END
	settings.add_theme_font_size_override("font_size", 28)
	settings.tooltip_text = "Settings"
	_metronome.setup(guitar, _settings.bpm)
	_metronome.tempo_chosen.connect(_set_tempo)
	guitar.groove.connect(_metronome.on_groove)
	_metronome.parts_tempo_chosen.connect(func(bpm: int) -> void: _retime(bpm, _loop.semitones))
	_metronome.meter_chosen.connect(func(beats: int) -> void: _put("beats_per_bar", beats))
	parent.add_child(_metronome)
	_measure_button = Ui.button(parent, "Measure the sound delay …", _open_latency, Vector2(0, 60))
	_measure_button.hide()


## As wide as its text asks for beside the others.
func _build_tool(head: Node, text: String, on_press: Callable) -> Button:
	var b := Ui.big(head, text, HEADER_COLOR, on_press)
	b.add_theme_font_size_override("font_size", HEADER_FONT)
	b.custom_minimum_size.y = HEADER_HEIGHT
	_paint_tool(b, false)
	b.size_flags_stretch_ratio = b.get_combined_minimum_size().x
	return b


## The faders have a dialog; hall and echo go on and off right beside its button.
func _build_effects(head: Node) -> void:
	_effects.setup(guitar, _knobs)
	_effects.changed.connect(_changed)
	add_child(_effects)
	var on: CheckButton = _effects.on_switch
	_effects_switch = _build_switched(head, "Effects", _effects.open, "Hall and echo on or off",
		func() -> bool: return on.button_pressed, func() -> void: on.button_pressed = not on.button_pressed)[1]
	on.toggled.connect(func(_on: bool) -> void: _effects_switch.queue_redraw())


## A tool and, as its right half, a switch that shows `is_on`: [the tool, the switch].
func _build_switched(head: Node, text: String, on_press: Callable, tooltip: String, is_on: Callable,
		on_switch: Callable) -> Array[Button]:
	var pair := Ui.row(head, 2)
	pair.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	var tool := _build_tool(pair, text, on_press)
	var switch := Ui.big(pair, "", HEADER_COLOR, on_switch)
	switch.custom_minimum_size = Vector2(SWITCH_WIDTH, HEADER_HEIGHT)
	switch.size_flags_horizontal = Control.SIZE_SHRINK_END
	switch.tooltip_text = tooltip
	switch.draw.connect(func() -> void:
		var picture := _effects.on_switch.get_theme_icon("checked" if is_on.call() else "unchecked")
		var shown := picture.get_size() * 38.0 / picture.get_width()
		switch.draw_texture_rect(picture, Rect2((switch.size - shown) / 2.0, shown), false))
	pair.size_flags_stretch_ratio = pair.get_combined_minimum_size().x
	tool.set_meta("switched", true)
	_round_right(tool, 4)
	var right := switch.get_theme_stylebox("normal") as StyleBoxFlat
	right.corner_radius_top_left = 4
	right.corner_radius_bottom_left = 4
	return [tool, switch]


## Gold while its view is open. Does nothing when `b` looks like that already.
func _paint_tool(b: Button, open: bool) -> void:
	if b.has_meta("open") and b.get_meta("open") == open:
		return
	b.set_meta("open", open)
	Ui.paint(b, Ui.GOLD.darkened(0.5) if open else HEADER_COLOR)
	var style := b.get_theme_stylebox("normal") as StyleBoxFlat
	style.content_margin_left = HEADER_GAP
	style.content_margin_right = HEADER_GAP
	if b.has_meta("switched"):
		_round_right(b, 4)


func _round_right(b: Button, radius: int) -> void:
	var style := b.get_theme_stylebox("normal") as StyleBoxFlat
	style.corner_radius_top_right = radius
	style.corner_radius_bottom_right = radius


func _toggle_fretboard() -> void:
	_fretboard_open = not _fretboard_open
	_show_fretboard()
	if _fretboard_open and not _fretboard.visible:
		_message("No room for the fretboard: close the metronome.")


## Before the flower, below the device info; the dial keeps its place below. Too little room above the pedal: it
## waits until there is more.
func _show_fretboard() -> void:
	_fretboard.position = Vector2(PEDAL_MARGIN, _top.get_global_rect().end.y + 4.0)
	_fretboard.size = Vector2(size.x - 2 * PEDAL_MARGIN, 0.0)
	var bottom := _fretboard.position.y + _fretboard.get_combined_minimum_size().y
	_fretboard.visible = _fretboard_open and bottom <= _dial.pedal.get_global_rect().position.y
	_paint_tool(_fretboard_button, _fretboard.visible)
	_dial.top = _fretboard if _fretboard.visible else _top
	_fretboard.refresh(_loop)


func _message(text: String, notice := Notice.OTHER) -> void:
	if notice == Notice.DELETED or _notice == Notice.DELETED:
		_controls.mark_undo(notice == Notice.DELETED)
	_notice = notice
	_msg.text = text


func _build_looper(parent: Node) -> void:
	var box := Ui.column(parent, 12)

	_msg = Ui.label(box, "Tap ● and just play.")
	_msg.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_msg.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	_msg.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_msg.custom_minimum_size = Vector2(0, 72)

	_choices = Ui.row(box)
	_choices.visible = false

	box.add_child(_parts)
	_parts.selected.connect(_on_part_released)
	box.add_child(_controls)
	_controls.setup(guitar)
	_controls.edit.pressed.connect(func() -> void: _open_part_menu(_edit_slot()))
	for b: Array in [
		[_controls.retake, "playing", _retake, "Retake records the part that plays anew: play one first, or hold a part."],
		[_controls.delete_part, "playing", _delete, "Delete removes the part that plays: play one first, or hold a part."],
		[_controls.undo, "undo", func(_slot: int) -> void: guitar.undo(), "There is nothing to undo."],
		[_controls.redo, "redo", func(_slot: int) -> void: guitar.redo(), "There is nothing to redo."],
	]:
		b[0].pressed.connect(func() -> void:
			var slot: int = _loop.get(b[1], -1)
			if slot >= 0:
				b[2].call(slot)
			else:
				_message(b[3]))
	_controls.record.pressed.connect(_record)
	_controls.layer.pressed.connect(_layer)
	_controls.play.pressed.connect(_play_or_stop)

	Ui.gap(box)
	var song_row := Ui.row(box)
	_song_label = Ui.label(song_row, "", 20)
	_song_label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_song_label.max_lines_visible = 1
	_song_label.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	Ui.button(song_row, "Library", func() -> void: _songs_menu.open(_song.name, _song.order.is_empty(), _library.names())) \
		.custom_minimum_size.y = 60
	Ui.button(song_row, "Arrange", func() -> void: _song_menu.open(_settings.endless)).custom_minimum_size.y = 60
	_show_song()


## As tall as its content, but never taller than the screen: the rest scrolls.
func _fit_pedal() -> void:
	var room := get_viewport_rect().size.y - 2 * PEDAL_PAD - PEDAL_MARGIN - 40 - _camera
	var want := minf(_pedal_body.get_combined_minimum_size().y, room)
	if not is_equal_approx(_pedal_scroll.custom_minimum_size.y, want):
		_pedal_scroll.custom_minimum_size.y = want


func _name_part(slot: int, name: String) -> void:
	var error: String = guitar.name_part(slot, name)
	if error != "":
		_message(error)
		return
	_slot_names = guitar.slot_names()
	_show_song()
	_session_changed()


## Asks `question`; on `yes_text` runs `on_yes`. Close other dialogs first: only one is shown at a time.
func _ask(question: String, yes_text: String, on_yes: Callable) -> void:
	_confirm.dialog_text = question
	_confirm.ok_button_text = yes_text
	_confirmed = on_yes
	_confirm.popup_centered(Vector2i(600, 260))


func _build_confirm() -> void:
	_confirm = ConfirmationDialog.new()
	_confirm.title = "Sure?"
	_confirm.cancel_button_text = "No"
	_confirm.get_label().horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_confirm.confirmed.connect(func() -> void: _confirmed.call())
	add_child(_confirm)


func _retake(slot: int) -> void:
	if _is_busy():
		_message("Finish the recording first.")
	elif _bars(slot) > 0:
		_choices.hide()
		guitar.retake(slot)


func _delete(slot: int) -> void:
	if _bars(slot) > 0:
		guitar.loop_command("clear", _name(slot))


func _delete_all() -> void:
	guitar.loop_command("reset", "")
	_song.clear()
	_song.name = ""
	_session_changed()
	_show_song()


# --- Songs on disk ----------------------------------------------------------------------------------------

func _save_as(name: String) -> void:
	if name != _song.name and name in _library.names():
		_ask(tr("\"%s\" already exists. Replace it?") % name, "Replace", func() -> void: _save_song(name))
	else:
		_save_song(name)


func _save_song(name: String) -> void:
	var error := _library.save_song(name)
	_show_song()
	_message(tr("Saved: \"%s\"") % name if error == "" else tr("Not saved: %s") % error)


func _delete_song(name: String) -> void:
	var error := _library.delete_song(name)
	if error == "":
		_message(tr("Deleted: \"%s\"") % name)
	else:
		_message(tr("Not deleted: %s") % error if name in _library.names() else error)
	_session_changed()
	_show_song()


func _open(name: String) -> void:
	if _song.order.is_empty():
		_open_song(name)
	else:
		_ask(tr("Open \"%s\"?\nThe parts in the looper are replaced.") % name, "Open",
			func() -> void: _open_song(name))


func _open_song(name: String) -> void:
	var error := _library.open_song(name)
	if error != "":
		_message(tr("Not opened: %s") % error)
	else:
		_song_key.clear()
		_on_song_loading()


## The loops of a song or the session are on their way in.
func _on_song_loading() -> void:
	_opened = tr("Opened: %s. ▶ plays the song.") % _song.name if _song.name != "" \
		else tr("Carry on where you left off.")
	_slot_names = guitar.slot_names()
	_show_song()


## Leaving the app keeps the loops: they come back at the next start.
func _notification(what: int) -> void:
	if what in [NOTIFICATION_APPLICATION_PAUSED, NOTIFICATION_WM_CLOSE_REQUEST, NOTIFICATION_WM_GO_BACK_REQUEST]:
		_save_session()


func _save_session() -> void:
	if _dirty:
		_save_settings()
	# While a song comes in, the session on disk is still the complete one.
	if _library != null and guitar.is_running() and _take == "" and not _song.is_loading():
		_library.save_session()


# --- The looper on screen ---------------------------------------------------------------------------------

func _name(slot: int) -> String:
	return _slot_names[slot] if slot >= 0 and slot < _slot_names.size() else ""


func _bars(slot: int) -> int:
	var bars: PackedInt32Array = _loop.get("slot_bars", PackedInt32Array())
	return bars[slot] if slot >= 0 and slot < bars.size() else 0


## The volume of the part in `slot`: 1 as recorded.
func _gain(slot: int) -> float:
	var gains: PackedFloat32Array = _loop.get("slot_gain", PackedFloat32Array())
	return gains[slot] if slot >= 0 and slot < gains.size() else 1.0


func _layers(slot: int) -> int:
	var layers: PackedInt32Array = _loop.get("slot_layers", PackedInt32Array())
	return layers[slot] if slot >= 0 and slot < layers.size() else 0


func _show_song() -> void:
	var parts: PackedStringArray = []
	_dial.song.clear()
	for e in _song.entries():
		var title := _name(e[0]) + ("" if e[1] == 1 else " ×%d" % e[1])
		parts.append(title)
		_dial.song.append([title, SLOT_COLORS[e[0] % SLOT_COLORS.size()]])
	var summary := _song.name if not _song.name.is_empty() else " → ".join(parts)
	_song_label.text = tr("Song: %s") % summary if not summary.is_empty() else tr("Song: no parts yet")


func _record() -> void:
	_choices.hide()
	guitar.take()


## Starts or ends a layer over the part that plays.
func _layer() -> void:
	if not _is_layering() and _loop.get("playing", -1) < 0:
		_message("+ Layer records over a part: play one first.")
		return
	if not _is_layering() and _layers(_loop.playing) >= guitar.max_layers():
		_message(tr("%s has %d layers, that is the most.") % [_name(_loop.playing), guitar.max_layers()])
		return
	var unknown: bool = not _is_layering() and not _route in _latency
	if unknown and guitar.headphones() and _asked_route != _route:
		_asked_route = _route
		_open_latency()
		return
	if unknown and not guitar.headphones() and not guitar.loudspeaker() and _hinted_route != _route:
		_hinted_route = _route
		_message("Over Bluetooth this layer may come late: measure the sound delay in the settings first.")
	elif not _is_layering():
		_message(tr("Play over %s: each pass adds to the layer.\nTap ■ Done whenever you like.") \
			% _name(_loop.get("playing", -1)))
	guitar.layer()


## At once, for whoever needs the microphone: the first Stop may only begin to fade out.
func _stop_loops() -> void:
	if _sounds():
		guitar.loop_command("stop", "")
		guitar.loop_command("stop", "")


## A part that fades out still sounds: Stop then ends it sooner.
func _sounds() -> bool:
	return _loop.get("playing", -1) >= 0 or _loop.get("fading", false)


func _play_or_stop() -> void:
	if _sounds():
		guitar.loop_command("stop", "")
	else:
		_play_song()


func _on_pedal(action: String) -> void:
	match action:
		"pedal_record":
			if not _controls.record.disabled:
				_record()
		"pedal_play":
			_play_or_stop()
		"pedal_next":
			_play_next()
		"pedal_layer":
			if not _controls.layer.disabled:
				_layer()


## The part after the one playing, or after the one waiting to play.
func _play_next() -> void:
	var queued: int = _loop.get("queued", -1)
	var slot := queued if queued >= 0 else int(_loop.get("playing", -1))
	var next := _song.next_after(slot, _loop.get("song_part", -1))
	if next >= 0:
		guitar.loop_command("play", _name(next))


func _play_song() -> void:
	var flat := _song.to_flat()
	if flat.is_empty():
		_message("Record a part first: tap ●.")
		return
	guitar.song(flat, _settings.endless)


func _on_part_released(i: int, held: float) -> void:
	if held >= Ui.HOLD_S:
		_open_part_menu(i)
	elif _loop.get("playing", -1) != i:
		guitar.loop_command("play", _name(i))


## The part that Edit opens: the one playing, else the one recorded last.
func _edit_slot() -> int:
	var playing: int = _loop.get("playing", -1)
	return playing if playing >= 0 or _song.order.is_empty() else int(_song.order.back())


func _open_part_menu(slot: int) -> void:
	if _is_layering():
		_message("Finish the layer first: tap ■ Done.")
		return
	_part_menu.open(slot, _name(slot), _gain(slot), _loop.bpm, _loop.semitones,
		guitar.trim_range(slot).y, _layers(slot))


## Another tempo or pitch for all parts. The engine wants it quiet for that: what plays stops, and goes on afterwards.
func _retime(bpm: int, semitones: int) -> void:
	if _is_busy():
		_message("Finish the recording first.")
		return
	var can: Vector2i = guitar.tempo_range()
	if bpm < can.x or bpm > can.y:
		_message(tr("The parts can play from %d to %d BPM") % [can.x, can.y])
		return
	_new_bpm = bpm
	_new_semitones = semitones
	_resume = Callable()
	var playing: int = _loop.get("playing", -1)
	if playing >= 0:
		_resume = _play_song if _loop.get("song_part", -1) >= 0 \
			else func() -> void: guitar.loop_command("play", _name(playing))
	_stop_loops()
	_message(CHANGING)


func _retime_when_quiet() -> void:
	if _new_bpm == 0 or _sounds() or _loop.get("running", false):
		return
	guitar.retime(_new_bpm, _new_semitones)
	_new_bpm = 0


func _resume_after_retime() -> void:
	var resume := _resume
	_resume = Callable()
	if resume.is_valid() and not _is_busy():
		resume.call()


## Cuts the part anew: out of the whole take while that is there, else out of what the part holds.
func _trim_part(slot: int) -> void:
	if _is_busy():
		_message("Finish the recording first.")
		return
	var bars: Vector3i = guitar.trim_range(slot)
	var dialog := preload("res://trim_dialog.gd").new()
	dialog.setup(guitar, slot, _name(slot), bars.x, _bars(slot), bars.y, bars.z)
	add_child(dialog)
	dialog.popup_centered_clamped(Vector2i(640, 350), 0.95)


## The measuring, until it is done for these headphones; for the
## loudspeaker only the metronome needs it.
func _show_audio_buttons() -> void:
	var free: bool = guitar.is_running() and not _is_busy()
	_measure_button.visible = free and (guitar.headphones() or _metronome.visible) \
		and (_delay_watch.moved or not _route in _latency)


func _show_buttons() -> void:
	if _is_layering():
		_choices.hide() # another cut of the part would not fit the layer
	var slot := _edit_slot()
	_controls.refresh(_loop, _take, _blink, _name(slot), _layers(slot), _sounds(), not _song.entries().is_empty())


func _on_take_event(kind: String, slot: int, bars: int, bpm: float, passes: int, choices: PackedInt32Array,
		why: String, _start: int, _available: int) -> void:
	if kind == "hearing":
		_take = "listening"
	else:
		_take = kind if kind in ["listening", "cutting"] else ""
	match kind:
		"listening":
			guitar.backing_stop()
			_opened = ""
			_choices.visible = false
			_cut_slot = -1
			_message("Listening: just play.\nTap ■ Done whenever you like.")
		"hearing":
			var again := tr(", played %d×") % passes if passes > 1 else ""
			_message(tr("Hearing … %d bars%s, %d BPM") % [bars, again, roundi(bpm)])
		"cutting":
			_message("Cutting the loop …")
		"took":
			_song.add(slot)
			_names_in = 0.0
			_slot_names = guitar.slot_names()
			_session_changed()
			var again := tr(", played %d×") % passes if passes > 1 else ""
			_message(tr("%s: %d bars, %d BPM%s") % [_name(slot), bars, roundi(bpm), again])
			_choices_slot = slot
			_show_choices(choices, bars)
			_show_song()
		"missed":
			var reasons := {
				"silence": "Heard nothing. Tap ● and play again.",
				"full": tr("All %d parts are full: hold a part and delete it.") % _slot_names.size(),
				"busy": "Busy right now: please tap again.",
				"reset": "The parts were replaced meanwhile: tap ● again.",
			}
			_message(reasons.get(why, why))


## The lengths the take may have, if it lies between two; it has `bars` now.
func _show_choices(choices: PackedInt32Array, bars: int) -> void:
	for c in _choices.get_children():
		_choices.remove_child(c)
		c.queue_free()
	_choices.visible = choices.size() > 1
	if choices.size() > 1:
		Ui.row_label(_choices, "Length:")
		for suggestion in choices:
			var length := tr_n("%d bar", "%d bars", suggestion) % suggestion
			var now := suggestion == bars
			Ui.big(_choices, "✓ " + length if now else length, Ui.PEDAL.lightened(0.25) if now else Ui.GOLD.darkened(0.6),
				func() -> void:
					_message(tr("Cutting to %s …") % length)
					guitar.take_length(suggestion))


## Asks for the fine cut of the part; its dialog comes once the engine has the sound for it.
func _open_fine_cut(slot: int) -> void:
	if _is_busy():
		_message("Finish the recording first.")
		return
	if not guitar.is_running():
		return
	if slot != _choices_slot:
		_choices.hide() # the engine lets go of their take for this one
	guitar.open_fine_cut(slot)
	_cut_slot = slot


func _show_fine_cut() -> void:
	var cut: Dictionary = guitar.fine_cut(_cut_slot) if _cut_slot >= 0 else {}
	if cut.is_empty():
		return
	var dialog := preload("res://fine_cut.gd").new()
	dialog.setup(guitar, _cut_slot, _name(_cut_slot), cut)
	_cut_slot = -1
	add_child(dialog)
	dialog.popup_centered_clamped(Vector2i(680, 900), 0.95)


func _on_loop_event(kind: String, slot: int, bars: int, why: String) -> void:
	match kind:
		"loaded":
			_song.loaded(slot)
			if _opened != "":
				_message(_opened)
			_show_song()
		"playing":
			guitar.backing_stop()
			# The player started something else meanwhile.
			_new_bpm = 0
			_resume = Callable()
			if _notice in [Notice.STOPPED, Notice.QUEUED]:
				_message("Playing. Tap ■ to stop.")
		"queued":
			_message(tr("%s comes at the loop end") % _name(slot), Notice.QUEUED)
		"stopped":
			if _take == "" and _new_bpm == 0:
				_message(STOPPED, Notice.STOPPED)
		"cleared":
			if slot == _choices_slot:
				_choices.hide()
			_song.remove(slot)
			_session_changed()
			_message(tr("%s deleted") % _name(slot), Notice.DELETED)
			_show_song()
		"restored":
			_choices.hide()
			_song.restore(slot)
			_names_in = 0.0
			_slot_names = guitar.slot_names()
			_session_changed()
			_message(tr("%s is back: %d bars") % [_name(slot), bars])
			_show_song()
		"layers":
			_session_changed()
			_message("%s: %s" % [_name(slot), tr("no layer") if bars == 0 else tr_n("%d layer", "%d layers", bars) % bars])
		"retiming":
			_message(CHANGING)
		"retimed":
			_choices.hide()
			_session_changed()
			_message(tr("The parts play at %d BPM now") % bars if _new_semitones == 0 \
				else tr("The parts play at %d BPM now, %+d semitones") % [bars, _new_semitones])
			_new_semitones = 0
			_resume_after_retime()
		"refused":
			_cut_slot = -1
			if why == "length":
				_choices.hide()
			var reasons := {
				"empty": tr("%s is empty") % _name(slot),
				"busy": tr("%s is playing: ■ Stop first") % _name(slot) if slot >= 0 else "Busy right now",
				"tempo": "The tempo is fixed while there are parts",
				"range": "Parts can play between half and double the tempo they were recorded at",
				"original": "The original recording can't be read",
				"slot": "There is no such part",
				"cut": tr("%s can't be cut right now: please try again") % _name(slot),
				"length": "That take is gone: use Edit, Trim bars …",
				"take": "The part was recorded again meanwhile: open Fine cut anew.",
				"speaker": "Layers need headphones: the microphone would record the loop again.",
			}
			_message(reasons.get(why, why))
			if slot < 0 and _new_bpm == 0:
				_resume_after_retime()


## On the desktop: as tall as the screen allows, in the phone's 9:16.
func _fit_window() -> void:
	if OS.has_feature("mobile"):
		return
	var free := DisplayServer.screen_get_usable_rect(DisplayServer.window_get_current_screen())
	var h := int(free.size.y * 0.9)
	var size := Vector2i(int(h * 9.0 / 16.0), h)
	var window := get_window()
	window.size = size
	window.position = free.position + (free.size - size) / 2


func _on_started(mic: String, sample_rate: int, bluetooth: bool, output: String) -> void:
	print("guitar_pal: started, Microphone: %s, Output: %s, %d Hz" % [mic, output, sample_rate])
	_devices = output + " | " + mic
	var frames: int = guitar.buffer_frames()
	if frames > 0:
		_devices += " | %d" % frames # another buffer, another delay
	_route = _devices
	_dropouts.on_started()
	_delay_watch.on_started()
	_show_info("Bluetooth audio" if bluetooth else "")
	_audio_hint.text = "Loop playback works over Bluetooth. Live monitoring has a delay." if bluetooth else ""
	_audio_hint.visible = bluetooth
	_effects.send()
	_metronome.on_started()
	_apply_settings()
	_use_latency()
	_find_mics()
	if guitar.mic_source() == Settings.DEFAULTS.mic_source and guitar.mic_source() != _settings.mic_source \
			and _settings.mic_source in _mic_sources:
		_give_up_mic()
	_slot_names = guitar.slot_names()
	_song.clear()
	_show_song()
	if _library.restore_session():
		_song_key.keep()
		_on_song_loading()
	_importer.on_audio_restarted()


## The flower takes the colour of the part playing (red while recording, its rim pulsing on the beat).
func _show_dial(mat: ShaderMaterial, delta: float) -> void:
	var recording := _take == "listening" or _is_layering()
	var playing: int = _loop.get("playing", -1)
	var want := IDLE
	if recording:
		want = RECORDING
	elif playing >= 0:
		want = SLOT_COLORS[playing % SLOT_COLORS.size()].darkened(0.2)
	_tint = _tint.lerp(want, 1.0 - exp(-delta * 3.0))
	mat.set_shader_parameter("tint", _tint)
	var beat := _dial.pulse
	if _loop.get("running", false) or _loop.get("metronome", false):
		beat = pow(1.0 - float(_loop.get("heard_phase", 0.0)), 3.0)
	mat.set_shader_parameter("rim_glow", 1.0 + (2.5 * beat if recording else 0.0))

	_dial.song_at = _loop.get("song_part", -1)
	_dial.loop = _loop
	_dial.tint = _tint
	_dial.queue_redraw()
