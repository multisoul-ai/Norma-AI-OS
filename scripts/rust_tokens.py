"""Small Rust lexer shared by the source checks."""

import re

RAW = re.compile(r'(?:br|cr|r)(#*)"')
TOKEN = re.compile(r"""(?:b|c)?"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])'|[A-Za-z_][A-Za-z_0-9]*|::|\S""", re.S)


def rust_tokens(source):
    """Yield offsets and tokens, including line comments but skipping nested block comments."""
    i = 0
    while i < len(source):
        if source[i].isspace():
            i += 1
        elif source.startswith("//", i):
            end = source.find("\n", i)
            end = len(source) if end == -1 else end
            yield i, source[i:end]
            i = end
        elif source.startswith("/*", i):
            depth = 1
            i += 2
            while i < len(source) and depth:
                if source.startswith("/*", i):
                    depth += 1
                    i += 2
                elif source.startswith("*/", i):
                    depth -= 1
                    i += 2
                else:
                    i += 1
        else:
            raw = RAW.match(source, i)
            if raw:
                end_marker = '"' + raw[1]
                end = source.find(end_marker, raw.end())
                end = len(source) if end == -1 else end + len(end_marker)
            else:
                end = TOKEN.match(source, i).end()
            yield i, source[i:end]
            i = end
