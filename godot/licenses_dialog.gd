extends AcceptDialog
## The licenses of what the app is made of, one line for each; a tap unfolds the text.

const Ui = preload("res://ui.gd")
## Of the Rust libraries, written by `./build.sh licenses`; only packed apps are sure to have it.
const RUST_LICENSES := "res://bin/licenses.txt"
## Between two licenses, as in `rust/about.hbs`.
const SEPARATOR := "\n=====8<=====\n"
var _list: VBoxContainer


func setup() -> void:
	title = "Licenses"
	ok_button_text = "Done"
	var scroll := ScrollContainer.new()
	scroll.custom_minimum_size = Vector2(600, 900)
	scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	add_child(scroll)
	_list = Ui.column(scroll, 8)
	_list.size_flags_horizontal = Control.SIZE_EXPAND_FILL


func open() -> void:
	if _list.get_child_count() == 0:
		_build()
	popup_centered(Vector2i(640, 1000))


func _build() -> void:
	_add("Godot Engine", Engine.get_license_text())
	_add("Godot Engine: third-party components", _godot_components())
	var texts := Engine.get_license_info()
	for license in texts:
		_add("Godot Engine: %s" % license, texts[license])
	for section in FileAccess.get_file_as_string(RUST_LICENSES).split(SEPARATOR, false):
		var parts := section.strip_edges().split("\n", true, 1)
		if parts.size() == 2:
			_add(parts[0], parts[1].strip_edges())


static func _godot_components() -> String:
	var lines := PackedStringArray()
	for component in Engine.get_copyright_info():
		lines.append(component.name)
		for part in component.parts:
			for holder in part.copyright:
				lines.append("  © " + holder)
			lines.append("  License: " + part.license)
		lines.append("")
	return "\n".join(lines)


## The text gets its label at the first tap: all of them at once would hold up the screen.
func _add(heading: String, text: String) -> void:
	var section := Ui.column(_list, 8)
	var button := Ui.button(section, heading, func() -> void:
		if section.get_child_count() == 1:
			Ui.label(section, text, 18).auto_translate_mode = Node.AUTO_TRANSLATE_MODE_DISABLED
		else:
			var label: Label = section.get_child(1)
			label.visible = not label.visible)
	button.alignment = HORIZONTAL_ALIGNMENT_LEFT
	button.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
