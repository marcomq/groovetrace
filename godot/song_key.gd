extends RefCounted
## The key as the player corrects it, in place of the one heard: until the song is another one, and moved along when
## the parts are played higher or lower.

## Pitch class of the major key at the recorded pitch, -1 for the one heard.
var _chosen := -1
## For such a pitch class whether the player calls it minor, 1.0, or major, 0.0.
var _minor := {}
var _had_parts := false
## The same parts are on their way back.
var _kept := false


func clear() -> void:
	_chosen = -1
	_minor.clear()
	_kept = false


## The audio started anew: the correction outlasts the moment without parts.
func keep() -> void:
	_kept = true


## `pc`: the major key as it sounds now, or -1 to leave it to the ear again.
func choose(pc: int, loop: Dictionary) -> void:
	clear()
	if pc >= 0:
		_chosen = posmod(pc - loop.get("semitones", 0), 12)


func choose_minor(minor: bool, loop: Dictionary) -> void:
	_minor[posmod(loop.key - loop.get("semitones", 0), 12)] = float(minor)


## Puts the correction into `loop`, the `GuitarNode.loop_state`.
func apply(loop: Dictionary) -> void:
	var has_parts: bool = Array(loop.get("slot_bars", [])).any(func(bars: int) -> bool: return bars > 0)
	if has_parts != _had_parts:
		_had_parts = has_parts
		if not _kept:
			clear()
	if has_parts:
		_kept = false
	var up: int = loop.get("semitones", 0)
	if _chosen >= 0:
		loop.key = (_chosen + up + 12) % 12
		loop.key_minor = 0.5
	var recorded: int = posmod(loop.get("key", -1) - up, 12)
	if loop.get("key", -1) >= 0 and recorded in _minor:
		loop.key_minor = _minor[recorded]
