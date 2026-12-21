#!/usr/bin/env python3
"""Find blocking calls and bulk trace processing reachable from GPUI rendering."""

import argparse
from collections import defaultdict, deque
from pathlib import Path
import subprocess
import sys

from rust_tokens import rust_tokens

ROOTS = ("crates/app/src", "crates/ui/src")
RENDER = {"render", "request_layout", "prepaint", "paint"}
BLOCKING = {("Command", "new"), ("thread", "sleep"), ("backend", "detect")}


def sources(staged):
    if not staged:
        return {str(p): p.read_text() for root in ROOTS for p in Path(root).rglob("*.rs")}

    # Read the entire indexed graph, including unchanged callers, in two Git calls.
    entries = subprocess.check_output(["git", "ls-files", "--stage", "-z", "--", *ROOTS])
    blobs = {}
    for entry in entries.split(b"\0"):
        if entry.endswith(b".rs"):
            info, path = entry.split(b"\t", 1)
            blobs[path.decode()] = info.split()[1]
    batch = subprocess.run(["git", "cat-file", "--batch"], check=True, stdout=subprocess.PIPE,
                           input=b"".join(oid + b"\n" for oid in blobs.values()))
    result = {}
    offset = 0
    for path in blobs:
        end = batch.stdout.index(b"\n", offset)
        size = int(batch.stdout[offset:end].split()[2])
        result[path] = batch.stdout[end + 1:end + 1 + size].decode()
        offset = end + size + 2
    return result


def background(tokens, pairs, i):
    """Only skip deferred work. cx.spawn and listener callbacks run on the foreground."""
    if tokens[i] not in ("spawn", "background_spawn"):
        return False
    if tokens[i + 2] not in ("async", "move", "|"):
        return False
    if tokens[i] == "background_spawn" or tokens[i - 2:i] == ["thread", "::"]:
        return True
    if tokens[i - 4:i] == ["background_executor", "(", ")", "."]:
        return True
    # Walk back through thread::Builder::new().name(...).spawn(...).
    end = i - 2
    while end > 0 and tokens[end] == ")" and tokens[end + 1] == ".":
        start = pairs[end]
        if tokens[start - 5:start] == ["thread", "::", "Builder", "::", "new"]:
            return True
        end = start - 3
    return False


TRACE_BULK = {"clone", "cloned", "to_vec", "to_owned", "iter", "into_iter", "values", "values_mut"}


def trace_lookup_end(tokens, pairs, i):
    """Skip one map lookup and optional slice conversions, never a row index."""
    j = i + 1
    if tokens[j:j + 3] == [".", "get", "("]:
        j = pairs[j + 2] + 1
    while tokens[j:j + 1] == ["."] and tokens[j + 2:j + 3] == ["("]:
        if tokens[j + 1] == "map" and tokens[j + 3:j + 7] == ["Vec", "::", "as_slice", ")"]:
            j = pairs[j + 2] + 1
        elif tokens[j + 1] in ("unwrap", "unwrap_or_default", "as_slice", "as_deref"):
            j = pairs[j + 2] + 1
        else:
            break
    return j + int(tokens[j:j + 1] == ["?"])


def calls(tokens, pairs, start, end, aliases):
    trace_vars = set()
    i = start
    while i < end:
        if tokens[i] == "let":
            trace_vars.discard(tokens[i + 1])
        if tokens[i] == "map_worker_traces" or tokens[i] in trace_vars:
            j = i + 1
            if tokens[i] == "map_worker_traces":
                j = trace_lookup_end(tokens, pairs, i)
                if tokens[j:j + 1] == [";"]:
                    k = i - 1
                    while k >= start and (tokens[k] in (".", "&") or tokens[k].isidentifier()):
                        k -= 1
                    if k >= start + 2 and tokens[k] == "=" and tokens[k - 2] == "let":
                        trace_vars.add(tokens[k - 1])
            if j + 2 < end and tokens[j] == "." and tokens[j + 2] == "(" and tokens[j + 1] in TRACE_BULK:
                yield i, f"map_worker_traces.{tokens[j + 1]}", True
        elif tokens[i] == "in" and tokens[i + 1] in trace_vars and tokens[i + 2] == "{":
            yield i, "map_worker_traces loop", True
        if tokens[i + 1] == "(" and tokens[i].isidentifier():
            if background(tokens, pairs, i):
                i = pairs[i + 1] + 1
                continue
            name = aliases.get(tokens[i], tokens[i])
            owner = aliases.get(tokens[i - 2], tokens[i - 2]) if tokens[i - 1] == "::" else ""
            if (owner, name) in BLOCKING:
                yield i, f"{owner}::{name}", True
            elif tokens[i - 1] not in ("::", ".") and name in ("detect", "sleep") and tokens[i] in aliases:
                yield i, name, True
            else:
                yield i, name, False
        i += 1


def functions(source):
    items = [(offset, token) for offset, token in rust_tokens(source) if not token.startswith("//")]
    tokens = [token for _, token in items]

    def line(n):
        return source.count("\n", 0, items[n][0]) + 1

    stack, pairs, aliases = [], {}, {}
    for i, token in enumerate(tokens):
        if token in ("(", "{", "["):
            stack.append(i)
        elif token in (")", "}", "]"):
            start = stack.pop()
            pairs[start], pairs[i] = i, start
        elif token == "use":
            stop = next((j for j in range(i + 1, len(tokens)) if tokens[j] == ";"), len(tokens))
            for j in range(i + 1, stop):
                name = tokens[j]
                if name in ("detect", "sleep") and not any(
                    owner in tokens[i + 1:j] and method == name for owner, method in BLOCKING
                ):
                    continue
                if name in ("Command", "thread", "backend", "sleep", "detect"):
                    alias = tokens[j + 2] if tokens[j + 1:j + 2] == ["as"] else name
                    aliases[alias] = name
    for i, token in enumerate(tokens):
        if token != "fn" or not tokens[i + 1].isidentifier():
            continue
        start = i + 2
        while start < len(tokens) and tokens[start] not in ("{", ";"):
            start += 1
        if start not in pairs:
            continue
        edges = [(name, line(pos) if blocked else None) for pos, name, blocked
                 in calls(tokens, pairs, start + 1, pairs[start], aliases)]
        yield tokens[i + 1], line(i), edges


def check(files):
    """Resolve same-file or unique helper names, then propagate violations to callers."""
    by_name, local, edges = defaultdict(list), defaultdict(list), {}
    for path, source in files.items():
        for name, line, calls_in_body in functions(source):
            key = (path, line, name)
            by_name[name].append(key)
            local[path, name].append(key)
            edges[key] = calls_in_body

    parents, queue = defaultdict(set), deque()
    for caller, calls_in_body in edges.items():
        for name, blocked_line in calls_in_body:
            if blocked_line:
                queue.append((caller, f"{name} ({caller[0]}:{blocked_line})"))
                continue
            targets = local.get((caller[0], name)) or by_name.get(name, [])
            if len(targets) == 1:
                parents[targets[0]].add(caller)

    seen, errors = set(), []
    while queue:
        key, chain = queue.popleft()
        if key in seen:
            continue
        seen.add(key)
        path, line, name = key
        chain = f"{name} -> {chain}"
        if name in RENDER or name.startswith("render_"):
            errors.append(f"{path}:{line}: {chain}")
            continue
        for caller in sorted(parents[key]):
            queue.append((caller, chain))
    return sorted(errors)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--staged", action="store_true", help="Check the complete Git index")
    files = sources(parser.parse_args().staged)
    if not files:
        parser.error("No Rust sources found. Run from the repository root.")
    errors = check(files)
    for error in errors:
        print(f"ERROR: {error}", file=sys.stderr)
    if errors:
        print("Move probes to background_executor and render trace rows by visible index.", file=sys.stderr)
    return bool(errors)


if __name__ == "__main__":
    raise SystemExit(main())
