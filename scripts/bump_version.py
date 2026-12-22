"""Advance Disk Geek X release numbers. Preview by default; --apply edits only the package version."""
import argparse
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def next_version(version, level):
    if not re.fullmatch(r'(0|[1-9][0-9]*)\.[0-9]\.[0-9]', version):
        raise ValueError(f'Expected MAJOR.MINOR.PATCH with single digit minor/patch: {version}')
    major, minor, patch = map(int, version.split('.'))
    if level == 'major':
        return f'{major + 1}.0.0'
    if level not in ('patch', 'minor'):
        raise ValueError(level)
    carry, patch = divmod(patch + 1, 10) if level == 'patch' else (1, 0)
    carry, minor = divmod(minor + carry, 10)
    return f'{major + carry}.{minor}.{patch}'


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('level', choices=['patch', 'minor', 'major'])
    parser.add_argument('--apply', action='store_true')
    args = parser.parse_args()
    pattern = re.compile(rb'(\[(?:\[package\]|package)\]\r?\nname = "spacelens"\r?\nversion = ")([^"\r\n]+)"')
    files = [ROOT / 'Cargo.toml', ROOT / 'Cargo.lock']
    data = [path.read_bytes() for path in files]
    matches = [pattern.findall(content) for content in data]
    if any(len(m) != 1 for m in matches) or matches[0][0][1] != matches[1][0][1]:
        parser.error('Expected matching spacelens versions in Cargo.toml and Cargo.lock')
    old = matches[0][0][1].decode()
    new = next_version(old, args.level)
    print(f'{old} -> {new}')
    if args.apply:
        for path, content in zip(files, data):
            path.write_bytes(pattern.sub(lambda m: m[1] + new.encode() + b'"', content))


if __name__ == '__main__':
    main()
