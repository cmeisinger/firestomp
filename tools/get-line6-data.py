"""Copy the models, controls and pictures from your own HX Edit into line6-data/.

    python tools/get-line6-data.py [path to HX Edit's "res" folder]

A real pedal describes its blocks by number, and these files say what the numbers mean. They come from the
HX Edit that is installed on this computer. Nothing is fetched from the internet.

The files are Line 6's, not this project's, and its license does not cover them. They are for your own use, under
the terms that HX Edit came with. Do not pass them on, and do not commit them: git ignores line6-data/ for that reason.

The real amp or pedal behind each model is in real-names.json, which is kept by hand. This adds an empty line there
for each model that is new, and says which ones have no real name yet. It never changes a name.
"""

import json
import shutil
import sys
from pathlib import Path

INSTALLED = [
    Path(r"C:\Program Files (x86)\Line6\HX Edit\res"),
    Path("/Applications/Line6/HX Edit.app/Contents/Resources"),
]
FILES = ["HX_ModelCatalog.json", "HelixControls.json", "Helix.sym"]
PICTURES = "icons_models"
OUT = Path(__file__).resolve().parent.parent / "line6-data"
NAMES = OUT.with_name("real-names.json")


def listed_models():
    """Everything in HX Edit's lists, in its order: {model id: Line 6's name for it}."""
    names = {}
    for file in OUT.glob("*.models"):
        for model in json.loads(file.read_text(encoding="utf-8-sig")):
            names[model["symbolicID"]] = model.get("name")
    found = {}
    catalog = json.loads((OUT / FILES[0]).read_text(encoding="utf-8-sig"))
    for category in catalog["categories"]:
        if not 1 <= category["id"] <= 17:  # the rest are inputs, outputs and the like
            continue
        for shelf in [*category.get("subcategories", []), category]:
            for model in shelf.get("models", []):
                model_id = model["id"] if isinstance(model, dict) else model
                if names.get(model_id):
                    found[model_id] = names[model_id]
    return found


def update_names(models):
    """Add an empty line for each new model to real-names.json. Gives the ids that have no real name."""
    entries = json.loads(NAMES.read_text(encoding="utf-8")) if NAMES.exists() else []
    known = {model_id: entry["real"] for entry in entries for model_id in entry["ids"]}
    new = [model_id for model_id in models if model_id not in known]
    if new:
        entries += [{"real": "", "ids": [model_id]} for model_id in new]
        entries.sort(key=lambda entry: entry["ids"][0])
        lines = ",\n".join(json.dumps(entry, ensure_ascii=False) for entry in entries)
        NAMES.write_text(f"[\n{lines}\n]\n", encoding="utf-8", newline="\n")
    return [model_id for model_id in models if not known.get(model_id)]


def main():
    """Copy HX Edit's files, then say which models have no real name."""
    choices = [Path(sys.argv[1])] if len(sys.argv) > 1 else INSTALLED
    source = next((p for p in choices if (p / FILES[0]).is_file()), None)
    if source is None:
        sys.exit("Could not find HX Edit's files. Install HX Edit, or give the path to its res folder.")
    OUT.mkdir(exist_ok=True)
    files = [source / name for name in FILES] + sorted(source.glob("*.models"))
    for file in files:
        shutil.copyfile(file, OUT / file.name)
    pictures = OUT / PICTURES
    shutil.copytree(source / PICTURES, pictures, dirs_exist_ok=True)
    copied = len(list(pictures.glob("*.png")))
    print(f"Copied {len(files)} files and {copied} pictures from {source}")
    print(f"They are Line 6's, and for your own use. Do not pass on or commit {OUT.name}/.")
    models = listed_models()
    unnamed = update_names(models)
    print(f"{len(models)} models, {len(unnamed)} without a real name in {NAMES.name}")
    for model_id in unnamed:
        print(f"  {model_id}: {models[model_id]}")


if __name__ == "__main__":
    main()
