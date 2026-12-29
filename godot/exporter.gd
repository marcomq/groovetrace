extends Node
## Writes a part or the song as a WAV file, or the layers of a part as a ZIP of them, where the player wants it: asks
## for the place, lets the engine write into the app's own folder, then copies it there (on Android the place is no
## path the engine can open).

const COPY_BYTES := 1 << 20
var _guitar: Node
## Where the file being written goes; empty when none is.
var _target := ""
## Whether that is a ZIP of layers.
var _layers := false
## Packs the layers: minutes of sound would hold up the screen.
var _packing := Thread.new()

signal message(text: String)


func setup(guitar: Node) -> void:
	_guitar = guitar
	_guitar.exported.connect(_on_exported)


func export_part(slot: int, name: String) -> void:
	_ask_where(name, func(path: String) -> void: _guitar.export_part(slot, path))


## `parts` as slot, times, slot, times, ...
func export_song(parts: PackedInt32Array, name: String) -> void:
	_ask_where(name if name != "" else "Song", func(path: String) -> void: _guitar.export_song(parts, path))


func export_layers(slot: int, name: String) -> void:
	_ask_where(tr("%s layers") % name, func(folder: String) -> void: _guitar.export_layers(slot, folder), true)


## `write` gets the file the engine writes to; with `layers`, a folder for several.
func _ask_where(name: String, write: Callable, layers := false) -> void:
	if _target != "":
		message.emit("Another file is still being written.")
		return
	if not DisplayServer.has_feature(DisplayServer.FEATURE_NATIVE_DIALOG_FILE):
		message.emit("Saving files is not possible on this device.")
		return
	var folder := OS.get_system_dir(OS.SYSTEM_DIR_MUSIC)
	DisplayServer.file_dialog_show(tr("Export layers") if layers else tr("Export as WAV"), folder,
		name.validate_filename() + (".zip" if layers else ".wav"), false, DisplayServer.FILE_DIALOG_MODE_SAVE_FILE,
		["*.zip;ZIP archive;application/zip" if layers else "*.wav;WAV audio;audio/wav"],
		func(chosen: bool, paths: PackedStringArray, _filter: int) -> void:
			if chosen and not paths.is_empty():
				write_to(paths[0], write, layers))


func write_to(target: String, write: Callable, layers := false) -> void:
	# An interrupted export may have left tracks from a different song.
	if layers:
		var error := _clear_layer_folder()
		if error != OK:
			message.emit(tr("Not exported: %s") % error_string(error))
			return
	_target = target
	_layers = layers
	message.emit("Writing the layers …" if layers else "Writing the WAV file …")
	write.call(_layer_folder() if layers else _rendered())


func _on_exported(error: String) -> void:
	if not _layers:
		_finish(copy(_rendered(), _target) if error == "" else error)
		return
	var target := _target
	_packing.start(func() -> void:
		var failed := error if error != "" else _pack(_layer_folder(), _rendered())
		if failed == "":
			failed = copy(_rendered(), target)
		_clear_layer_folder()
		_finish.call_deferred(failed))


static func _clear_layer_folder() -> Error:
	var folder := _layer_folder()
	if not DirAccess.dir_exists_absolute(folder):
		return OK
	for file in DirAccess.get_files_at(folder):
		DirAccess.remove_absolute(folder.path_join(file))
	return DirAccess.remove_absolute(folder)


func _exit_tree() -> void:
	if _packing.is_started():
		_packing.wait_to_finish()


func _finish(error: String) -> void:
	if _packing.is_started():
		_packing.wait_to_finish()
	DirAccess.remove_absolute(_rendered())
	message.emit(tr("Exported: %s") % _target.uri_decode().get_file() if error == ""
		else tr("Not exported: %s") % error)
	_target = ""


## Puts the files of `folder` into the ZIP file `to`; the error or "".
static func _pack(folder: String, to: String) -> String:
	var zip := ZIPPacker.new()
	var error := zip.open(to)
	for name in DirAccess.get_files_at(folder):
		if error != OK:
			break
		var file := FileAccess.open(folder.path_join(name), FileAccess.READ)
		if file == null:
			error = FileAccess.get_open_error()
			break
		error = zip.start_file(name)
		while error == OK and file.get_position() < file.get_length():
			var chunk := file.get_buffer(COPY_BYTES)
			error = zip.write_file(chunk) if not chunk.is_empty() else ERR_FILE_CANT_READ
		zip.close_file()
	var closed := zip.close()
	if error != OK or closed != OK:
		return error_string(error if error != OK else closed)
	return "" if _is_whole(to, folder) else "the file was not written completely"


## Whether the ZIP file holds every file of `folder`: ZIPPacker doesn't tell when the device is full.
static func _is_whole(path: String, folder: String) -> bool:
	var zip := ZIPReader.new()
	if zip.open(path) != OK:
		return false
	for name in DirAccess.get_files_at(folder):
		# Empty when the checksum is wrong.
		if zip.read_file(name).size() != FileAccess.get_size(folder.path_join(name)):
			return false
	return true


static func _rendered() -> String:
	return OS.get_user_data_dir().path_join("export.wav")


static func _layer_folder() -> String:
	return OS.get_user_data_dir().path_join("export_layers")


## Copies a file, also to or from a place Android's file dialog gave; the error or "". A file it replaces stays
## until the copy is complete, except on Android: what its dialog gave can't be renamed.
static func copy(from: String, to: String) -> String:
	if to.begins_with("content://") or not FileAccess.file_exists(to):
		return _write(from, to)
	var part := to + ".saving"
	var n := 1
	while FileAccess.file_exists(part) or DirAccess.dir_exists_absolute(part):
		n += 1
		part = "%s.saving%d" % [to, n]
	var error := _write(from, part)
	if error == "":
		var renamed := DirAccess.rename_absolute(part, to)
		error = error_string(renamed) if renamed != OK else ""
	if error != "":
		DirAccess.remove_absolute(part)
	return error


static func _write(from: String, to: String) -> String:
	var source := FileAccess.open(from, FileAccess.READ)
	if source == null:
		return error_string(FileAccess.get_open_error())
	var target := FileAccess.open(to, FileAccess.WRITE)
	if target == null:
		return error_string(FileAccess.get_open_error())
	while source.get_position() < source.get_length():
		var chunk := source.get_buffer(COPY_BYTES)
		if chunk.is_empty():
			return "the file can't be read to its end"
		if not target.store_buffer(chunk):
			return error_string(target.get_error())
	var size := source.get_length()
	target.close()
	# What didn't fit on the device may only show once the file is closed.
	var written := FileAccess.open(to, FileAccess.READ)
	if written == null or written.get_length() != size:
		return "the file was not written completely"
	return ""
