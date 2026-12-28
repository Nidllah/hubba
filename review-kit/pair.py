#!/usr/bin/env python3
"""Makes the two pretend computers know and trust each other: pair.py DESK_DATA LAPTOP_DATA

A person does this in the window (a code on both screens). Here it is written straight into
their files, while hubba is not running. Only for throwaway data.
"""

import json
import sys
import time
from pathlib import Path

NOW = int(time.time())


def load(data):
    folder = Path(data) / "plugins" / "devices"
    status = json.loads((folder / "status.json").read_text())
    path = folder / "devices.json"
    return path, json.loads(path.read_text()) if path.exists() else {}, status


def main():
    sides = [load(d) for d in sys.argv[1:3]]
    for i, (path, settings, status) in enumerate(sides):
        other = sides[1 - i][2]
        settings["paired"] = [{
            "id": other["my_id"], "name": other["my_name"], "last_addr": f"127.0.0.1:{41821 + 1 - i}",
            "paired_at": NOW - 40 * 86400, "last_seen": NOW, "sync_tasks": True, "browse_files": True, "add_files": i == 1,
            "control": i == 1, "run_commands": i == 1, "open_links": True,
        }]
        if i == 0:  # one that has been switched off for a while
            settings["paired"].append({
                "id": "ab" * (len(other["my_id"]) // 2), "name": "Old living room PC", "last_addr": "",
                "paired_at": NOW - 90 * 86400, "last_seen": NOW - 23 * 86400, "sync_tasks": True,
            })
        else:
            settings["scripts"] = [{"id": "s1", "name": "Back up photos", "command": "echo done"}]
        for n in settings.get("networks", []):
            n |= {"trusted": True, "since": NOW - 40 * 86400}
        settings["access_per_device"] = True
        path.write_text(json.dumps(settings, indent=2))


if __name__ == "__main__":
    main()
