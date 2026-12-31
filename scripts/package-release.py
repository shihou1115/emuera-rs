#!/usr/bin/env python3
"""Release packaging helper for emuera-rs.

Subcommands:
  check-version   Verify that a release tag matches Cargo.toml and tauri.conf.json,
                  and print the tag used for artifact names.
  package         Stage and package a Windows ZIP or Linux tar.gz with a SHA-256 file.
  release-notes   Build the GitHub Release body from docs/RELEASE_NOTES_<TAG>.md.

Only the Python 3 standard library is used.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import shutil
import stat
import sys
import tarfile
import zipfile
from pathlib import Path

try:
    import tomllib
except ModuleNotFoundError:  # Python < 3.11
    tomllib = None

# Existing v0.1.6 binaries refuse ZIPs with more entries than this
# (apps/tauri/src-tauri/src/updater.rs MAX_ZIP_ENTRIES).
MAX_ZIP_ENTRIES = 64

DEMO_REL = Path("examples") / "llm-demo"
# Top-level demo files shipped in release packages.
DEMO_ROOT_FILES = ("README.md", "mock_playtest.json")
# Demo subfolders and the file extensions (lower case) allowed in each.
DEMO_DIRS = {
    "CSV": (".csv", ".config"),  # .config: _default.config (the demo's window width)
    "ERB": (".erb", ".erh", ".erd"),
}
# Root documents: (source relative to repo root, name in the package).
ROOT_DOCS = (
    ("README.md", "README.md"),
    ("README.ja.md", "README.ja.md"),
    ("LICENSE", "LICENSE"),
    ("docs/LLM_GUIDE.md", "LLM_GUIDE.md"),
    ("docs/COMFYUI_GUIDE.md", "COMFYUI_GUIDE.md"),
    ("docs/CPU_IMAGE_GUIDE.md", "CPU_IMAGE_GUIDE.md"),
)
ARCHIVE_LINK_REWRITES = (
    ("docs/LLM_GUIDE.md", "LLM_GUIDE.md"),
    ("docs/COMFYUI_GUIDE.md", "COMFYUI_GUIDE.md"),
    ("docs/CPU_IMAGE_GUIDE.md", "CPU_IMAGE_GUIDE.md"),
)
# Cargo build output stem -> packaged binary stem.
BINARIES = (
    ("emuera-tauri", "emuera-rs"),
    ("emuera-cli", "emuera-cli"),
)
PACKAGED_ROOT_BINARIES = frozenset(
    f"{dest}{ext}" for _, dest in BINARIES for ext in ("", ".exe")
)
PLATFORMS = {
    "windows": {"suffix": "windows-x64", "exe": ".exe", "archive": ".zip"},
    "linux": {"suffix": "linux-x64", "exe": "", "archive": ".tar.gz"},
}
# Never ship these, even if they somehow pass the allowlist.
FORBIDDEN_RE = re.compile(
    r"(^|/)(\.gitignore|save[^/]*\.sav|[^/]*\.llm_mem\.json|[^/]*~|[^/]*\.(bak|tmp|orig|swp|old))$",
    re.IGNORECASE,
)


def fail(message: str) -> None:
    print(f"error: {message}", file=sys.stderr)
    sys.exit(1)


# ---------------------------------------------------------------- versions


def cargo_version(repo: Path) -> str:
    text = (repo / "Cargo.toml").read_text(encoding="utf-8")
    if tomllib is not None:
        data = tomllib.loads(text)
        version = data.get("workspace", {}).get("package", {}).get("version")
    else:
        match = re.search(
            r'^\[workspace\.package\][^\[]*?^version\s*=\s*"([^"]+)"', text, re.MULTILINE | re.DOTALL
        )
        version = match.group(1) if match else None
    if not version:
        fail("Cargo.toml has no [workspace.package].version")
    return version


def tauri_version(repo: Path) -> str:
    conf = repo / "apps" / "tauri" / "src-tauri" / "tauri.conf.json"
    version = json.loads(conf.read_text(encoding="utf-8")).get("version")
    if not version:
        fail(f"{conf} has no \"version\"")
    return version


def cmd_check_version(args: argparse.Namespace) -> None:
    repo = Path(args.repo_root).resolve()
    cargo = cargo_version(repo)
    tauri = tauri_version(repo)
    if args.tag:
        version = args.tag[1:] if args.tag.startswith("v") else args.tag
        errors = []
        if version != cargo:
            errors.append(f"tag {args.tag} != Cargo.toml [workspace.package].version {cargo}")
        if version != tauri:
            errors.append(f"tag {args.tag} != tauri.conf.json version {tauri}")
        if errors:
            fail("; ".join(errors))
        tag = args.tag
    else:
        if cargo != tauri:
            fail(f"Cargo.toml version {cargo} != tauri.conf.json version {tauri}")
        tag = f"v{cargo}"
    print(tag)


# ---------------------------------------------------------------- staging


def demo_files(repo: Path) -> list[tuple[Path, str]]:
    """Clean distribution files of examples/llm-demo as (source, relative name)."""
    demo = repo / DEMO_REL
    files: list[tuple[Path, str]] = []
    for name in DEMO_ROOT_FILES:
        src = demo / name
        if not src.is_file():
            fail(f"missing demo file: {src}")
        files.append((src, f"{DEMO_REL.as_posix()}/{name}"))
    for sub, exts in DEMO_DIRS.items():
        folder = demo / sub
        if not folder.is_dir():
            fail(f"missing demo folder: {folder}")
        picked = [
            p
            for p in sorted(folder.iterdir(), key=lambda p: p.name)
            if p.is_file() and not p.name.startswith(".") and p.suffix.lower() in exts
        ]
        if not picked:
            fail(f"demo folder has no files: {folder}")
        files.extend((p, f"{DEMO_REL.as_posix()}/{sub}/{p.name}") for p in picked)
    return files


def collect(repo: Path, bin_dir: Path, platform: str) -> list[tuple[Path, str]]:
    exe = PLATFORMS[platform]["exe"]
    files: list[tuple[Path, str]] = []
    for src_name, dest_name in BINARIES:
        src = bin_dir / f"{src_name}{exe}"
        if not src.is_file():
            fail(f"missing binary: {src}")
        files.append((src, f"{dest_name}{exe}"))
    for rel, dest in ROOT_DOCS:
        src = repo / rel
        if not src.is_file():
            fail(f"missing document: {src}")
        files.append((src, dest))
    files.extend(demo_files(repo))
    for _, rel in files:
        if FORBIDDEN_RE.search(rel):
            fail(f"refusing to package forbidden file: {rel}")
    return files


def stage(files: list[tuple[Path, str]], stage_dir: Path) -> None:
    if stage_dir.exists():
        shutil.rmtree(stage_dir)
    for src, rel in files:
        dst = stage_dir / rel
        dst.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(src, dst)
        if rel in ("README.md", "README.ja.md"):
            text = dst.read_text(encoding="utf-8")
            for old, new in ARCHIVE_LINK_REWRITES:
                text = text.replace(old, new)
            dst.write_text(text, encoding="utf-8", newline="\n")
        if rel in PACKAGED_ROOT_BINARIES:
            dst.chmod(dst.stat().st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)


# ---------------------------------------------------------------- archives


def write_zip(stage_dir: Path, rels: list[str], archive: Path) -> None:
    top = stage_dir.name
    if len(rels) > MAX_ZIP_ENTRIES:
        fail(f"{len(rels)} ZIP entries exceed the updater limit of {MAX_ZIP_ENTRIES}")
    with zipfile.ZipFile(archive, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=9) as zf:
        for rel in rels:
            # File entries only: no separate directory entries.
            zf.write(stage_dir / rel, f"{top}/{rel}")
    verify_zip(archive, top, rels)


def verify_zip(archive: Path, top: str, rels: list[str]) -> None:
    with zipfile.ZipFile(archive) as zf:
        names = zf.namelist()
        bad = zf.testzip()
        if bad is not None:
            fail(f"corrupt ZIP entry: {bad}")
    if len(names) > MAX_ZIP_ENTRIES:
        fail(f"{len(names)} ZIP entries exceed the updater limit of {MAX_ZIP_ENTRIES}")
    expected = sorted(f"{top}/{rel}" for rel in rels)
    if sorted(names) != expected:
        fail("ZIP contents do not match the staged files")
    for name in names:
        if name.endswith("/") or "\\" in name or name.startswith("/") or ".." in name.split("/"):
            fail(f"invalid ZIP entry name: {name}")


def write_tar(stage_dir: Path, rels: list[str], archive: Path) -> None:
    top = stage_dir.name

    def clean(info: tarfile.TarInfo) -> tarfile.TarInfo:
        info.uid = info.gid = 0
        info.uname = info.gname = ""
        rel = info.name[len(top) + 1 :] if info.name.startswith(f"{top}/") else ""
        if info.isdir() or rel in PACKAGED_ROOT_BINARIES:
            info.mode = 0o755
        else:
            info.mode = 0o644
        return info

    with tarfile.open(archive, "w:gz") as tf:
        tf.add(stage_dir, arcname=top, recursive=False, filter=clean)
        dirs_added: set[str] = set()
        for rel in rels:
            parts = rel.split("/")[:-1]
            for i in range(1, len(parts) + 1):
                d = "/".join(parts[:i])
                if d not in dirs_added:
                    dirs_added.add(d)
                    tf.add(stage_dir / d, arcname=f"{top}/{d}", recursive=False, filter=clean)
            tf.add(stage_dir / rel, arcname=f"{top}/{rel}", recursive=False, filter=clean)
    with tarfile.open(archive, "r:gz") as tf:
        names = {m.name for m in tf.getmembers() if m.isfile()}
    if names != {f"{top}/{rel}" for rel in rels}:
        fail("tar.gz contents do not match the staged files")


def sha256_upper(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as fh:
        for chunk in iter(lambda: fh.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest().upper()


def cmd_package(args: argparse.Namespace) -> None:
    repo = Path(args.repo_root).resolve()
    bin_dir = Path(args.bin_dir).resolve()
    out_dir = Path(args.out_dir).resolve()
    out_dir.mkdir(parents=True, exist_ok=True)
    info = PLATFORMS[args.platform]
    if not re.fullmatch(r"v[0-9A-Za-z.+-]+", args.tag):
        fail(f"invalid tag: {args.tag}")
    base = f"emuera-rs-{args.tag}-{info['suffix']}"
    stage_dir = out_dir / base
    files = collect(repo, bin_dir, args.platform)
    stage(files, stage_dir)
    rels = [rel for _, rel in files]

    archive = out_dir / f"{base}{info['archive']}"
    if archive.exists():
        archive.unlink()
    if args.platform == "windows":
        write_zip(stage_dir, rels, archive)
    else:
        write_tar(stage_dir, rels, archive)

    digest = sha256_upper(archive)
    sha_file = out_dir / f"{archive.name}.sha256"
    sha_file.write_text(f"{digest}  {archive.name}\n", encoding="utf-8", newline="\n")
    print(f"archive={archive}")
    print(f"entries={len(rels)}")
    print(f"sha256={digest}")
    output = os.environ.get("GITHUB_OUTPUT")
    if output:
        with open(output, "a", encoding="utf-8", newline="\n") as fh:
            fh.write(f"archive={archive.name}\nsha256={digest}\nentries={len(rels)}\n")


# ---------------------------------------------------------------- notes


def notes_path(repo: Path, tag: str) -> Path:
    stem = re.sub(r"[^0-9A-Za-z]", "_", tag).upper()
    return repo / "docs" / f"RELEASE_NOTES_{stem}.md"


def cmd_release_notes(args: argparse.Namespace) -> None:
    repo = Path(args.repo_root).resolve()
    digest = args.zip_sha256.strip().upper()
    if not re.fullmatch(r"[0-9A-F]{64}", digest):
        fail(f"invalid SHA-256: {args.zip_sha256}")
    line = f"SHA-256 (zip): `{digest}`"
    src = notes_path(repo, args.tag)
    if src.is_file():
        body = src.read_text(encoding="utf-8").replace("\r\n", "\n").rstrip("\n")
        if digest not in body.upper():
            body = f"{body}\n\n{line}"
        generate = False
    else:
        print(f"note: {src} not found; using generated notes", file=sys.stderr)
        body = line
        generate = True
    out = Path(args.out)
    out.write_text(body + "\n", encoding="utf-8", newline="\n")
    print(f"generate_notes={'true' if generate else 'false'}")
    output = os.environ.get("GITHUB_OUTPUT")
    if output:
        with open(output, "a", encoding="utf-8", newline="\n") as fh:
            fh.write(f"generate_notes={'true' if generate else 'false'}\n")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--repo-root", default=".", help="repository root (default: .)")
    sub = parser.add_subparsers(dest="command", required=True)

    p = sub.add_parser("check-version", help="verify tag/version consistency and print the tag")
    p.add_argument("--tag", default="", help="release tag such as v0.1.7 (empty: use Cargo.toml)")
    p.set_defaults(func=cmd_check_version)

    p = sub.add_parser("package", help="stage and package release files")
    p.add_argument("--platform", choices=sorted(PLATFORMS), required=True)
    p.add_argument("--tag", required=True)
    p.add_argument("--bin-dir", default="target/release")
    p.add_argument("--out-dir", default="dist")
    p.set_defaults(func=cmd_package)

    p = sub.add_parser("release-notes", help="build the release body")
    p.add_argument("--tag", required=True)
    p.add_argument("--zip-sha256", required=True)
    p.add_argument("--out", required=True)
    p.set_defaults(func=cmd_release_notes)

    args = parser.parse_args()
    args.func(args)


if __name__ == "__main__":
    main()
