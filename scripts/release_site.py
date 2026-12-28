"""Build a static site from a verified Windows release without editing site/."""
import csv
import hashlib
import json
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile


def read(path):
    return json.loads(path.read_text(encoding="utf-8-sig"))


def require(condition, message):
    if not condition:
        raise ValueError(message)


def build(release, tag, output, dist=Path("dist")):
    exe = release.resolve() / "DiskGeekX.exe"
    manifest = read(release / "latest.json")
    asset = manifest["asset"]
    version = tag.removeprefix("v")
    require(re.fullmatch(r"v\d+\.\d\.\d", tag) and manifest["version"] == version
            and manifest["channel"] == "stable", "Invalid stable release")
    require(asset["url"] == f"https://github.com/DiskGeek/DiskGeekX/releases/download/{tag}/DiskGeekX.exe"
            and exe.stat().st_size == asset["size"]
            and hashlib.sha256(exe.read_bytes()).hexdigest() == asset["sha256"].lower(),
            "EXE does not match update manifest")

    source = Path(__file__).resolve().parents[1] / "site"
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        demo = root / "Demo"
        (demo / "cache").mkdir(parents=True)
        for name, mib in [("build.log", 1), ("cache/data.bin", 8), ("photo.jpg", 3)]:
            (demo / name).write_bytes(bytes(mib << 20))
        subprocess.run([exe, "--print-contract", "contract.json"], cwd=root, check=True, timeout=30)
        contract = read(root / "contract.json")
        baseline = read(source / "contract.json")
        require(contract["tool_version"] == version and all(
            contract[k] == baseline[k] for k in ("schema", "report_schema", "csv")),
            "Contract changed; review guides before deployment")
        for stem, extra, count in [("scan", [], 5), ("top", ["--top", "2"], 2)]:
            path = root / (stem + ".csv")
            subprocess.run([exe, "Demo", path.name, "--mode", "dir", *extra],
                           cwd=root, check=True, timeout=30)
            report = read(path.with_suffix(".json"))
            meta = report["csv"]
            require(report["status"] == "ok" and report["exit_code"] == 0
                    and report["tool_version"] == version and not report["warnings"]
                    and report["schema"] == contract["report_schema"]
                    and report["bytes"] == 12 << 20 and report["target_abs"] == str(demo)
                    and meta["path"] == path.name and meta["bytes"] == path.stat().st_size,
                    f"Unexpected {stem} report")
            with path.open(encoding="utf-8-sig", newline="") as stream:
                rows = list(csv.reader(stream))
            require(rows[0] == meta["columns"] == contract["csv"]["columns"]
                    and len(rows) - 1 == meta["rows"] == count, "CSV mismatch")
            public_demo = Path("C:/Lab/Demo")
            with path.open("w", encoding="utf-8-sig", newline="") as stream:
                for row in rows[1:]:
                    require(row[8] == str(demo / row[2]), "Unexpected sample path")
                    row[8] = str(public_demo / row[2])
                csv.writer(stream).writerows(rows)
            report["target_abs"] = str(public_demo)
            meta["bytes"] = path.stat().st_size
            path.with_suffix(".json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf8")

        archive = dist / f"DiskGeekX-{tag}-win64.zip"
        candidate = read(archive.parent / tag / "candidate.json")
        digest = hashlib.sha256(archive.read_bytes()).hexdigest()
        require(digest == candidate["zipSha256"].lower(), "ZIP hash mismatch")
        shutil.copytree(source, output)
        metadata = {"tag": tag, "exe": {"size": asset["size"], "sha256": asset["sha256"]},
                    "zip": {"size": archive.stat().st_size, "sha256": digest}}
        (output / "downloads.json").write_text(json.dumps(metadata), encoding="utf8")
        for page in output.glob("*.html"):
            if page.name == "404.html":
                continue
            body = page.read_text(encoding="utf8")
            marker = "</head>" if "</head>" in body else "<body>"
            require(body.count(marker) == 1, f"Missing head: {page.name}")
            page.write_text(body.replace(marker, '<script defer src="/events.js"></script>' + marker),
                            encoding="utf8")
            slug = "home" if page.stem == "index" else page.stem
            for action in "view search ai other download github license trial quote buy copy handoff".split():
                (output / f"m-{slug}-{action}.txt").write_bytes(b"ok")
        for path in root.iterdir():
            if path.is_file() and path.name in {"contract.json", "scan.csv", "scan.json", "top.csv", "top.json"}:
                shutil.copyfile(path, output / path.name)
        for name, expected in [("index.html", 2), ("agents.txt", 1), ("llms.txt", 1)]:
            path = output / name
            content = path.read_text(encoding="utf8")
            old = baseline["tool_version"]
            require(content.count(old) == expected, f"Review version markers in {name}")
            path.write_text(content.replace(old, version), encoding="utf8")
        html = (output / "index.html").read_text(encoding="utf8")
        require(f'"softwareVersion": "{version}"' in html
                and "https://github.com/DiskGeek/DiskGeekX/releases/latest/download/DiskGeekX.exe" in html,
                "Missing software metadata or download")


if __name__ == "__main__":
    build(Path(sys.argv[1]), sys.argv[2], Path(sys.argv[3] if len(sys.argv) > 3 else "website"),
          Path(sys.argv[4]) if len(sys.argv) > 4 else Path("dist"))
