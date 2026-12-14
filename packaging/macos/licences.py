"""Rassemble les licences des dépendances Rust liées dans l'app macOS : licences.py <sortie.txt>"""
import hashlib, json, pathlib, re, subprocess, sys

root = pathlib.Path(__file__).resolve().parents[2]
target = "aarch64-apple-darwin"


def cargo(*args):
    return subprocess.run(["cargo", *args], cwd=root, check=True, capture_output=True, text=True).stdout


linked = {tuple(l.split()[:2]) for l in cargo("tree", "--locked", "-p", "shelfcraft", "--target", target, "-e",
                                             "normal", "--prefix", "none", "--no-dedupe").splitlines() if l.strip()}
packages = json.loads(cargo("metadata", "--locked", "--format-version", "1", "--filter-platform", target))["packages"]
texts, users, missing = {}, {}, []
index = []
for p in sorted(packages, key=lambda p: p["name"]):
    if p["source"] is None or (p["name"], "v" + p["version"]) not in linked:
        continue
    index.append(f"{p['name']} {p['version']} — {p['license'] or p['license_file']} — {p['repository'] or ''}")
    folder = pathlib.Path(p["manifest_path"]).parent
    found = [f for f in sorted(folder.rglob("*")) if f.is_file()
             and re.match(r"(licen[cs]e|copying|notice|copyright|ofl|ufl)", f.name, re.I)
             and f.suffix.lower() not in (".rs", ".html", ".json", ".toml", ".png")]
    if not found:
        missing.append(f"{p['name']} {p['version']} ({p['license']}), {', '.join(p['authors'])}")
    for f in found:
        t = f.read_text("utf-8", "replace").strip()
        k = hashlib.sha256(" ".join(t.split()).encode()).hexdigest()
        texts[k] = t
        users.setdefault(k, []).append(f"{p['name']} {p['version']} ({f.relative_to(folder)})")
out = ["Licences des composants Rust liés dans ShelfCraft", "", *index, "",
       "Sans fichier de licence dans leur paquet (licence déclarée dans leur manifeste) :", "", *missing]
for k, t in texts.items():
    out += ["", "=" * 80, *users[k], "=" * 80, "", t]
pathlib.Path(sys.argv[1]).write_text("\n".join(out) + "\n", "utf-8")
print(f"{len(index)} composants, {len(texts)} textes, {len(missing)} sans fichier")
