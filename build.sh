#!/bin/sh
# Usage: ./build.sh test | test-all | test-ui | test-app | guitarset | demo | demo-video | screenshots | godot | desktop | android | release | aab | install | log | version | pot | licenses
# licenses: writes the license texts of the crates for the app, as desktop, android and release do; needs cargo-about.
# pot: collects the texts of the app in godot/translations/groovetrace.pot, for translators.
# test: the quick tests; test-all: also the slow ones and the whole app. ONLY=fine_cut,trim: parts of test-app,
# which otherwise runs its groups of parts at the same time.
# guitarset: length, tempo and key on 180 recordings of real guitarists, against what was found so far; loads them
# the first time, 700 MB, into build/guitarset.
# desktop: the app for this computer (macOS arm64, Linux x86_64, Windows x86_64 in Git Bash), packed in build/.
# android: debug APK in build/; install: also installs it. demo: renders build/demo-*.wav to listen to.
# demo-video: plays the loops in the folder STEMS on the app, in a window, and films it: build/demo-song.mp4 and
# build/demo-metronome.mp4, seen from the front, and build/demo-social.mp4, 35 s with a moving camera. VIDEOS=song:
# only that one. Needs uv.
# screenshots: pictures of the app for the store, in build/screenshots/; opens a window for a minute. LOCALE=de:
# in German, in build/screenshots-de/.
# release: signed with GODOT_ANDROID_KEYSTORE_RELEASE_PATH / _USER / _PASSWORD. The version comes from
# rust/Cargo.toml; bump it, then tag the release as v<version>. version/code is major*10000 + minor*100 + patch,
# so minor and patch must stay below 100.
# Without them, asks once for the password and keeps it in ~/.config/groovetrace/signing.env.
# aab: build/groovetrace.aab for Google Play, signed like release. Gradle builds it, and the first time loads what
# is missing in the Android SDK.
set -eu
cd "$(dirname "$0")"
GODOT="${GODOT:-godot}"
NDK="${ANDROID_NDK_HOME:-/opt/homebrew/share/android-commandlinetools/ndk/29.0.14206865}"
APK=build/groovetrace.apk
AAB=build/groovetrace.aab
LIB=libguitar_pal_godot

# Godot extension for this computer; $1: Cargo features.
build_lib() {
    case "$(uname -s)" in
        Darwin) os=macos; file=$LIB.dylib ;;
        Linux) os=linux; file=$LIB.so ;;
        MINGW* | MSYS*) os=windows; file=${LIB#lib}.dll ;;
        *) echo "unsupported OS: $(uname -s)" >&2; exit 1 ;;
    esac
    (cd rust && cargo build --release -p guitar_godot --features "${1:-}")
    mkdir -p "godot/bin/$os"
    # A new file, not an overwrite: macOS kills a process that maps a signed library changed in place.
    rm -f "godot/bin/$os/$file"
    cp "rust/target/release/$file" "godot/bin/$os/"
    (cd godot && "$GODOT" --headless --import)
}

run_godot() {
    build_lib
    "$GODOT" --path godot
}

# Godot can report a failed export with exit code 0; packing the missing files then stops the script.
build_desktop() {
    sync_version
    licenses
    build_lib
    rm -rf "build/$os"
    mkdir -p "build/$os"
    case "$os" in
        macos)
            (cd godot && "$GODOT" --headless --export-release macOS)
            # Godot's template is universal, the extension arm64 only: without this an Intel Mac starts a broken app.
            app="build/macos/GrooveTrace.app"
            exe="$app/Contents/MacOS/$(defaults read "$PWD/$app/Contents/Info" CFBundleExecutable)"
            lipo "$exe" -thin arm64 -output "$exe"
            codesign --force --sign - --preserve-metadata=identifier,entitlements,flags "$app"
            codesign --verify --deep --strict "$app"
            ditto -c -k --keepParent "$app" build/groovetrace-macos-arm64.zip ;;
        linux)
            (cd godot && "$GODOT" --headless --export-release Linux)
            strip --strip-debug "build/linux/$file"
            tar -czf build/groovetrace-linux-x86_64.tar.gz -C build/linux groovetrace.x86_64 "$file" ;;
        windows)
            (cd godot && "$GODOT" --headless --export-release Windows)
            (cd build/windows && powershell -NoProfile -Command \
                "Compress-Archive -Force -ErrorAction Stop -Path groovetrace.exe,$file -DestinationPath ../groovetrace-windows-x86_64.zip") ;;
    esac
}

# The screens, without a window or the audio engine. A script error doesn't fail Godot, hence the look at its output.
test_ui() {
    # Without any library Godot reports an error at each start.
    ls godot/bin/*/*"${LIB#lib}".* > /dev/null 2>&1 || build_lib emulated > /dev/null
    (cd godot && "$GODOT" --headless --import > /dev/null 2>&1) || true
    godot_test ui_test "UI tests: ok" --quit-after 5000
}

# The real app with the real engine on an emulated audio device: presses every control and measures the sound.
test_app() {
    build_lib emulated > /dev/null
    if [ -n "${ONLY:-}" ]; then
        godot_test app_test "App tests: ok"
        return
    fi
    logs=$(mktemp -d); groups=8; running=; failed=
    for group in $(seq $groups); do
        GROUP=$group/$groups RUN=_$group LOG=$logs/$group godot_test app_test "App tests: ok" > /dev/null &
        running="$running $!"
    done
    for pid in $running; do wait "$pid" || failed=1; done
    sed -n 's/^control pressed: //p' "$logs"/* | sort -u > "$logs/pressed"
    never=$(sed -n 's/^control seen: //p' "$logs"/[0-9]* | sort -u | comm -23 - "$logs/pressed")
    if [ -n "$failed" ] || [ -n "$never" ]; then
        [ -z "$never" ] || echo "never pressed: $never" >&2
        echo "the output of each group is in $logs" >&2
        exit 1
    fi
    rm -r "$logs"
    echo "App tests: ok"
}

# Runs godot/tests/$1.gd, which ends with the line $2; the rest goes to Godot.
godot_test() {
    name=$1; ok=$2; status=0; shift 2
    # A log of its own: the app keeps only its last few, and these would push out those of real use.
    mkdir -p build/test-logs
    out=$("$GODOT" --headless --language en --path godot --log-file "$PWD/build/test-logs/$name${RUN:-}.log" \
        --script "res://tests/$name.gd" "$@" 2>&1) || status=$?
    [ -z "${LOG:-}" ] || echo "$out" > "$LOG"
    if [ "$status" -ne 0 ] || ! echo "$out" | grep -q "^$ok\$" || echo "$out" | grep -Eq '^(SCRIPT )?ERROR:'; then
        echo "$out" | grep -v '^control ' >&2
        echo "$name failed (exit status $status)" >&2
        exit 1
    fi
    echo "$ok"
}

guitarset() {
    python3 rust/guitar_pal/examples/guitarset/prepare.py build/guitarset
    (cd rust && cargo run -q --release -p guitar_pal --example guitarset -- ../build/guitarset)
}

demo() {
    mkdir -p build
    render() { (cd rust && cargo run -q --release -p dsp --example render -- "$@"); }
    render ../build/demo-dry.wav --reverb_mix 0
    render ../build/demo-hall.wav --reverb_mix 0.4 --room 0.8 --decay_s 2.5
    render ../build/demo-room-echo.wav --reverb_mix 0.25 --room 0.3 --decay_s 1.0 --echo_mix 0.35 --echo_ms 420
}

demo_video() {
    [ -d "${STEMS:-}" ] || { echo "STEMS: the folder with verse.wav, verse-bass.wav, verse-melody.wav, chorus.wav, chorus-melody.wav" >&2; exit 1; }
    film=$(mktemp -d)
    build_lib emulated
    status=0
    for video in ${VIDEOS:-song metronome social}; do
        mkdir "$film/$video"
        VIDEO="$video" OUT="$film/$video" "$GODOT" --language en --path godot --script res://tests/demo_video.gd || status=$?
    done
    # The app must not keep the emulated devices.
    build_lib
    [ "$status" -eq 0 ] || { echo "demo_video failed, its frames are in $film" >&2; exit 1; }
    mkdir -p build
    for video in ${VIDEOS:-song metronome social}; do
        camera=
        [ "$video" != social ] || camera=camera
        uv run --script godot/tests/demo_video.py "$film/$video" "build/demo-$video.mp4" $camera
    done
    echo "the frames are in $film"
}

screenshots() {
    shots="$PWD/build/screenshots${LOCALE:+-$LOCALE}"
    mkdir -p "$shots"
    build_lib emulated
    status=0
    out=$(RUN=_shots OUT="$shots" "$GODOT" --language "${LOCALE:-en}" --path godot --script res://tests/screenshots.gd 2>&1) || status=$?
    # The app must not keep the emulated devices.
    build_lib
    if [ "$status" -ne 0 ] || ! echo "$out" | grep -q '^Screenshots: ok$' || echo "$out" | grep -Eq '^(SCRIPT )?ERROR:'; then
        echo "$out" >&2
        exit 1
    fi
    echo "the pictures are in $shots"
}

version() {
    sed -n 's/^version = "\(.*\)"/\1/p' rust/Cargo.toml | head -n 1
}

# Takes a while, so only when a dependency or the template changed.
licenses() {
    out=godot/bin/licenses.txt
    for source in rust/Cargo.lock rust/about.toml rust/about.hbs; do
        [ "$out" -nt "$source" ] || { stale=1; break; }
    done
    [ -n "${stale:-}" ] || return 0
    mkdir -p godot/bin
    # Written aside first: a failed run must not leave a file that looks new.
    (cd rust && cargo about generate --locked --fail -m guitar_godot/Cargo.toml -c about.toml \
        -o ../$out.new about.hbs)
    mv "$out.new" "$out"
}

# Writes the Cargo version into the export presets.
sync_version() {
    v=$(version)
    code=$(echo "$v" | awk -F. '/^[0-9]+\.[0-9]+\.[0-9]+$/ && $2 < 100 && $3 < 100 {
        code = $1 * 10000 + $2 * 100 + $3
        if (code <= 2100000000) { printf "%d\n", code; ok = 1 }
    } END { exit !ok }') || {
        echo "version $v needs the form major.minor.patch, minor and patch below 100, code at most 2100000000" >&2
        exit 1
    }
    sed -E "s/^version\/name=.*/version\/name=\"$v\"/; s/^version\/code=.*/version\/code=$code/
        s/^(application\/(short_|file_|product_)?version)=.*/\1=\"$v\"/" \
        godot/export_presets.cfg > godot/export_presets.cfg.tmp
    mv godot/export_presets.cfg.tmp godot/export_presets.cfg
}

# Godot extension for arm64 Android.
build_android_lib() {
    sync_version
    licenses
    export ANDROID_NDK_HOME="$NDK"
    (cd rust && cargo ndk -t arm64-v8a --platform 26 build --release -p guitar_godot)
    mkdir -p godot/bin/android build
    out=rust/target/aarch64-linux-android/release
    # The unstripped library stays in $out, for ndk-stack.
    strip=$(ls "$NDK"/toolchains/llvm/prebuilt/*/bin/llvm-strip | head -n 1)
    "$strip" --strip-debug -o "godot/bin/android/$LIB.so" "$out/$LIB.so"
    (cd godot && "$GODOT" --headless --import)
}

build_android() {
    build_android_lib
    (cd godot && "$GODOT" --headless "--${EXPORT:-export-debug}" Android)
}

# In a terminal, asks for the password the first time and keeps it in a file only this user can read.
signing() {
    [ -z "${GODOT_ANDROID_KEYSTORE_RELEASE_PATH:-}" ] || return 0
    env_file="$HOME/.config/groovetrace/signing.env"
    if [ ! -f "$env_file" ] && [ -t 0 ]; then ask_signing; fi
    [ ! -f "$env_file" ] || . "$env_file"
}

ask_signing() {
    keystore="$HOME/guitar_pal-release.keystore"
    [ -f "$keystore" ] || { echo "no $keystore" >&2; exit 1; }
    printf 'Password of %s (asked only once): ' "$keystore"
    trap 'stty echo; exit 1' INT TERM
    stty -echo; IFS= read -r password; stty echo; echo
    trap - INT TERM
    alias=$(PW="$password" keytool -list -keystore "$keystore" -storepass:env PW 2>/dev/null |
        sed -n 's/^\([^,]*\),.*PrivateKeyEntry.*/\1/p' | head -n 1)
    [ -n "$alias" ] || { echo "wrong password, nothing saved" >&2; exit 1; }
    quoted() { printf %s "$1" | sed "s/'/'\\\\''/g; 1s/^/'/; \$s/\$/'/"; }
    mkdir -p "$(dirname "$env_file")"
    (umask 077; for pair in "PATH=$(quoted "$keystore")" "USER=$(quoted "$alias")" "PASSWORD=$(quoted "$password")"; do
        printf 'export GODOT_ANDROID_KEYSTORE_RELEASE_%s\n' "$pair"
    done > "$env_file")
    echo "saved in $env_file"
}

build_aab() {
    signing
    : "${GODOT_ANDROID_KEYSTORE_RELEASE_PATH:?is not set, see the top of build.sh}"
    : "${GODOT_ANDROID_KEYSTORE_RELEASE_USER:?is not set}" "${GODOT_ANDROID_KEYSTORE_RELEASE_PASSWORD:?is not set}"
    build_android_lib
    rm -f "$AAB"
    (cd godot && "$GODOT" --headless --install-android-build-template --export-release "Android Play")
    # Godot can report a failed export with exit code 0.
    [ -s "$AAB" ] || { echo "the export wrote no $AAB" >&2; exit 1; }
}

# Godot stops the adb server after an export; a phone on Wi-Fi is back a moment after the next start.
install_apk() {
    tries=20
    until adb get-state > /dev/null 2>&1 || [ "$tries" -eq 0 ]; do
        tries=$((tries - 1))
        sleep 0.5
    done
    adb install -r "$APK"
}

case "${1:-}" in
    test) test_ui; (cd rust && cargo test --workspace) ;;
    # Everything but the measurements, which print numbers instead of checking them.
    test-all) test_ui; test_app; (cd rust && cargo test --workspace -- --include-ignored --skip measure_) ;;
    test-ui) test_ui ;;
    test-app) test_app ;;
    guitarset) guitarset ;;
    demo) demo ;;
    demo-video) demo_video ;;
    screenshots) screenshots ;;
    godot) run_godot ;;
    desktop) build_desktop ;;
    android) build_android ;;
    release) signing; EXPORT=export-release build_android ;;
    aab) build_aab ;;
    version) version ;;
    licenses) licenses ;;
    pot) python3 godot/translations/make_pot.py ;;
    # A standalone call, so `set -e` stops on a failed build instead of installing an old APK.
    install) build_android && install_apk ;;
    log) adb logcat -s guitar_pal godot ;;
    *) echo "usage: $0 test | test-all | test-ui | test-app | guitarset | demo | demo-video | screenshots | godot | desktop | android | release | aab | install | log | version | pot | licenses" >&2; exit 1 ;;
esac
