"""Loads the accompaniments of GuitarSet (Q. Xi et al., CC BY 4.0, https://zenodo.org/records/3371780) into the folder
given: `wav/*.wav`, and `truth.tsv` with name, BPM, beats per bar, bars, start, end and key of each. Once it is there,
it is not loaded again."""
import hashlib
import json
import re
import sys
import urllib.request
import zipfile
from pathlib import Path

URL = "https://zenodo.org/api/records/3371780/files/%s/content"
MD5 = {
    "annotation.zip": "b39b78e63d3446f2e54ddb7a54df9b10",
    "audio_mono-mic.zip": "275966d6610ac34999b58426beb119c3",
}
TAKE = re.compile(r"(?:.*/)?(\d\d_\w+-(\d+)-[A-G][b#]?_comp)(_mic\.wav|\.jams)")


def load(folder: Path, name: str) -> Path:
    path, part = folder / name, folder / (name + ".part")
    if path.exists():
        return path
    md5, done = hashlib.md5(), 0
    with urllib.request.urlopen(URL % name) as source, part.open("wb") as file:
        size = int(source.headers.get("Content-Length") or 0)
        while block := source.read(1 << 22):
            file.write(block)
            md5.update(block)
            done += len(block)
            print(f"\r{name}: {done >> 20} of {size >> 20} MB", end="", file=sys.stderr)
    print(file=sys.stderr)
    if md5.hexdigest() != MD5[name]:
        part.unlink()
        sys.exit(f"{name} arrived damaged: please try again")
    return part.rename(path)


def takes(archive: zipfile.ZipFile):
    """The accompaniments in it: name, BPM, content. The rest are solos."""
    for entry in sorted(archive.namelist()):
        if (take := TAKE.fullmatch(entry)) and not entry.startswith("__"):
            yield take[1], int(take[2]), archive.read(entry)


def truth(name: str, bpm: int, jams: bytes) -> str:
    found = {}
    for a in json.loads(jams)["annotations"]:
        found.setdefault(a["namespace"], a["data"])
    beats, keys = found["beat_position"], found["key_mode"]
    if isinstance(beats, dict):
        beats = [dict(zip(beats, values)) for values in zip(*beats.values())]
    key = keys["value"][0] if isinstance(keys, dict) else keys[0]["value"]
    ones = [b["time"] for b in beats if b["value"]["position"] == 1]
    meter = int(beats[0]["value"]["num_beats"])
    return "\t".join(map(str, [name, bpm, meter, len(ones), ones[0], ones[-1] + 60 * meter / bpm, key])) + "\n"


def main(folder: Path) -> None:
    if (folder / "truth.tsv").exists():
        return
    (folder / "wav").mkdir(parents=True, exist_ok=True)
    print("GuitarSet is loaded once, 700 MB", file=sys.stderr)
    audio = load(folder, "audio_mono-mic.zip")
    with zipfile.ZipFile(audio) as archive:
        for name, _, wav in takes(archive):
            (folder / "wav" / (name + ".wav")).write_bytes(wav)
    with zipfile.ZipFile(load(folder, "annotation.zip")) as archive:
        rows = [truth(*take) for take in takes(archive)]
    # Last: with it, everything is there.
    (folder / "truth.tsv").write_text("".join(rows))
    audio.unlink()


main(Path(sys.argv[1]))
