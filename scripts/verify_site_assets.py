"""Compare downloaded website artifact to public static routes, excluding QA from counters."""
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import subprocess
import sys
import uuid


def check(path):
    route = {"index.html": ""}.get(
        path.name, path.stem if path.suffix == ".html" else path.name)
    response = subprocess.check_output([
        "curl", "-sS", "-A", "DGX-Verify", "--retry", "2", "--max-time", "25",
        "-w", "%{response_code}", f"https://diskgeek.com/{route}?verify={uuid.uuid4().hex}"])
    if response[-3:] != b"200" or response[:-3] != path.read_bytes():
        return path.name


if __name__ == "__main__":
    files = list(Path(sys.argv[1]).iterdir())
    if not files or not all(p.is_file() for p in files):
        sys.exit("Expected a flat website artifact")
    with ThreadPoolExecutor(6) as pool:
        failures = list(filter(None, pool.map(check, files)))
    print("Files:", len(files), "mismatches:", failures)
    missing = subprocess.check_output(["curl", "-sS", "--max-time", "20", "-w", "%{response_code}",
                                       "https://diskgeek.com/missing-" + uuid.uuid4().hex])
    if not missing.endswith(b"404"):
        sys.exit("Expected HTTP 404 on missing route")
    sys.exit(bool(failures))
