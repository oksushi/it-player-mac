"""Collect notices for packages in the Mac target's locked dependency graph."""
import json
from pathlib import Path
import sys

licenses = Path(__file__).resolve().parents[1] / "licenses"
for pkg in json.load(sys.stdin)["packages"]:
    root = Path(pkg["manifest_path"]).parent
    print(pkg["name"], pkg["version"], pkg["license"], pkg["repository"] or "")
    notices = sorted(p for p in root.iterdir()
                     if p.is_file() and p.name.upper().startswith(("LICENSE", "NOTICE", "COPYING")))
    # Several crates only distribute their license files in the upstream workspace.
    if not notices and pkg["name"] == "dasp_sample":
        notices = [licenses / "dasp-MIT.txt"]
    elif not notices and pkg["repository"] == "https://github.com/madsmtm/objc2":
        notices = [licenses / "objc2.md", licenses / "objc2-MIT.txt"]
    if not notices:
        raise SystemExit(f"Missing license text for {pkg['name']} {pkg['version']}")
    for path in notices:
        print(path.read_text(encoding="utf-8"))
