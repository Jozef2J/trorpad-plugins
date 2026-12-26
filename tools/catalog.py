import hashlib
import io
import json
import os
import subprocess
import sys
import tomllib
import urllib.request
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
REPO = os.environ.get("GITHUB_REPOSITORY", "Jozef2J/trorpad-plugins")
DIST = ROOT / "dist"
RISKY = {"fs", "hosts", "db", "git", "console", "lsp"}
KNOWN = {"fs", "network", "hosts", "db", "git", "console", "lsp"}
FIELDS = ["description", "description_ru", "author", "homepage", "min_trorpad"]


def fail(message):
    print(f"error: {message}", file=sys.stderr)
    sys.exit(1)


def leb(data, at):
    value = shift = 0
    while True:
        byte = data[at]
        at += 1
        value |= (byte & 0x7F) << shift
        shift += 7
        if byte < 0x80:
            return value, at


def imports(wasm):
    if wasm[:4] != b"\0asm":
        fail("plugin.wasm is not a WebAssembly module")
    modules = set()
    at = 8
    while at < len(wasm):
        section = wasm[at]
        size, at = leb(wasm, at + 1)
        end = at + size
        if section == 2:
            count, pos = leb(wasm, at)
            for _ in range(count):
                length, pos = leb(wasm, pos)
                modules.add(wasm[pos:pos + length].decode())
                pos += length
                length, pos = leb(wasm, pos)
                pos += length
                kind = wasm[pos]
                pos += 1
                if kind == 0:
                    _, pos = leb(wasm, pos)
                elif kind == 1:
                    pos += 1
                    flags, pos = leb(wasm, pos)
                    _, pos = leb(wasm, pos)
                    if flags & 1:
                        _, pos = leb(wasm, pos)
                elif kind == 2:
                    flags, pos = leb(wasm, pos)
                    _, pos = leb(wasm, pos)
                    if flags & 1:
                        _, pos = leb(wasm, pos)
                elif kind == 3:
                    pos += 2
                else:
                    _, pos = leb(wasm, pos)
        at = end
    return modules


def inspect(data):
    archive = zipfile.ZipFile(io.BytesIO(data))
    names = [n for n in archive.namelist() if not n.endswith("/")]
    manifests = [n for n in names if n.endswith("plugin.json") and n.count("/") <= 1]
    if len(manifests) != 1:
        fail("the archive must contain exactly one plugin.json at the top or in one folder")
    folder = manifests[0][: -len("plugin.json")]
    manifest = json.loads(archive.read(manifests[0]))
    wasm = archive.read(folder + manifest.get("wasm", "plugin.wasm"))
    unknown = set(manifest.get("permissions", [])) - KNOWN
    if unknown:
        fail(f"{manifest.get('id')}: unknown permissions {sorted(unknown)}")
    strange = imports(wasm) - {"trorpad"}
    if strange:
        fail(f"{manifest.get('id')}: plugin.wasm imports from {sorted(strange)}, only \"trorpad\" is allowed")
    return manifest


def entry(manifest, download, digest, extra):
    item = {
        "id": manifest["id"],
        "name": manifest["name"],
        "version": manifest.get("version", ""),
        "download": download,
        "sha256": digest,
        "permissions": manifest.get("permissions", []),
        "domains": manifest.get("domains", []),
    }
    for key in FIELDS:
        value = extra.get(key) or manifest.get(key)
        if value:
            item[key] = value
    item["reviewed"] = bool(extra.get("reviewed"))
    if extra.get("revoked"):
        item["revoked"] = True
    return item


def zipped(folder, manifest, wasm):
    buffer = io.BytesIO()
    with zipfile.ZipFile(buffer, "w", zipfile.ZIP_DEFLATED) as archive:
        for name, data in [("plugin.json", (folder / "plugin.json").read_bytes()), ("plugin.wasm", wasm)]:
            info = zipfile.ZipInfo(f"{manifest['id']}/{name}", (1980, 1, 1, 0, 0, 0))
            info.compress_type = zipfile.ZIP_DEFLATED
            archive.writestr(info, data)
    return buffer.getvalue()


def own():
    out = []
    for folder in sorted((ROOT / "plugins").iterdir()):
        if not (folder / "plugin.json").exists():
            continue
        manifest = json.loads((folder / "plugin.json").read_text(encoding="utf-8"))
        crate = tomllib.loads((folder / "Cargo.toml").read_text(encoding="utf-8"))["package"]["name"]
        wasm = ROOT / "target" / "wasm32-unknown-unknown" / "release" / f"{crate.replace('-', '_')}.wasm"
        if not wasm.exists():
            fail(f"{wasm} is missing: build the workspace for wasm32-unknown-unknown first")
        data = zipped(folder, manifest, wasm.read_bytes())
        if inspect(data)["id"] != manifest["id"]:
            fail(f"{folder.name}: id mismatch")
        out.append((manifest, data))
    return out


def fetch(url):
    request = urllib.request.Request(url, headers={"User-Agent": "trorpad-plugins-catalog"})
    with urllib.request.urlopen(request, timeout=120) as response:
        return response.read()


def external():
    out = []
    items = json.loads((ROOT / "external.json").read_text(encoding="utf-8"))
    for item in items:
        data = fetch(item["download"])
        digest = hashlib.sha256(data).hexdigest()
        if item.get("sha256") and item["sha256"] != digest:
            fail(f"{item['id']}: sha256 is {digest}, the catalog says {item['sha256']}")
        manifest = inspect(data)
        for key in ["id", "version"]:
            if str(manifest.get(key, "")) != str(item.get(key, "")):
                fail(f"{item['id']}: {key} in the archive is {manifest.get(key)!r}, in external.json {item.get(key)!r}")
        if not item.get("reviewed") and RISKY & set(manifest.get("permissions", [])) and "network" in manifest.get("permissions", []):
            print(f"note: {item['id']} combines network with {sorted(RISKY & set(manifest['permissions']))}: needs a code review before \"reviewed\": true")
        out.append(entry(manifest, item["download"], digest, item))
    return out


def released(tag):
    return subprocess.run(["gh", "release", "view", tag, "--repo", REPO], capture_output=True).returncode == 0


def main():
    command = sys.argv[1] if len(sys.argv) > 1 else "check"
    current = {}
    path = ROOT / "catalog.json"
    if path.exists():
        current = {p["id"]: p for p in json.loads(path.read_text(encoding="utf-8"))["plugins"]}
    plugins = []
    DIST.mkdir(exist_ok=True)
    for manifest, data in own():
        version = manifest.get("version", "")
        tag = f"{manifest['id']}-v{version}"
        name = f"{manifest['id']}-{version}.zip"
        (DIST / name).write_bytes(data)
        download = f"https://github.com/{REPO}/releases/download/{tag}/{name}"
        digest = hashlib.sha256(data).hexdigest()
        old = current.get(manifest["id"])
        if command == "publish":
            if released(tag):
                if old and old.get("version") == version:
                    digest = old["sha256"]
                else:
                    digest = hashlib.sha256(fetch(download)).hexdigest()
            else:
                notes = f"{manifest['name']} {version}"
                subprocess.run(["gh", "release", "create", tag, str(DIST / name), "--repo", REPO, "--title", notes, "--notes", notes], check=True)
        extra = {"reviewed": True, "revoked": (old or {}).get("revoked", False)}
        extra["homepage"] = f"https://github.com/{REPO}/tree/main/plugins/{manifest['id']}"
        plugins.append(entry(manifest, download, digest, extra))
    plugins.extend(external())
    ids = [p["id"] for p in plugins]
    if len(ids) != len(set(ids)):
        fail("plugin ids must be unique")
    catalog = {"version": 1, "plugins": sorted(plugins, key=lambda p: p["name"].lower())}
    text = json.dumps(catalog, ensure_ascii=False, indent=2) + "\n"
    if command == "publish":
        path.write_text(text, encoding="utf-8")
    print(text)


main()
