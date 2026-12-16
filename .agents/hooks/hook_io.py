"""Parse Claude Code or Antigravity (agy) hook JSON from stdin for shell hooks."""

import base64
import json
import sys


def b64(s: str) -> str:
    return ":" + base64.b64encode(s.encode("utf-8")).decode("ascii")


def main() -> None:
    kind = sys.argv[1] if len(sys.argv) > 1 else "basic"
    fmt_arg = sys.argv[2] if len(sys.argv) > 2 else ""
    fmt_default = fmt_arg if fmt_arg in ("agy", "claude") else "claude"

    raw = sys.stdin.read().strip()
    data = {}
    if raw:
        try:
            loaded = json.loads(raw)
            if isinstance(loaded, dict):
                data = loaded
        except Exception:
            data = {}

    is_agy = (
        ("hookEventName" in data)
        or ("toolCall" in data)
        or ("workspacePaths" in data)
        or ("terminationReason" in data)
        or ("continuationActive" in data)
    )
    fmt = fmt_arg if fmt_arg in ("agy", "claude") else ("agy" if is_agy else "claude")
    if not data:
        fmt = fmt_default

    cwd = data.get("cwd") or ""
    ws_list = data.get("workspacePaths")
    ws = (
        ws_list[0]
        if isinstance(ws_list, list) and ws_list and isinstance(ws_list[0], str)
        else ""
    )

    if kind == "guard":
        cmd = ""
        tc = data.get("toolCall")
        if isinstance(tc, dict):
            args = tc.get("args")
            if isinstance(args, dict):
                cmd = args.get("CommandLine") or ""
        if not cmd:
            ti = data.get("tool_input")
            if isinstance(ti, dict):
                cmd = ti.get("command") or ""
        print(fmt)
        print(b64(str(cmd)))
        print(b64(str(cwd)))
        print(b64(str(ws)))
    elif kind == "stop":
        active = "1" if bool(data.get("stop_hook_active") or data.get("continuationActive")) else "0"
        term_reason = data.get("terminationReason") or ""
        print(fmt)
        print(active)
        print(b64(str(term_reason)))
        print(b64(str(cwd)))
        print(b64(str(ws)))
    else:
        print(fmt)
        print(b64(str(cwd)))
        print(b64(str(ws)))


if __name__ == "__main__":
    main()
