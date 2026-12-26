#!/usr/bin/env python3
"""文风体检、重合定位、读检测报告、两轮对比。只用标准库；只读输入，带 --save 才往轮次文件夹里写。用法见 README.md。"""

import sys

sys.dont_write_bytecode = True  # 不在 Studio 里留 __pycache__

import argparse
import importlib
import json
import os
import re

INTERFACE = 3  # 几个文件要配套，每份都写着这一行；它们之间的约定变了，一起加一

HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    sys.path.insert(0, HERE)  # `python3 -I` 不放脚本所在的文件夹
REPORT = ("documents", "overlap", "rounds", "cnki", "fanyu", "report")
# 每个命令用到哪几份
NEEDS = {
    "style": ("documents", "style"),
    "overlap": ("documents", "overlap"),
    "report": REPORT,
    "locate": (*REPORT, "locate"),
    "compare": (*REPORT, "locate", "compare"),
}


class BadArguments(Exception):
    pass


class Parser(argparse.ArgumentParser):
    def error(self, message):
        raise BadArguments(f"参数不对（{message}），加 -h 看用法。")


def unmatched(commands):
    """这几个命令用到的里面，缺的、和这一份配不上的文件，和怎么办。Pith 升级时不换改过的、不补删掉的。"""
    strict = commands not in (["style"], ["overlap"])  # 这两个用改过的旧文件也行
    for name in dict.fromkeys(name for command in commands for name in NEEDS[command]):
        path = os.path.join(HERE, f"{name}.py")
        found = interface(path)
        if found is None:
            return f"缺了 {path}，或者读不了。{remedy(path, INTERFACE)}"
        if strict and found != INTERFACE:
            mine = os.path.join(HERE, "text_audit.py")
            if found and interface(mine + ".new") == found:
                path = mine  # 旧的是这一份
            return f"{path} 和别的文件不是一版的，多半是改过，Pith 升级时留着没换。{remedy(path, found if path == mine else INTERFACE)}"
    return ""


def interface(path):
    """这份文件写的 INTERFACE；没写是 0，读不了是 None。"""
    try:
        with open(path, encoding="utf-8") as f:
            found = re.search(r"^INTERFACE = (\d+)", f.read(), re.MULTILINE)
    except (OSError, ValueError):
        return None
    return int(found.group(1)) if found else 0


def remedy(path, wanted):
    name = os.path.basename(path)
    if interface(path + ".new") == wanted:
        return f"旁边的 {name}.new 是配套的新版：先把你的改动另存到别的脚本文件夹，再把它改名成 {name} 就能用。"
    return ("先把你的改动另存到别的脚本文件夹，再把这一份换成 Pith 自带的"
            "（源在 Pith 仓库的 src-tauri/defaults/scripts/text-audit/）。")


def positive(text):
    try:
        value = int(text)
    except ValueError:
        value = 0
    if value < 1:
        raise argparse.ArgumentTypeError(f"要正整数：{text}")
    if value > 1000000:
        raise argparse.ArgumentTypeError(f"太大了：{text}")
    return value


def parser(names):
    top = Parser(prog="text_audit.py", description="文风体检、重合定位、读检测报告、两轮对比，输出 JSON")
    commands = top.add_subparsers(dest="command", required=True, parser_class=Parser)
    for name in names:
        importlib.import_module(name).add_command(commands, positive)
    return top


def main(argv=None):
    for stream in (sys.stdout, sys.stderr):
        stream.reconfigure(encoding="utf-8", errors="backslashreplace")
    argv = sys.argv[1:] if argv is None else argv
    # 只读这个命令用到的，别的缺了不碍事
    names = argv[:1] if argv[:1] and argv[0] in NEEDS else list(NEEDS)
    why = unmatched(names)
    if why:
        print(why, file=sys.stderr)
        return 2
    from documents import AuditError
    try:
        args = parser(names).parse_args(argv)
        result = args.run(args)
    except (AuditError, BadArguments) as e:
        print(e, file=sys.stderr)
        return 2
    try:
        if isinstance(result, str):
            print(result, end="", flush=True)  # compare 的 md、rows
        else:
            json.dump({"command": args.command, **result}, sys.stdout, ensure_ascii=False, indent=1)
            print(flush=True)
    except BrokenPipeError:
        # 接在 head 后面：别再为冲不出去的缓冲报一遍
        os.dup2(os.open(os.devnull, os.O_WRONLY), sys.stdout.fileno())
    return 0


if __name__ == "__main__":
    sys.exit(main())
