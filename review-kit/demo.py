#!/usr/bin/env python3
"""Writes an invented, messy, much-used hubba data folder: python3 demo.py DATA_DIR

Five boards, about 330 tasks: finished and archived ones, long and short notes, AI notes,
steps, tags nobody tidied, cards that wait for the person, a private board, a trash and a
task that was changed on two computers. Nothing in it is about a real person or project.
The same every time, except that all dates count back from now.
"""

import json
import random
import sys
import time
from pathlib import Path

R = random.Random(20)
NOW = int(time.time())
DAY = 86400

# name, key prefix, tags with colours, private
BOARDS = [
    ("Larder", "LARD", ["issue", "feature", "UI", "sync", "perf", "docs", "QOL", "release"], False),
    ("Night Bus", "BUS", ["issue", "feature", "art", "sound", "levels", "QOL", "bug"], False),
    ("Cabin", "CABIN", ["errands", "garden", "money", "someday", "call"], True),
    ("Study", "STUDY", ["reading", "exam", "idea"], False),
    ("Scratch", "SCR", ["idea"], False),
]
COLORS = {"feature": 0x3E9BFF, "UI": 0xA371F7, "sync": 0x2BB3B3, "perf": 0xD9B72B, "QOL": 0x3FB27F,
          "art": 0xE05FA6, "sound": 0xF08C3A, "garden": 0x3FB27F, "exam": 0xE5484D}

# Titles are made from these: (tag, pattern), with {a} and {b} from the board's own words.
WORDS = {
    "Larder": ["shopping list", "barcode scanner", "best-before date", "recipe page", "pantry shelf", "unit converter",
               "weekly plan", "share link", "photo import", "search field", "allergy filter", "freezer view",
               "price history", "receipt reader", "settings page", "undo", "widget", "offline mode", "export", "login"],
    "Night Bus": ["ghost passenger", "ticket machine", "rain", "engine sound", "bus stop", "pause menu", "map",
                  "save file", "headlights", "inspector", "radio", "level 3", "level 7", "ending", "controller", "title screen"],
}
PATTERNS = {
    "Larder": [
        ("issue", "{A} is empty after {b} was opened"), ("issue", "{A} forgets its place when the phone turns"),
        ("issue", "Crash: {a} with no network"), ("issue", "{A} shows yesterday's numbers"),
        ("issue", "Two taps on {a} open it twice"), ("feature", "Let {a} remember the last choice"),
        ("feature", "Open {b} from {a}"), ("feature", "Long-press menu on {a}"), ("UI", "{A}: too much text, too small"),
        ("UI", "Line up {a} with {b}"), ("UI", "Dark mode for {a}"), ("perf", "{A} takes a second to open"),
        ("sync", "{A} differs between phone and tablet"), ("QOL", "One tap less to reach {a}"),
        ("docs", "Write down how {a} works"), ("feature", "Try {a} without {b}"),
    ],
    "Night Bus": [
        ("bug", "{A} falls through the floor"), ("issue", "{A} stops after loading a save"), ("art", "Redraw {a}"),
        ("art", "{A} needs a night version"), ("sound", "Quieter {a}"), ("sound", "{A} and {b} play on top of each other"),
        ("levels", "Move {a} closer to the start"), ("levels", "Too dark near {a}"), ("feature", "{A} reacts to {b}"),
        ("QOL", "Skip {a} the second time"), ("feature", "Achievement for {a}"), ("issue", "{A} flickers at 144 Hz"),
    ],
}
PLAIN = {
    "Cabin": """Book the chimney sweep|errands
Compare electricity deals before February|money
Paint for the porch (the grey one, NOT the blue)|errands
Fix the dripping tap in the kitchen|
Measure the window for new blinds|
Cut back the apple tree|garden
Order seeds: beans, dill, sunflowers|garden
Call the insurance people about the roof|call
Return the drill to the neighbour|errands
Sort the box of cables|someday
New batteries in every smoke alarm|errands
Find out why the hallway lamp hums|
Photo wall in the stairs?|someday
Clean the gutters before it freezes|garden
Sell the old bike|money
Descale the coffee machine|
Shelf over the washing machine|someday
Plan the week in the mountains|
Budget for next year|money
Replace the shed lock|errands
Insulate the attic hatch|
Ask about the parking permit|call
Move the compost|garden
Get rid of the broken printer|errands
Wax the skis|
List of what's in the freezer|
Fix the squeaky door|
Bigger rug for the living room|someday
Birthday present, something with trains|errands
Check the car's winter tyres|
Spare keys: who has them?|call
Mend the hammock|garden
Rainwater barrel|garden,someday
Cancel the magazine|money
Test the generator|""",
    "Study": """Read chapter 4: spanning trees|reading
Read chapter 5: flows|reading
Old exam 2023, questions 1 to 4|exam
Old exam 2024|exam
Flash cards for definitions|idea
Ask about the lab deadline|
Lab 2: write the report|
Lab 2: clean up the plots|
Summary of lectures 1-6 on one page|exam
Watch the recorded lecture on hashing|reading
Group work: split the parts|
Essay outline|
Essay: find three more sources|reading
Essay: first draft|
Book a room for Thursday|
Sign up for the exam!!|exam
Redo the proof I got wrong|exam
Buy the lab notebook|
Compare notes with the group|
Practise explaining flows out loud|exam,idea
Back up the thesis folder|
Ideas for the final project|idea
Office hours: bring the counterexample|
Read the paper with the odd title|reading""",
    "Scratch": """Something that waters the plants by itself|idea
app that names clouds|idea
???|
Read later: https://example.org/articles/small-tools-that-last?utm=feed&ref=home|""",
}

SHORT = ["Fixed. Works on my phone too.", "Half done, the rest tomorrow.", "Found it: the list was read before it was loaded.",
         "Looks better now, less text.", "Tried the easy way first. It wasn't enough.", "Tests pass. Left: the tablet layout.",
         "Done and in the next version.", "Started. Reading how it works today.", "Can't make it happen again, leaving a log in place.",
         "Moved the button next to the title.", "Nothing left here except the texts."]
MINE = ["nice!", "still happens sometimes, see the picture", "not sure about the colour", "do the simple version first pls",
        "I think we talked about this before? check the archive", "ok but not before the release", "yes", "hmm no. like it was",
        "saw it again today on the train, no signal", "remember the tablet", "this one annoys me every day"]
LONG = ["The value is read once when the page opens and never again, so a change made somewhere else isn't seen until the page is closed.",
        "I compared three ways: ask again every minute, listen for changes, or read when the page gets focus. Listening costs least and is right at once.",
        "The old rows have no date, so they sort last. I gave them the date of the first save instead of today, or they would all jump to the top.",
        "Checked with 10, 500 and 5 000 rows. The list opens in 40 ms, 60 ms and 310 ms. Before it was 45 ms, 700 ms and never.",
        "This also touches the export, because it uses the same function. I left the export as it was and wrote a test that keeps it so.",
        "Two things are left: the empty state still has the old text, and the button is hidden behind the keyboard on small screens.",
        "It can't be undone after the file is written, so there is a question first. Everywhere else there is Undo instead.",
        "The library we use for this has not been updated for two years. It works, but a newer Android may stop it.",
        "The numbers differ by one because the first list counts the header. Both are now counted from the same place.",
        "On a slow phone the first frame is drawn before the picture is ready. I show the frame of the picture, so nothing jumps."]
AI_NOTES = [("Goal", "In the person's words: \"{t}\". It should work without explaining it, and the same way as in the rest of the app."),
            ("Decided", "Keep the old data as it is and convert when reading. Reason: a phone that isn't updated must still be able to open it. No new setting for this."),
            ("Setup", "Run `make demo` for test data. The interesting part is in src/lists/store.ts (load, merge) and src/ui/row.tsx. The tests for it: `npm test lists`."),
            ("Tried", "A timer that asks every 30 s: works, but wakes the phone. A lock around the save: slower and didn't help, the order was wrong before the save."),
            ("Next", "1. The tablet layout. 2. The text when the list is empty. 3. Ask whether old entries should be moved too, before anything is deleted.")]
STEPS = ["See how it works today", "Make it fail in a test", "Fix it", "Try it with old data", "Check phone and tablet",
         "Write the text for the update", "Remove the old way", "Ask about the wording"]
WAITING = [("Larder", "Claude", "Waiting for you: should old shopping lists be kept for 30 days or for ever?"),
           ("Larder", "Codex", "Waiting for you: A (icons only) or B (icons and words) for the bottom bar? Both are in the pictures."),
           ("Larder", "Claude", "Waiting for you: try the scanner on the tins in your kitchen and tell me which ones it misses."),
           ("Night Bus", "Claude", "Waiting for you: is the inspector allowed to get on at level 3 already? It changes the pace a lot, "
            "since the player hasn't learned to hide yet, and the music has to change there too."),
           ("Study", "Claude", "Waiting for you: which three sources do you want to keep?")]
ODD = {"Larder": ["Rethink the whole first-run experience so that somebody who has never used a pantry app understands the shelves, the dates and the weekly plan without a tutorial",
                  "ÅÄÖ in recipe names sort wrong (Äppelkaka ends up last)", "🍋 lemon icon?", "scanner again....", "Look at LARD-12 before touching this"],
       "Night Bus": ["DEMO FOR THE FAIR!!!", "naming: Night Bus / Last Bus / N7", "Trailer 30 s"]}


def uid():
    return f"{R.getrandbits(64):016x}"


def made_steps(at, part):
    names = R.sample(STEPS, R.randint(3, 6))
    names.sort(key=STEPS.index)
    done = round(len(names) * part)
    out = []
    for i, text in enumerate(names):
        s = {"id": uid(), "text": text, "at": at * 1000 + i * 10, "text_at": at}
        if i < done:
            s |= {"done": True, "done_at": at + 3600 * (i + 1)}
        out.append(s)
    return out


def made_ai_notes(title, at):
    return [{"id": uid(), "title": name, "text": text.replace("{t}", title), "author": R.choice(["Claude", "Claude", "Codex"]),
             "at": at * 1000 + i * 10, "text_at": at}
            for i, (name, text) in enumerate(R.sample(AI_NOTES, R.randint(1, 4)))]


def list_clock(entries):
    # How hubba keeps steps and AI notes in the file: see plugins/tasks/src/steps.rs.
    return {"vv": {}, "at": 0, "by": "", "name": json.dumps(entries, ensure_ascii=False), "h": 0}


def task(board, key, title, tags, age, coding):
    """A task made `age` days ago; the older, the more likely it is finished and archived."""
    created = NOW - int(age * DAY) - R.randint(0, 40000)
    dice = R.random()
    status = "done" if dice < min(0.93, age / 22) else "in_progress" if dice > 0.93 and age < 25 else "todo"
    end = created + int((NOW - created) * R.uniform(0.02, 0.6)) if status == "done" else NOW - int(R.uniform(0, min(age, 9)) * DAY)
    end = max(created, min(end, NOW - 600))
    notes = []
    for _ in range(R.choice([0, 0, 1, 1, 2, 3, 5]) if coding else R.choice([0, 0, 0, 1])):
        if R.random() < 0.3 or not coding:
            notes.append(("me", R.choice(MINE)))
        elif R.random() < 0.3:
            notes.append((R.choice(["Claude", "Codex"]), " ".join(R.sample(LONG, R.randint(3, 8)))))
        else:
            notes.append((R.choice(["Claude", "Claude", "Codex"]), R.choice(SHORT)))
    span = max(1, end - created)
    clocks = {}
    if coding and R.random() < 0.3:
        clocks["steps"] = list_clock(made_steps(created, 1 if status == "done" else R.choice([0, 0.4, 0.7])))
    if coding and R.random() < 0.45:
        clocks["ai_notes"] = list_clock(made_ai_notes(title, created))
    t = {
        "id": 0, "title": title, "status": status, "priority": R.choice(["low", "medium", "medium", "medium", "high"]),
        "description": " ".join(R.sample(LONG, R.randint(1, 4))) if coding and R.random() < 0.55 else "",
        "tags": [board, *tags],
        "notes": [{"at": created + span * (i + 1) // len(notes), "author": a, "text": x} for i, (a, x) in enumerate(notes)],
        "created_at": created, "updated_at": end, "uid": uid(), "clocks": clocks, "key": key,
    }
    if status == "done" and NOW - end > 14 * DAY or status == "todo" and age > 60 and R.random() < 0.3:
        t["archived"] = True
    return t


def titles(board, count):
    if board in PLAIN:
        for line in PLAIN[board].splitlines():
            title, tags = line.rsplit("|", 1)
            yield title, [x for x in tags.split(",") if x]
        return
    every = [(tag, p, a, b) for tag, p in PATTERNS[board] for a in WORDS[board] for b in WORDS[board] if a != b]
    R.shuffle(every)
    seen = set()
    made = [(x, []) for x in ODD[board]]
    for tag, p, a, b in every:
        if (p, a) not in seen and len(made) < count:
            seen.add((p, a))
            made.append((p.format(a=a, b=b, A=a[0].upper() + a[1:]), [tag] + (["phone"] if R.random() < 0.08 else [])))
    R.shuffle(made)
    yield from made


def main():
    data = Path(sys.argv[1])
    folder = data / "plugins" / "tasks"
    folder.mkdir(parents=True, exist_ok=True)
    tasks = []
    for board, prefix, _, _ in BOARDS:
        coding = board in PATTERNS
        rows = list(titles(board, {"Larder": 175, "Night Bus": 90}.get(board, 0)))
        ages = sorted((R.uniform(0.1, 110) ** R.uniform(0.75, 1) * (1 if coding else 0.5) for _ in rows), reverse=True)
        for n, ((title, tags), age) in enumerate(zip(rows, ages), 1):
            tasks.append(task(board, f"{prefix}-{n}", title, tags, age, coding))
    # Newest first is how a person meets them: the last ones made wait for an answer.
    for board, who, text in WAITING:
        t = [t for t in tasks if board in t["tags"] and not t.get("archived") and t["status"] == "todo"][-1]
        at = NOW - R.randint(1, 60) * 3600
        t |= {"status": "in_progress", "updated_at": at}
        t["created_at"] = min(t["created_at"], at - DAY)
        t["notes"] = [n for n in t["notes"] if n["at"] < at] + [{"at": at, "author": who, "text": text}]
    for i, t in enumerate(tasks, 1):
        t["id"] = i
    thrown = [tasks.pop(i) for i in sorted(R.sample(range(len(tasks)), 9), reverse=True)]
    odd = next(t for t in reversed(tasks) if t["key"].startswith("LARD") and t["status"] == "todo" and not t.get("archived"))
    both = [{"value": odd["title"], "at": NOW - 7200, "name": "Desk PC"},
            {"value": odd["title"] + " (tablet first)", "at": NOW - 7300, "name": "Travel laptop"}]
    board = {
        "next_id": max(t["id"] for t in tasks + thrown) + 1,
        "tasks": tasks,
        "deleted": thrown,
        "conflicts": [{"id": uid(), "task": odd["uid"], "field": "title", "versions": both}],
        "tag_colors": {k.lower(): {"color": c, "at": NOW - 90 * DAY} for k, c in COLORS.items()},
        "boards": {name.lower(): {"name": name, "at": NOW - 110 * DAY, "tags": tags, "prefix": prefix, "private": private}
                   for name, prefix, tags, private in BOARDS},
    }
    text = json.dumps(board, ensure_ascii=False, indent=2)
    (folder / "tasks.json").write_text(text, encoding="utf-8")
    (folder / "view.json").write_text(json.dumps({"board": "Larder"}))
    (data / "settings.json").write_text(json.dumps({"check_updates": False, "last_plugin": "tasks"}))
    count = {}
    for t in tasks:
        k = "archived" if t.get("archived") else t["status"]
        count[k] = count.get(k, 0) + 1
    print(f"{len(tasks)} tasks on {len(BOARDS)} boards, {len(text) / 1e6:.2f} MB: {count}")


if __name__ == "__main__":
    main()
