extends RefCounted
## Notices that the measured sound delay no longer holds, as Bluetooth likes to change it: the output reports how late
## it is, not all of the delay, but it should move along. One that reports nothing is never doubted, and one whose
## report turned out wrong is not believed again.

const MOVED_MS := 15.0
const STEADY_S := 5.0
const NOT_BELIEVED := -1.0
## What the output reported when the delay was measured, in ms for each route.
var reported := {}
var moved := false
var _for_s := 0.0
## What the output reported when it last seemed to have moved, in ms for each route.
var _alarms := {}


func on_started() -> void:
	moved = false
	_for_s = 0.0


## `ms`: what the output reports now; `longer`: how many ms more were measured than the last time.
func on_measured(route: String, ms: float, longer: float) -> void:
	var then: float = reported.get(route, 0.0)
	if route in _alarms and then > 0.0 and longer / (_alarms[route] - then) < 0.5:
		ms = NOT_BELIEVED
	reported[route] = NOT_BELIEVED if then == NOT_BELIEVED else ms
	_alarms.erase(route)
	on_started()


## `ms`: what the output reports now. `true` when `moved` has changed.
func update(route: String, ms: float, delta: float) -> bool:
	var then: float = reported.get(route, 0.0)
	var off := ms > 0.0 and then > 0.0 and absf(ms - then) > MOVED_MS
	_for_s = _for_s + delta if off != moved else 0.0
	if _for_s < STEADY_S:
		return false
	moved = off
	if moved:
		_alarms[route] = ms
	else:
		_alarms.erase(route)
	_for_s = 0.0
	return true
