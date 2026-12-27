#!/usr/bin/env python3
"""Decide quais grupos de jobs da CI um conjunto de arquivos alterados exige."""
from __future__ import annotations

import sys

CONTRACT = 'apps/desktop/src/app/core/tauri/contract/'
TAURI = 'apps/desktop/src-tauri/'
DOCS_PREFIXES = ('docs/', 'LICENSE-')
RUST_PREFIXES = ('crates/', 'apps/cli/', TAURI, 'tests/', 'infra/', '.cargo/')
RUST_FILES = {'Cargo.toml', 'Cargo.lock', 'clippy.toml', 'deny.toml', 'rust-toolchain.toml'}
ANGULAR_FILES = {'package.json', 'pnpm-lock.yaml', 'pnpm-workspace.yaml'}


def groups(path: str) -> set[str]:
    if path.startswith(CONTRACT):
        return {'rust', 'angular'}
    if path.startswith(RUST_PREFIXES) or path in RUST_FILES:
        return {'rust'}
    if path.startswith('apps/desktop/') or path in ANGULAR_FILES:
        return {'angular'}
    if path.startswith(DOCS_PREFIXES) or path.endswith('.md'):
        return set()
    return {'rust', 'angular'}


def classify(paths: list[str]) -> dict[str, bool]:
    needed = set().union(*(groups(path) for path in paths)) if paths else {'rust', 'angular'}
    return {'rust': 'rust' in needed, 'angular': 'angular' in needed, 'tauri': bool(needed)}


def main() -> int:
    paths = [line for line in sys.stdin.read().splitlines() if line]
    for name, value in classify(paths).items():
        print(f'{name}={str(value).lower()}')
    return 0


if __name__ == '__main__':
    raise SystemExit(main())
