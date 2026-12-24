#!/usr/bin/env python3
"""文风体检、重合定位、读检测报告、两轮对比。只用标准库；只读输入，带 --save 才往轮次文件夹里写。用法见 README.md。"""

import sys

sys.dont_write_bytecode = True  # 不在 Studio 里留 __pycache__

import argparse
import json
import os

import compare
import locate
import overlap
import report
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
    top = Parser(prog="text_audit.py", description="文风体检、重合定位、读检测报告、两轮对比，输出 JSON")
    commands = top.add_subparsers(dest="command", required=True, parser_class=Parser)
    for module in (style, overlap, report, locate, compare):
        module.add_command(commands, positive)
    return top


def main(argv=None):
    for stream in (sys.stdout, sys.stderr):
        stream.reconfigure(encoding="utf-8", errors="backslashreplace")
    try:
        args = parser().parse_args(argv)
        result = args.run(args)
    except AuditError as e:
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
