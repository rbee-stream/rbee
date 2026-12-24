#!/usr/bin/env python3
"""Views for the untangle audit (UNTANGLE.md). Usage: map.py skeleton|cochange [path-prefix ...]

skeleton: Rust and TypeScript files with function bodies removed.
cochange: files in different top areas that keep changing in the same commits.
"""
import collections, itertools, re, subprocess, sys


def git(*args):
    return subprocess.run(["git", *args], capture_output=True, text=True, check=True).stdout


def skeleton(prefixes):
    for path in git("ls-files", *prefixes).split("\n"):
        if not re.search(r"\.(rs|tsx?)$", path) or re.search(r"\.d\.ts$|\.stories\.|/tests?/|\.test\.", path):
            continue
        try:
            lines = open(path, encoding="utf-8").read().split("\n")
        except OSError:
            continue
        print(f"\n=== {path} ({len(lines)})")
        skip = None
        for number, line in enumerate(lines, 1):
            indent = len(line) - len(line.lstrip())
            if skip is not None:
                if line.strip() and indent <= skip:
                    skip = None
                    if re.match(r"\s*[})\]]", line):
                        continue
                else:
                    continue
            if re.match(r"\s*(//|\*|/\*)", line) or not line.strip():
                continue
            if re.match(r"\s*#\[cfg\(test\)\]", line):
                break
            print(f"{number}: {line}")
            if re.search(r"\bfn \w+|\bfunction \w+|=> \{$", line) and line.rstrip().endswith("{"):
                skip = indent


def area(path):
    return "/".join(path.split("/")[:2])


def cochange():
    pairs, single = collections.Counter(), collections.Counter()
    for commit in git("log", "--no-merges", "--name-only", "--pretty=format:%x00").split("\0"):
        files = sorted({f for f in commit.split("\n") if f and not re.search(r"\.(md|lock|png|svg)$|lock\.yaml$", f)})
        if not 2 <= len(files) <= 60:
            continue
        single.update(files)
        pairs.update(p for p in itertools.combinations(files, 2) if area(p[0]) != area(p[1]))
    for (a, b), n in pairs.most_common(80):
        if n >= 2:
            print(f"{n} ({n / min(single[a], single[b]):.0%})  {a}  <->  {b}")


if __name__ == "__main__":
    {"skeleton": lambda: skeleton(sys.argv[2:]), "cochange": cochange}[sys.argv[1]]()
