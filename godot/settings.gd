extends RefCounted
## Versioned app settings and song metadata on disk.

const Dropouts = preload("res://dropouts.gd")
const SETTINGS_PATH := "user://settings.cfg"
## For each song its arrangement and recording order; "session" holds the one restored at start.
const ARRANGEMENTS_PATH := "user://arrangements.cfg"
const SETTINGS_VERSION := 1
## The time signatures to choose from, in quarters.
const METERS := [2, 3, 4, 5, 6, 7]
const DEFAULTS := {
	"quantize": true,
	"repeats": true,
	"beats_per_bar": 4,
	"min_bpm": 80.0,
	"max_bpm": 160.0,
	"bpm": 120.0,
	"take_minutes": 10.0,
	"monitor": false,
	"mic_source": "builtin",
	"endless": false,
	"fade_out": false,
	"instrument": "guitar",
	"click": true,
	"click_volume": 1.0,
	"click_accent": true,
	"pedal_record": KEY_PAGEDOWN,
	"pedal_play": KEY_PAGEUP,
	"pedal_next": KEY_RIGHT,
	"pedal_layer": KEY_LEFT,
	"buffer_frames": Dropouts.SMALLEST,
	"mic_relaxed": false,
}

## `latency`: ms for each pair of output and microphone; `reported`: see `delay_watch.gd`.
static func restore(settings: Dictionary, knobs: Dictionary, latency: Dictionary, reported: Dictionary) -> void:
	var cfg := ConfigFile.new()
	if cfg.load(SETTINGS_PATH) != OK or cfg.get_value("app", "version", 0) != SETTINGS_VERSION:
		return
	for key in DEFAULTS:
		var v = cfg.get_value("app", key, DEFAULTS[key])
		if typeof(v) == typeof(DEFAULTS[key]) or (DEFAULTS[key] is float and v is int):
			settings[key] = v
	# Older versions had a switch for the bass only.
	if not cfg.has_section_key("app", "instrument") and is_same(cfg.get_value("app", "bass", false), true):
		settings.instrument = "bass"
	for key in cfg.get_section_keys("knobs") if cfg.has_section("knobs") else []:
		knobs[key] = float(cfg.get_value("knobs", key))
	for found in [["latency", latency], ["reported", reported]]:
		var kept = cfg.get_value("audio", found[0], {})
		if kept is Dictionary:
			found[1].merge(kept, true)


static func save(settings: Dictionary, knobs: Dictionary, latency: Dictionary, reported: Dictionary) -> void:
	var cfg := ConfigFile.new()
	cfg.set_value("app", "version", SETTINGS_VERSION)
	for key in settings:
		cfg.set_value("app", key, settings[key])
	for knob in knobs:
		cfg.set_value("knobs", knob, knobs[knob])
	cfg.set_value("audio", "latency", latency)
	cfg.set_value("audio", "reported", reported)
	cfg.save(SETTINGS_PATH)


static func arrangements() -> ConfigFile:
	var cfg := ConfigFile.new()
	cfg.load(ARRANGEMENTS_PATH)
	return cfg
