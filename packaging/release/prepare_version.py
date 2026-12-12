#!/usr/bin/env python3
"""Select the next release version from Cargo manifests and existing v* git tags."""
import argparse
import os
import re
import subprocess
from pathlib import Path

MANIFESTS = (
    Path('apps/osu-radio-qt/Cargo.toml'),
    Path('apps/osu-radio-server/Cargo.toml'),
)
LOCKFILE = Path('Cargo.lock')


def read_manifest_version(text):
    in_package = False
    for line in text.splitlines():
        stripped = line.strip()
        if stripped.startswith('['):
            in_package = stripped == '[package]'
        elif in_package:
            match = re.fullmatch(r'version\s*=\s*"([^"]+)"', stripped)
            if match:
                return match.group(1)
    raise ValueError('missing [package] version in Cargo.toml')


def replace_manifest_version(text, new_version):
    lines = text.splitlines(keepends=True)
    in_package = False
    for index, line in enumerate(lines):
        stripped = line.strip()
        if stripped.startswith('['):
            in_package = stripped == '[package]'
        elif in_package and re.fullmatch(r'version\s*=\s*"([^"]+)"', stripped):
            lines[index] = re.sub(r'"[^"]+"', f'"{new_version}"', line, count=1)
            return ''.join(lines)
    raise ValueError('missing [package] version in Cargo.toml')


def replace_lockfile_versions(text, new_version):
    pattern = re.compile(
        r'(\[\[package\]\]\r?\nname = "osu-radio-(?:qt|server)"\r?\nversion = ")[^"]+(")'
    )
    updated, count = pattern.subn(lambda match: f'{match.group(1)}{new_version}{match.group(2)}', text)
    if count != 2:
        raise ValueError(f'expected 2 workspace release packages in Cargo.lock, found {count}')
    return updated


def next_version(current, tags):
    if f'v{current}' not in tags:
        return current, False

    if match := re.fullmatch(r'(.+\.)(0|[1-9][0-9]*)', current):
        prefix, current_num = match.group(1), int(match.group(2))
        tag_pattern = re.compile(rf'^v{re.escape(prefix)}(0|[1-9][0-9]*)$')
        numbers = [current_num] + [
            int(m.group(1)) for tag in tags if (m := tag_pattern.fullmatch(tag))
        ]
        return f'{prefix}{max(numbers) + 1}', True

    if re.fullmatch(r'[0-9]+\.[0-9]+\.[0-9]+-[0-9A-Za-z-]+', current):
        prefix = f'{current}.'
        tag_pattern = re.compile(rf'^v{re.escape(prefix)}(0|[1-9][0-9]*)$')
        numbers = [1] + [
            int(m.group(1)) for tag in tags if (m := tag_pattern.fullmatch(tag))
        ]
        return f'{prefix}{max(numbers) + 1}', True

    if match := re.fullmatch(r'([0-9]+\.[0-9]+\.)(0|[1-9][0-9]*)', current):
        prefix, current_patch = match.group(1), int(match.group(2))
        tag_pattern = re.compile(rf'^v{re.escape(prefix)}(0|[1-9][0-9]*)$')
        numbers = [current_patch] + [
            int(m.group(1)) for tag in tags if (m := tag_pattern.fullmatch(tag))
        ]
        return f'{prefix}{max(numbers) + 1}', True

    raise ValueError(f'unsupported release version format for auto-increment: {current}')


def prepare_repo(root, tags, apply=False):
    versions = [read_manifest_version((root / path).read_text()) for path in MANIFESTS]
    if versions[0] != versions[1]:
        raise ValueError(f'Qt ({versions[0]}) and server ({versions[1]}) versions must match')
    version, changed = next_version(versions[0], set(tags))
    if apply and changed:
        for path in MANIFESTS:
            target = root / path
            target.write_text(replace_manifest_version(target.read_text(), version))
        lock_path = root / LOCKFILE
        lock_path.write_text(replace_lockfile_versions(lock_path.read_text(), version))
    return version, changed


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--root', type=Path, default=Path('.'))
    parser.add_argument('--apply', action='store_true')
    parser.add_argument('--github-output', type=Path)
    args = parser.parse_args()

    tags = subprocess.check_output(
        ['git', '-C', str(args.root), 'tag', '-l', 'v*'], text=True
    ).splitlines()
    version, changed = prepare_repo(args.root, tags, apply=args.apply)
    prerelease = 'true' if '-' in version else 'false'
    outputs = [
        f'version={version}',
        f'tag=v{version}',
        f'prerelease={prerelease}',
        f'changed={"true" if changed else "false"}',
    ]
    if args.github_output:
        with args.github_output.open('a') as handle:
            handle.write('\n'.join(outputs) + '\n')
    else:
        print('\n'.join(outputs))


if __name__ == '__main__':
    main()
