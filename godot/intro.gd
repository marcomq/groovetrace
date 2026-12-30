extends AcceptDialog
## Shown once, at the first start: what makes a loop come out right.

const Ui = preload("res://ui.gd")

signal set_delay


func setup() -> void:
	title = "Welcome to GrooveTrace"
	ok_button_text = "Get started"
	var box := Ui.column(self, 18)
	Ui.dialog_label(box, "Use headphones.")
	Ui.dialog_label(box, "Turn on the metronome and play your loop twice. That way its start and end are found correctly.")
	Ui.button(box, "Set sound delay …", func() -> void:
		hide()
		set_delay.emit())


func open() -> void:
	popup_centered(Vector2i(640, 380))
