"""Create separate, version-checked test copies for ERB diagnostics."""
import argparse
import hashlib
from pathlib import Path

from variant_smoke import discover, stage

# Paths are relative to era_test. Line numbers refer to the unmodified files.
PATCHES = {
    "erafgokplus-0.01.03": {
        "SCENARIO_EVENT/_FUNCTION_SCENARIO_EVENT.ERB": (
            "63e301d235d4960aba31938ee9ef2b2f5dc67a4aa8805cae6bb464ee1ca2f513",
            {48: (", -1", ', "-1"'), 49: (", -1", ', "-1"')}),
    },
    "erablue_resort-main": {
        "INFO.ERB": (
            "055fa1457bc935c1ec8a06f9bcc8d75bb5ccb16192608488fc89eba4cd6014ef",
            {253: (", LOCALS:1)", ")"), 264: (", LOCALS:1)", ")"),
             1752: (", 在室キャラ:1)", ")")}),
        "おさわりモード/おさわりモード.ERB": (
            "58f3992118d967bafc14a5bbb605d153f3860208cd7f5df8cffb3c4c5aeea4a2",
            {1072: ("SIF CFLAG:TARGET:滞在期間 < 0", "IF CFLAG:TARGET:滞在期間 >= 0"),
             1073: ("CONTINUE", ""), 1120: ("SKIPDISP 0", "SKIPDISP 0\n\t\tENDIF")}),
    },
    "erafl-release": {
        "SKILLS/FUNCTIONS_SKILL.ERB": (
            "a8be54e5fcb97c0cb0ae2376ed84ef4b8f212eefad43f75dd26c65b645fcc71a",
            {22: ('VARSIZE("SKILL_GENRE")', "SKILL_GENRE_NUM")}),
        "SYSTEM/SHOW_INFO/SHOW_INFO_ACTION.ERB": (
            "3afff4fd95288864863ed9516be00c51b8c75d30f8ea97044d3dc9609faf1edc",
            {n: ("CHARA_IDX, ,", "CHARA_IDX, 0,") for n in (54, 174)}),
    },
    "SinEraTemseiP0.6.1/Data": {
        "RPG/スキル関係/50_システム・基本行動/SKILL2311_変身悪魔変更.ERB": (
            "9e150821327f0af9004be29d6bc53cb39f34f81177855b79bb8e85bf1a4ad4ad",
            {124: ("CONTINUE", "RETURN 0")}),
        "RPG/依頼/REQUEST_36_白き刃の後継者/REQUEST_36_白き刃の後継者_ENEMY_AI.ERB": (
            "0f3baf0f6438c918f8f1541f67aa4a821b9a578ae7e88925b8a4ec70afe8b92d",
            {n: ("BREAK", "") for n in (466, 469)}),
        "RPG/戦闘/LINKAGE.ERB": (
            "4959df1551684744dfeca90beda096e657873fd6280aeb6e06c6908fbe45cc24",
            {288: ("CONTINUE", "GOTO INPUT_LOOP")}),
    },
}


def corrected(data, digest, edits):
    if hashlib.sha256(data).hexdigest() != digest:
        raise ValueError("unexpected source version")
    lines = data.splitlines(keepends=True)
    for number, (old, new) in edits.items():
        line = lines[number - 1]
        if line.count(old.encode()) != 1:
            raise ValueError(f"unexpected text at line {number}")
        newline = "\r\n" if line.endswith(b"\r\n") else "\n"
        lines[number - 1] = line.replace(old.encode(), new.replace("\n", newline).encode()) if new else b""
    return b"".join(lines)


def patch_copy(game, patches):
    changes = {}
    for name, (digest, edits) in patches.items():
        path = game / "ERB" / name
        try:
            changes[path] = corrected(path.read_bytes(), digest, edits)
        except ValueError as exc:
            raise ValueError(f"{path}: {exc}") from exc
    for path, data in changes.items():
        path.write_bytes(data)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--only", choices=PATCHES, help="create just one variant copy")
    args = parser.parse_args()
    root, output = args.root.resolve(strict=True), args.output.resolve()
    if output == root or root in output.parents:
        parser.error("output must be outside the source tree")
    games = set(discover(root))
    selected = [args.only] if args.only else PATCHES
    for name in selected:
        if root / name not in games:
            parser.error(f"missing game: {name}")
    output.mkdir(parents=True, exist_ok=False)
    for name in selected:
        dest = output / name
        stage(root / name, dest)
        patch_copy(dest, PATCHES[name])
        print(f"Patched {dest}", flush=True)


if __name__ == "__main__":
    main()
