#!/bin/bash
# Usage: ./check.sh [quick|full] [--force]
# quick: after every change. full: once before handing over. CI runs `./build.sh test-all` instead: no format, no clippy.
# A step that was green for the same files and command is skipped, so running it twice costs nothing.
# Steps run in a copy (.check/tree): an open app, its data and its build stay untouched.
set -u
unset ONLY # part of the tests must not count as all of them
cd "$(dirname "$0")" || exit 2

# name | seconds until it is killed | files and folders it depends on, . for all | command
# Steps of one group run at the same time. After an update of the tools themselves: --force.
QUICK='
fmt     | 60  | rust | cd rust && cargo fmt --all --check
clippy  | 600 | rust | cd rust && CARGO_TARGET_DIR=target/clippy cargo clippy -q --workspace --all-targets -- -D warnings
rust    | 600 | rust | cd rust && cargo test --workspace --lib --bins --test "[!e]*"
ui      | 600 | godot rust build.sh | ./build.sh test-ui
'
FULL='
slow    | 1500 | rust | cd rust && cargo test --workspace -- --include-ignored --skip measure_
'
# Needs the machine for itself (real-time audio, performance): one after another, after all others.
ALONE='
app     | 900 | godot rust build.sh | ./build.sh test-app
'

mode=quick; force=
for arg in "$@"; do
    case $arg in
        quick|full) mode=$arg ;;
        --force) force=1 ;;
        *) sed -n '2,5s/^# //p' "$0"; exit 2 ;;
    esac
done

mkdir -p .check/tree .check/green .check/log .check/running
echo '*' > .check/.gitignore
if ! mkdir .check/lock 2>/dev/null; then
    echo "another check runs here (or was killed: then remove .check/lock)" >&2; exit 2
fi
trap 'rmdir .check/lock' EXIT
trap stop INT TERM

# Ends what still runs before the lock goes: `limited` leaves its number in .check/running and ends its whole group.
stop() {
    trap '' INT TERM
    while [ -n "$(jobs -pr)" ]; do
        for pid in $(ls .check/running); do kill "$pid" 2>/dev/null; done
        sleep 0.2
    done
    exit 130
}
rm -f .check/running/*

# The files as they are now, uncommitted ones too; what is gone here goes from the copy as well.
# With -z git does not quote names; only a line break in one is not supported.
git ls-files -z -co --exclude-standard | tr '\0' '\n' | LC_ALL=C sort -u | while IFS= read -r f; do
    if [ -f "$f" ]; then printf '%s\n' "$f"; fi
done > .check/files.new
touch .check/files
LC_ALL=C comm -23 .check/files .check/files.new | while IFS= read -r f; do rm -f ".check/tree/$f"; done
mv .check/files.new .check/files
# As ./name: a # or " at the beginning would mean something else to rsync and git.
sed 's|^|./|' .check/files | rsync -ac --files-from=- ./ .check/tree/ || exit 2
(cd .check/tree && sed 's|^|./|' ../files | git hash-object --no-filters --stdin-paths) \
    | paste - .check/files <(perl -lne 'print -x $_ ? "x" : "-"' .check/files) > .check/hashes

# One number for the files in $1.
state() {
    awk -F '\t' -v paths="$1" 'BEGIN { n = split(paths, p, " ") }
        { for (i = 1; i <= n; i++) if (p[i] == "." || $2 == p[i] || index($2, p[i] "/") == 1) { print; next } }' \
        .check/hashes | git hash-object --stdin
}

# Runs a command in a process group of its own and ends all of it after so many seconds.
limited() {
    perl -e '
        my ($s, $cmd) = @ARGV;
        my $mark = "../running/$$";
        open my $f, ">", $mark or die "$mark: $!";
        END { unlink $mark if $mark }
        my $pid = fork() // die "fork: $!";
        if (!$pid) { $mark = ""; setpgrp(0, 0); exec "/bin/bash", "-c", $cmd; exit 127 }
        my $stop = sub { kill "KILL", -$pid; waitpid $pid, 0; exit shift };
        $SIG{ALRM} = sub { print "killed after $s s\n"; $stop->(124) };
        $SIG{TERM} = $SIG{INT} = sub { $stop->(130) };
        alarm $s; waitpid $pid, 0;
        exit($? & 127 ? 128 + ($? & 127) : $? >> 8);
    ' "$1" "$2"
}

step() {
    name=$1; seconds=$2; cmd=$4; begin=$SECONDS
    key="$(state "$3") $cmd"
    # The Rust tests read it: other seeds are another run.
    if [ "$3" = rust ]; then key="$key${REPEAT_SEEDS:+ REPEAT_SEEDS=$REPEAT_SEEDS}"; fi
    if [ -z "$force" ] && [ "$(cat ".check/green/$name" 2>/dev/null)" = "$key" ]; then
        echo "same   $name: green for these files already"; return 0
    fi
    echo "start  $name (at most $seconds s)"
    (cd .check/tree && limited "$seconds" "$cmd") > ".check/log/$name" 2>&1 < /dev/null; status=$?
    if [ $status -eq 0 ]; then
        printf '%s\n' "$key" > ".check/green/$name"
        echo "ok     $name, $((SECONDS - begin)) s"
    else
        rm -f ".check/green/$name"
        echo "FAILED $name, $((SECONDS - begin)) s, status $status; the end of .check/log/$name:"
        tail -n 30 ".check/log/$name" | sed 's/^/       /'
    fi
    return $status
}

failed=
# $1: steps, $2: "together" or "one by one"
group() {
    pids=
    while IFS='|' read -r name seconds paths cmd; do
        name=$(echo $name); seconds=$(echo $seconds); paths=${paths# }; paths=${paths% }; cmd=${cmd# }
        [ -n "$name" ] || continue
        step "$name" "$seconds" "$paths" "$cmd" &
        if [ "$2" = together ]; then pids="$pids $!"; else wait $! || failed=1; fi
    done <<< "$1"
    for pid in $pids; do wait "$pid" || failed=1; done
}

group "$QUICK" together
if [ "$mode" = full ] && [ -z "$failed" ]; then
    group "$FULL" together
    group "$ALONE" "one by one"
fi
[ -z "$failed" ] && echo "$mode: ok, $SECONDS s" || { echo "$mode: FAILED"; exit 1; }
