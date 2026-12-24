#!/usr/bin/env python3
"""文风体检和重合定位。只用标准库；只读输入，不写任何文件；结果是 JSON。用法见 README.md。"""

import sys

sys.dont_write_bytecode = True  # 不在 Studio 里留 __pycache__

import argparse
import json
import os

import overlap
import style
from documents import AuditError


class Parser(argparse.ArgumentParser):
    def error(self, message):
        raise AuditError(f"参数不对（{message}），加 -h 看用法。")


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


def parser():
    top = Parser(prog="text_audit.py", description="文风体检和重合定位，输出 JSON")
    commands = top.add_subparsers(dest="command", required=True, parser_class=Parser)
    for module in (style, overlap):
        module.add_command(commands, positive)
    return top


def main(argv=None):
    for stream in (sys.stdout, sys.stderr):
        stream.reconfigure(encoding="utf-8", errors="backslashreplace")
    try:
        args = parser().parse_args(argv)
        result = {"command": args.command}
        result.update(args.run(args))
    except AuditError as e:
        print(e, file=sys.stderr)
        return 2
    try:
        json.dump(result, sys.stdout, ensure_ascii=False, indent=1)
        print(flush=True)
    except BrokenPipeError:
        # 接在 head 后面：别再为冲不出去的缓冲报一遍
        os.dup2(os.open(os.devnull, os.O_WRONLY), sys.stdout.fileno())
    return 0


if __name__ == "__main__":
    sys.exit(main())
