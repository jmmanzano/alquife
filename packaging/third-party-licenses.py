#!/usr/bin/env python3
"""Writes THIRD-PARTY-LICENSES.txt: the notices of everything inside the published binaries.

Run it after changing the dependencies. The CI runs it before each build.
"""
import json
import re
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUTPUT = ROOT / "THIRD-PARTY-LICENSES.txt"
TARGETS = ["x86_64-unknown-linux-gnu", "x86_64-pc-windows-msvc"]
NOTICE = re.compile(r"(licen[sc]e|copying|copyright|notice|unlicense)", re.I)
LINE = "=" * 80

MIT = """Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE."""


def linked_packages():
    """Dependencies compiled into the program, without the ones used only to build or test"""
    found = {}
    for target in TARGETS:
        meta = json.loads(subprocess.run(
            ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", target],
            cwd=ROOT, check=True, stdout=subprocess.PIPE).stdout)
        packages = {p["id"]: p for p in meta["packages"]}
        nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
        pending, seen = [meta["resolve"]["root"]], set()
        while pending:
            current = pending.pop()
            if current in seen:
                continue
            seen.add(current)
            pending += [d["pkg"] for d in nodes[current]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]
        for package in map(packages.get, seen):
            if package["source"]:
                found[package["name"], package["version"]] = package
    return [found[key] for key in sorted(found)]


def read(files):
    return [f.read_text("utf-8", "replace").replace("\r\n", "\n").strip("\n") for f in sorted(files) if f.is_file()]


def notices(package):
    """License texts of the package, and those of the fonts that it brings"""
    folder = Path(package["manifest_path"]).parent
    named = [f for f in folder.iterdir() if NOTICE.match(f.name)]
    inside = [f for d in named if d.is_dir() for f in d.iterdir()]
    return read(named + inside), read((folder / "fonts").glob("*.txt"))


def main():
    packages = linked_packages()
    texts, without, same = {}, [], {}
    for package in packages:
        name = f"{package['name']} {package['version']}"
        own, fonts = notices(package)
        # With a choice of licenses, the shortest one is enough
        if re.search(r"\bMIT\b", package["license"]) and " AND " not in package["license"]:
            own = [t for t in own if "Permission is hereby granted, free of charge" in t] or own
        for text in own + fonts:
            # Many copies differ only in the spaces
            text = same.setdefault(" ".join(text.split()), text)
            users = texts.setdefault(text, [])
            if name not in users:
                users.append(name)
        if not own:
            without.append(package)
    # Texts without a copyright line of their own, taken from other packages
    apache = next(t for t in texts if "TERMS AND CONDITIONS FOR USE" in t and "END OF TERMS" in t)
    boost = next(t for t in texts if t.startswith("Boost Software License - Version 1.0"))
    for package in without:
        name = f"{package['name']} {package['version']}"
        if "Apache-2.0" in package["license"]:
            texts[apache].append(name)
        elif "BSL-1.0" in package["license"]:
            texts[boost].append(name)
        elif "MIT" in package["license"]:
            authors = ", ".join(package["authors"]) or f"the {package['name']} authors"
            texts.setdefault(f"MIT License\n\nCopyright (c) {authors}\n\n{MIT}", []).append(name)
        else:
            raise SystemExit(f"{name} ({package['license']}) has no license file: add its text here")

    texts.setdefault(f"MIT License\n\nCopyright (c) The Rust Project Contributors\n\n{MIT}", []).append(
        "Rust standard library (https://github.com/rust-lang/rust)")
    texts.setdefault(f"The MIT License (MIT)\n\nCopyright (c) [2015] [Jordan Eldredge]\n\n{MIT}", []).append(
        "Webamp, sprite coordinates of the skins (https://github.com/captbaritone/webamp)")

    out = ["Alquife includes the software listed here, under the licenses that follow.",
           "The source code of each package, as it is used, can be downloaded from the address next to it.", ""]
    out += [f"{p['name']} {p['version']} - {p['license']} - https://crates.io/crates/{p['name']}/{p['version']}"
            for p in packages]
    for text, users in sorted(texts.items(), key=lambda item: item[1]):
        out += ["", LINE, *users, LINE, "", text]
    OUTPUT.write_text("\n".join(out) + "\n", "utf-8", newline="\n")
    print(f"{OUTPUT.name}: {len(packages)} packages, {len(texts)} notices, {len(without)} packages without a file")


if __name__ == "__main__":
    main()
