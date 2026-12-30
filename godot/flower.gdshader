shader_type canvas_item;

// A flower with a loudspeaker at its heart, moved by the microphone: loudness, FFT spectrum (70 Hz .. 5 kHz,
// 0..1, one level per petal) and waveform (-1..1); the water around it by the output's loudness (`out_rms`), e.g. a loop playing.
// After the visuals of flono (same author). Drawn in grey, then inked with `tint`, the colour of what plays, the
// brightest spots in the logo's cream. `rim_glow` brightens the speaker's rim.
uniform vec4 tint : source_color = vec4(0.03, 0.4, 0.41, 1.0);
uniform float rim_glow = 1.0;
// Where the flower sits, in UV.
uniform vec2 flower_at = vec2(0.5, 0.2);
uniform float rms = 0.0;
uniform float out_rms = 0.0;
uniform float spectrum[27];
uniform float wave[128];
// Random values for `noise`: working them out for each pixel took a weak phone half the time for a picture.
uniform sampler2D dots : repeat_enable, filter_linear;

const vec3 CREAM = vec3(0.99, 0.957, 0.898);
// The grey everything is drawn in.
const float GREY = 0.62;
const float PETALS = 26.0;
// No petal reaches further out than this.
const float LONGEST = 0.31;

float wave_at(float u) {
	float x = clamp(u, 0.0, 1.0) * 127.0;
	int i = int(floor(x));
	return mix(wave[i], wave[min(i + 1, 127)], fract(x));
}

float wave_soft(float u) {
	float d = 1.5 / 127.0;
	return (wave_at(u - d) + 2.0 * wave_at(u) + wave_at(u + d)) * 0.25;
}

float spec_at(float t) {
	float x = clamp(t, 0.0, 1.0) * 26.0;
	int i = int(floor(x));
	return mix(spectrum[i], spectrum[min(i + 1, 26)], fract(x));
}

float hash(vec2 p) {
	p = fract(p * vec2(123.34, 456.21));
	p += dot(p, p + 45.32);
	return fract(p.x * p.y);
}

float noise(vec2 p) {
	vec2 i = floor(p);
	vec2 f = p - i;
	vec2 u = f * f * (3.0 - 2.0 * f);
	return textureLod(dots, (i + u + 0.5) / vec2(textureSize(dots, 0)), 0.0).r;
}

// Light on water: two layers of warped noise, sharpened into thin bright lines.
float shimmer(vec2 uv, float time) {
	vec2 q = vec2(noise(uv * 3.0 + time), noise(uv * 3.0 - time + 7.3));
	float a = noise(uv * 5.0 + 2.0 * q + vec2(time * 0.7, -time * 0.4));
	float b = noise(uv * 8.0 - 1.5 * q + vec2(-time * 0.5, time * 0.6) + 3.1);
	return pow(1.0 - abs(a - b), 12.0);
}

// How far the loudspeaker cone bulges at angle a: follows the waveform, like the old membrane lines.
float cone_bulge(float a, float amp) {
	float m = 0.5 - 0.5 * cos(a);
	float idle = 0.5 * cos(3.0 * a + TIME * 0.23) + 0.35 * cos(5.0 * a - TIME * 0.31)
		+ 0.8 * (noise(vec2(m * 6.0, TIME * 0.25)) - 0.5);
	float wob = 0.25 * (noise(vec2(m * 4.5, TIME * 0.3)) - 0.5);
	return amp * (wave_soft(0.05 + 0.4 * m) + wob) + 0.02 * idle;
}

// Cone height over x = r / R: dust cap, ribbed cone, rolled surround; it pumps with the bass.
float cone_h(float x, float bulge, float ribs, float pump) {
	bulge *= smoothstep(0.26, 0.45, x) * smoothstep(0.88, 0.68, x);
	float h;
	if (x < 0.28) {
		h = 0.1 + 0.15 * sqrt(1.0 - x * x / (0.28 * 0.28));
	} else if (x < 0.88) {
		float c = (x - 0.28) / 0.6;
		h = -0.25 * (1.0 - c) + ribs * sin((x - 0.6 * bulge) * TAU * 3.5) * sin(PI * c);
	} else {
		h = 0.09 * sin(PI * clamp((x - 0.88) / 0.12, 0.0, 1.0));
	}
	return h + bulge + pump * 0.12 * smoothstep(1.0, 0.88, x);
}

// One whorl of petals: x = mask, y = position along the petal (0 root .. 1 tip), z = rim, w = vein.
// `shade` is the shadow it casts. The shorter a petal, the more its shadow blurs.
vec4 petal_layer(float psi, float r, float rr, float phase, float reach, out float shade) {
	float step_a = TAU / PETALS;
	float bend = 0.5 * (r - rr) * sin(TIME * 0.3 + phase * 7.0 + r * 6.0);
	float a = psi + phase + bend;
	float idx = round(a / step_a);
	float centre = idx * step_a - phase;
	float s = spec_at(abs(centre) / PI);
	float lobe = pow(abs(cos(a * PETALS * 0.5)), 1.3);
	float len = (0.025 + 0.16 * s) * reach * (0.85 + 0.3 * noise(vec2(idx * 3.1, TIME * 0.15)));
	float edge = rr + 0.006 + len * lobe;
	float along = r - rr;
	float crisp = smoothstep(0.035, 0.12, len);
	const float soft = 0.0022;
	float wide = mix(0.045, 0.014, crisp);
	shade = smoothstep(edge + wide, edge - 0.3 * wide, r) * mix(0.45, 0.8, crisp);
	float mask = smoothstep(edge + soft, edge - soft, r) * smoothstep(-0.006, 0.004, along);
	float tip = clamp(along / max(edge - rr, 1e-3), 0.0, 1.0);
	float x = fract(a / step_a + 0.5) - 0.5;
	float vein = exp(-x * x * 500.0) * tip * (1.0 - tip) * 4.0;
	float rim = exp(-abs(r - edge) * mix(170.0, 230.0, crisp)) * mix(0.8, 1.0, crisp) * smoothstep(0.0, 0.01, along);
	return vec4(mask, tip, rim, vein);
}

void fragment() {
	vec2 res = 1.0 / SCREEN_PIXEL_SIZE;
	// As large as the height allows, but on screens taller than 9:16 no wider than the screen.
	float aspect = res.x / res.y;
	vec2 p = (UV - flower_at) * vec2(aspect, 1.0) * max(1.0, 0.5625 / aspect);
	float r = length(p);
	// 0 at the bottom (lows) .. 1 at the top (highs), mirrored left/right.
	float psi = atan(p.x, p.y);

	float loud = clamp(rms * 9.0, 0.0, 2.0);
	float flow = clamp(out_rms * 9.0, 0.0, 2.0);
	float ring_r = 0.12 + 0.03 * loud;
	vec2 dir = p / max(r, 1e-4);
	float rr = ring_r + 0.004 * sin(TIME * 0.4);

	// Water: drifting shimmer, pushed outwards by slow ripples from the flower.
	float ripple = sin(r * 38.0 - TIME * 1.1);
	float ripple_amt = (0.3 + 0.9 * flow) * smoothstep(rr, rr + 0.12, r) * exp(-r * 2.5);
	vec2 wuv = p * 1.3 + dir * 0.012 * ripple * ripple_amt;
	float caus = r < rr - 0.004 ? 0.0 : shimmer(wuv, TIME * 0.12);
	float lum = GREY * (0.045 + 0.2 * caus * (1.0 + 0.6 * flow) + 0.03 * flow);
	lum += GREY * 0.05 * pow(0.5 + 0.5 * ripple, 3.0) * ripple_amt;
	lum += GREY * 0.12 * exp(-max(r - rr, 0.0) * 14.0) * (0.4 + 0.6 * loud);

	// Flower: a back whorl peeking between the front petals, both led by the spectrum.
	if (r > rr - 0.006 && r < rr + LONGEST) {
		float step_a = TAU / PETALS;
		float shade;
		vec4 back = petal_layer(psi, r, rr, 0.5 * step_a, 1.2, shade);
		lum *= 1.0 - shade;
		float back_l = GREY * (0.12 + 0.4 * back.y);
		lum = mix(lum, back_l, back.x * 0.9) + back_l * back.z * 0.6;

		vec4 front = petal_layer(psi, r, rr, 0.0, 1.0, shade);
		lum *= 1.0 - shade;
		float front_l = GREY * (0.16 + 1.15 * front.y * front.y + 0.25 * front.w);
		lum = mix(lum, mix(front_l, 1.0, 0.08 * front.y), front.x * 0.92);
		lum += mix(front_l, 1.0, 0.3) * front.z * 0.7;
	}

	// Heart: a loudspeaker, lit from the top left; the shading alone shows its shape and how it moves.
	// Slopes come from finite differences: along the radius on the profile, around it on the bulge.
	if (r < rr + 0.004) {
		float heart = smoothstep(rr + 0.003, rr - 0.003, r);
		float bass = (spectrum[1] + spectrum[2] + spectrum[3] + spectrum[4]) * 0.25;
		float R = rr - 0.004;
		float x = r / R;
		float amp = 0.06 + 0.1 * loud;
		float ribs = 0.003 + 0.02 * min(loud, 1.0);
		float pump = clamp(1.4 * bass + 0.15 * loud, 0.0, 1.5);
		float a = mod(psi + TIME * 0.1 + PI, TAU) - PI;
		float da = 0.02;
		float b0 = cone_bulge(a, amp);
		float h0 = cone_h(x, b0, ribs, pump);
		float dr = (cone_h(x + 0.004, b0, ribs, pump) - h0) / 0.004;
		float dt = (cone_h(x, cone_bulge(a + da, amp), ribs, pump) - h0) / (da * max(x, 0.05));
		vec3 n = normalize(vec3(-(dr * dir + dt * vec2(dir.y, -dir.x)), 1.0));
		vec3 light = normalize(vec3(-0.45, -0.65, 0.6));
		float diff = max(dot(n, light), 0.0);
		float spec = pow(max(dot(n, normalize(light + vec3(0.0, 0.0, 1.0))), 0.0), 40.0);
		float speaker = GREY * (0.05 + 0.32 * diff) + mix(GREY, 1.0, 0.5) * 0.5 * spec;
		lum = mix(lum, speaker, heart);
	}
	lum += GREY * 0.6 * rim_glow * exp(-abs(r - rr) * 220.0 / sqrt(rim_glow));

	lum += GREY * (0.12 + 0.18 * loud) * exp(-r * r * 30.0);

	lum *= mix(0.6, 1.0, smoothstep(0.95, 0.2, r));
	lum = 1.0 - exp(-lum * 1.3);

	vec3 ink = tint.rgb / max(max(tint.r, tint.g), max(tint.b, 0.01));
	ink = mix(vec3(dot(ink, vec3(0.3, 0.6, 0.1))), ink, 0.8);
	vec3 col = lum * mix(ink, CREAM, 0.75 * smoothstep(0.3, 0.8, lum));
	col += (hash(FRAGCOORD.xy + fract(TIME) * 97.0) - 0.5) / 255.0;

	COLOR = vec4(col, 1.0);
}
