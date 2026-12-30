extends RefCounted
## Smooth the microphone and output meters before driving the flower shader.

## One for each place of a petal on one side of the flower: 13 in front, those behind between them.
const BINS := 27
const POINTS := 128
var _spectrum := PackedFloat32Array()
## The strongest band of late: what stands out against it makes the long petals, however loud the guitar is.
var _strongest := 0.4
var _wave := PackedFloat32Array()
var _wave_peak := 0.05
var _rms := 0.0
var _out_rms := 0.0


func _init() -> void:
	_spectrum.resize(BINS)
	_wave.resize(POINTS)


func update(guitar: Node, mat: ShaderMaterial, delta: float) -> void:
	var a: PackedFloat32Array = guitar.analyze(BINS, POINTS)
	_rms = lerpf(_rms, a[0], 1.0 - exp(-delta * 6.0))
	_out_rms = lerpf(_out_rms, a[1 + BINS + POINTS], 1.0 - exp(-delta * 6.0))
	var rise := 1.0 - exp(-delta * 22.0)
	var fall := 1.0 - exp(-delta * 2.5)
	var petal_fall := 1.0 - exp(-delta * 4.0)
	var strongest := 0.4
	for i in BINS:
		strongest = maxf(strongest, a[1 + i])
	_strongest = lerpf(_strongest, strongest, 1.0 - exp(-delta * (14.0 if strongest > _strongest else 0.8)))
	for i in BINS:
		var v := minf(a[1 + i] * pow(a[1 + i] / _strongest, 1.5), 1.0)
		_spectrum[i] = lerpf(_spectrum[i], v, rise if v > _spectrum[i] else petal_fall)
	var peak := 0.0
	for i in POINTS:
		peak = maxf(peak, absf(a[1 + BINS + i]))
	_wave_peak = maxf(lerpf(_wave_peak, peak, fall), 0.05)
	var glide := 1.0 - exp(-delta * 8.0)
	for i in POINTS:
		_wave[i] = lerpf(_wave[i], a[1 + BINS + i] / _wave_peak, glide)

	mat.set_shader_parameter("rms", _rms)
	mat.set_shader_parameter("out_rms", _out_rms)
	mat.set_shader_parameter("spectrum", _spectrum)
	mat.set_shader_parameter("wave", _wave)
