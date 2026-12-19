"""Marks in each record how long Studio agrees with itself about each part.

python agree.py <folder of a second recording> [<folder of a third> ...]

Studio does not play a place the same way twice: a part that tumbles or is struck
ends somewhere else each time. This reads record/ and the same stations recorded
again, and writes into each file of record/ one line per part:

    A,<id>,<seconds>

The recordings keep the part within TOLERANCE of each other until then, 20 if they
never part. What a part does after that is chance, and nothing should be held to it.
"""

import math
import pathlib
import sys

HERE = pathlib.Path(__file__).parent / "record"
STEP = 0.05


def tolerance(travelled, speed):
    """How far apart two recordings may have a part: a quarter stud, a twentieth of
    how far it has gone, and how far it goes in a fiftieth of a second."""
    return 0.25 + 0.05 * travelled + 0.02 * speed


def load(path):
    """Each part's samples by name, (time, position or None once destroyed), and
    how many whole seconds the recording ran."""
    names, tracks, time, end = {}, {}, 0.0, 0.0
    for line in path.read_text(encoding="utf-8").splitlines():
        fields = line.split(",")
        if fields[0] == "P":
            names[fields[1]] = ",".join(fields[2:])
        elif fields[0] == "I" and fields[1] == "simulated_seconds":
            end = float(fields[2])
        elif fields[0] == "T":
            time = float(fields[1])
        elif fields[0] == "M":
            position = tuple(float(n) for n in fields[2:5])
            tracks.setdefault(names[fields[1]], []).append((time, position))
        elif fields[0] == "X":
            tracks.setdefault(names[fields[1]], []).append((time, None))
    return names, tracks, math.floor(end)


def sampler(track):
    """A function giving the part's position at a time, between samples in a
    straight line. A part with no line at a time has not moved since its last."""
    at = 0

    def position(time):
        nonlocal at
        while at + 1 < len(track) and track[at + 1][0] <= time:
            at += 1
        when, here = track[at]
        if here is None or at + 1 == len(track):
            return here
        then, there = track[at + 1]
        # The next line is the first sample at which it had moved again: it was
        # still here one sample before that.
        still = max(when, then - STEP)
        if there is None or time <= still:
            return here
        part = (time - still) / (then - still)
        return tuple(a + (b - a) * part for a, b in zip(here, there))

    return position


def main():
    others = [pathlib.Path(folder) for folder in sys.argv[1:]]
    for record in sorted(HERE.glob("*.csv")):
        names, first, end = load(record)
        runs = [first] + [load(other / record.name)[1] for other in others]
        agreed = {}
        for identifier, name in names.items():
            samplers = [sampler(run[name]) for run in runs]
            travelled, before, until = 0.0, samplers[0](0.0), end
            for step in range(round(end / STEP) + 1):
                time = step * STEP
                places = [position(time) for position in samplers]
                gone = [place is None for place in places]
                if any(gone):
                    if not all(gone):
                        until = max(0.0, time - STEP)
                    break
                speed = math.dist(places[0], before) / STEP
                travelled += math.dist(places[0], before)
                before = places[0]
                apart = max(math.dist(a, b) for a in places for b in places)
                if apart > tolerance(travelled, speed):
                    until = max(0.0, time - STEP)
                    break
            agreed[identifier] = until
        lines = [
            line
            for line in record.read_text(encoding="utf-8").splitlines()
            if not line.startswith("A,")
        ]
        lines += [f"A,{identifier},{until:.2f}" for identifier, until in agreed.items()]
        record.write_text("\n".join(lines) + "\n", encoding="utf-8", newline="\n")
        whole = sum(1 for until in agreed.values() if until >= end - STEP)
        mean = sum(agreed.values()) / max(len(agreed), 1)
        print(f"{record.stem}: {whole} of {len(agreed)} agree throughout, mean {mean:.1f} s")


main()
