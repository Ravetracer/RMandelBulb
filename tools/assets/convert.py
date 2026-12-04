#!/usr/bin/env python3
# SPDX-License-Identifier: LGPL-2.1-or-later
"""Builds the built-in model library crates/rmb-core/assets/library.rmbp.

    python3 tools/assets/convert.py [--sources DIR] [--blender PATH] [--force] [name ...]

Every asset of tools/assets/library.json is exported through Blender (blender_export.py:
.blend, .obj and .fbx files) into target/assets/, then the rmb-core example make_assets
packs them (shared vertices, textures with alpha distance maps, JPEG, deflate). Exports are
kept and only redone with --force or for the names given. Defaults: the sources in
../3D_Objects_CC0 and Blender in ../Blender/blender (next to this repository).
"""
import argparse, json, os, subprocess, sys

here = os.path.dirname(os.path.abspath(__file__))
repo = os.path.dirname(os.path.dirname(here))
ap = argparse.ArgumentParser()
ap.add_argument("--sources", default=os.path.join(os.path.dirname(repo), "3D_Objects_CC0"))
ap.add_argument("--blender", default=os.path.join(os.path.dirname(repo), "Blender", "blender"))
ap.add_argument("--force", action="store_true")
ap.add_argument("names", nargs="*")
args = ap.parse_args()

manifest = os.path.join(here, "library.json")
m = json.load(open(manifest))
out = os.path.join(repo, "target", "assets")
os.makedirs(out, exist_ok=True)


def slug(name):
    return "".join(c.lower() if c.isascii() and c.isalnum() else "_" for c in name)


failed = []
for e in m["assets"]:
    sid = slug(e["name"])
    target = os.path.join(out, sid)
    if os.path.exists(target + ".json") and not args.force and e["name"] not in args.names:
        continue
    src = os.path.join(args.sources, e["source"])
    job = {"source": src, "out": target}
    for k in ("objects", "images", "action", "poses", "rest"):
        if k in e:
            job[k] = e[k]
    jpath = target + ".job.json"
    json.dump(job, open(jpath, "w"))
    cmd = [args.blender, "-b"] + ([src] if src.endswith(".blend") else []) + ["--python", os.path.join(here, "blender_export.py"), "--", jpath]
    r = subprocess.run(cmd, capture_output=True, text=True)
    line = next((l for l in r.stdout.splitlines() if l.startswith("EXPORTED")), None)
    if line is None:
        failed.append(e["name"])
        print("FAILED", e["name"], "\n", (r.stdout + r.stderr)[-1500:])
    else:
        print(e["name"], line.split(" ", 2)[2])

pack = os.path.join(repo, "crates", "rmb-core", "assets", "library.rmbp")
subprocess.run(["cargo", "run", "-j", "8", "--release", "-p", "rmb-core", "--example", "make_assets", "--", manifest, args.sources, out, pack], cwd=repo, check=True)
if failed:
    print("failed:", ", ".join(failed))
    sys.exit(1)
