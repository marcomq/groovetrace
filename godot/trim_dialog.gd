extends ConfirmationDialog
## Which bars of a take the loop keeps. Made for one use: it frees itself when it is closed.

const Ui = preload("res://ui.gd")
const Stepper = preload("res://stepper.gd")


## The part in `slot` has `bars` bars from bar `start` of the `available` ones.
## `suggested`: the length the app found, 0 when the take is gone and only the part itself is left.
func setup(guitar: Node, slot: int, name: String, start: int, bars: int, available: int, suggested: int) -> void:
	title = tr("Trim %s") % name
	ok_button_text = "Apply and play"
	var box := Ui.column(self, 14)
	var first := Stepper.new()
	first.setup("First bar: %d", 1, available, mini(start + 1, available))
	box.add_child(first)
	var last := Stepper.new()
	last.setup("Last bar: %d", 1, available, mini(start + bars, available))
	box.add_child(last)
	first.value_changed.connect(func(value: int) -> void: last.value = maxi(last.value, value))
	last.value_changed.connect(func(value: int) -> void: first.value = mini(first.value, value))
	var text := tr("Use suggested %d bars") % suggested if suggested > 0 else tr("Use all %d bars") % available
	Ui.big(box, text, Ui.PEDAL.darkened(0.35), func() -> void:
		if suggested == 0:
			guitar.trim_take(slot, 0, available)
		else:
			guitar.take_length(suggested)
		queue_free())
	confirmed.connect(func() -> void:
		guitar.trim_take(slot, first.value - 1, last.value)
		queue_free())
	canceled.connect(queue_free)
