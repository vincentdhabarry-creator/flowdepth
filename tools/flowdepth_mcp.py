"""MCP bridge between flowdepth and Claude (stdio transport, no dependencies).

flowdepth writes `market-reading.json` in its data folder every few seconds.
This server exposes that file to Claude as a read-only tool. It never talks to
the app directly, so it cannot slow it down or change anything in it.

Test by hand:
    python -I flowdepth_mcp.py < requests.jsonl
"""

import json
import os
import sys
import time
from datetime import datetime, timezone
from pathlib import Path

DATA_PATH = Path(os.environ.get("FLOWSURFACE_DATA_PATH", r"D:\orderflow\test-data"))
SNAPSHOT = DATA_PATH / "market-reading.json"
STALE_AFTER_S = 15
# Legacy `initialize` handshake. Newer clients first try `server/discover`,
# get "method not found" and fall back to `initialize`.
SUPPORTED_VERSIONS = ("2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05")

READING_TOOL = {
    "name": "get_market_reading",
    "description": (
        "Live market reading from the flowdepth orderflow app, computed from real "
        "trades only (never estimated). One entry per open chart (ticker, timeframe, "
        "Candles or Footprint): last price; daily VWAP with 1 and 2 standard-deviation "
        "bands and the price distance in band widths; US cash-session volume profiles "
        "(POC, VAH, VAL, high, low, price above/inside/below value); delta since the "
        "day's start (only over candles loaded in that chart, so it can differ between "
        "charts) and over the last candles;the last 6 candles (OHLC, volume, delta, closed or still forming) with, "
        "on footprint charts, diagonal imbalances (threshold 300 %), stacked imbalances "
        "(3+ rows) and absorptions; recent large-order bubbles (price, size, side, trade "
        "count, price response) and the bubble threshold. `coverage` tells how many "
        "candles of a window have trades loaded: levels from a partly loaded window are "
        "not final. Times are Unix milliseconds (UTC)."
    ),
    "inputSchema": {
        "type": "object",
        "properties": {
            "timeframe": {
                "type": "string",
                "description": "Only charts with this timeframe, e.g. '15m' or '5m'.",
            },
            "chart_kind": {
                "type": "string",
                "enum": ["Candles", "Footprint"],
                "description": "Only candlestick or only footprint charts.",
            },
        },
        "additionalProperties": False,
    },
}


def utc(ms):
    return datetime.fromtimestamp(ms / 1000, tz=timezone.utc).strftime("%Y-%m-%d %H:%M:%S UTC")


MIN_COVERAGE = 0.9


def coverage_warnings(charts):
    """Plain warnings for levels computed from partly loaded trades."""
    warnings = []
    for chart in charts:
        name = f"{chart.get('ticker')} {chart.get('timeframe')} {chart.get('chart_kind')}"
        windows = []
        if chart.get("vwap"):
            windows.append(("VWAP", chart["vwap"].get("coverage")))
        for session in chart.get("sessions", []):
            windows.append((f"session starting {utc(session['start_ms'])}", session.get("coverage")))
        for label, coverage in windows:
            if not coverage or not coverage.get("candles"):
                continue
            ratio = coverage["candles_with_trades"] / coverage["candles"]
            if ratio < MIN_COVERAGE:
                warnings.append(
                    f"WARNING {name}: {label} is built from only "
                    f"{coverage['candles_with_trades']} of {coverage['candles']} candles "
                    "(trades still loading). Its levels are NOT final: do not use them."
                )
        if not any(bar.get("footprint") for bar in chart.get("bars", [])) and chart.get(
            "chart_kind"
        ) == "Footprint":
            warnings.append(f"NOTE {name}: no footprint trades loaded yet for the last candles.")
    return warnings


def market_reading(arguments):
    try:
        snapshot = json.loads(SNAPSHOT.read_text(encoding="utf-8"))
    except FileNotFoundError:
        return (
            f"No reading found at {SNAPSHOT}. flowdepth is probably closed, or this "
            "version of flowdepth does not write readings yet.",
            True,
        )
    except (OSError, ValueError) as error:
        return f"Could not read {SNAPSHOT}: {error}", True

    age_s = time.time() - snapshot.get("generated_at_ms", 0) / 1000
    charts = snapshot.get("charts", [])
    timeframe = arguments.get("timeframe")
    kind = arguments.get("chart_kind")
    if timeframe:
        charts = [c for c in charts if str(c.get("timeframe", "")).lower() == timeframe.lower()]
    if kind:
        charts = [c for c in charts if c.get("chart_kind") == kind]

    header = [f"Snapshot taken {utc(snapshot.get('generated_at_ms', 0))} ({age_s:.0f} s ago)."]
    if age_s > STALE_AFTER_S:
        header.append(
            "WARNING: the snapshot is stale. flowdepth is closed, frozen or reconnecting; "
            "do not treat these numbers as the current market."
        )
    if not charts:
        header.append("No chart matches (charts may still be loading).")
    header.extend(coverage_warnings(charts))
    return "\n".join(header) + "\n" + json.dumps(charts, ensure_ascii=False), False


def handle(request):
    method = request.get("method")
    params = request.get("params") or {}

    if method == "initialize":
        requested = params.get("protocolVersion")
        version = requested if requested in SUPPORTED_VERSIONS else SUPPORTED_VERSIONS[0]
        return {
            "protocolVersion": version,
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "flowdepth", "version": "0.1.0"},
            "instructions": (
                "Read the live orderflow state of flowdepth with get_market_reading. "
                "Check the snapshot age and coverage before drawing conclusions."
            ),
        }
    if method == "ping":
        return {}
    if method == "tools/list":
        return {"tools": [READING_TOOL]}
    if method == "tools/call":
        if params.get("name") != READING_TOOL["name"]:
            raise LookupError(f"Unknown tool: {params.get('name')}")
        text, is_error = market_reading(params.get("arguments") or {})
        return {"content": [{"type": "text", "text": text}], "isError": is_error}
    raise NotImplementedError(method)


def reply(message):
    # Binary stdout: no "\r\n" translation and always UTF-8 on Windows.
    sys.stdout.buffer.write((json.dumps(message, ensure_ascii=False) + "\n").encode("utf-8"))
    sys.stdout.buffer.flush()


def main():
    for raw in sys.stdin.buffer:
        line = raw.decode("utf-8", errors="replace").strip()
        if not line:
            continue
        try:
            request = json.loads(line)
        except ValueError:
            reply({"jsonrpc": "2.0", "id": None, "error": {"code": -32700, "message": "Parse error"}})
            continue
        if "id" not in request:
            continue  # notification, e.g. notifications/initialized
        try:
            result = handle(request)
            reply({"jsonrpc": "2.0", "id": request["id"], "result": result})
        except NotImplementedError as error:
            reply({"jsonrpc": "2.0", "id": request["id"],
                   "error": {"code": -32601, "message": f"Method not found: {error}"}})
        except LookupError as error:
            reply({"jsonrpc": "2.0", "id": request["id"],
                   "error": {"code": -32602, "message": str(error)}})
        except Exception as error:  # keep the server alive
            print(f"flowdepth_mcp: {error!r}", file=sys.stderr)
            reply({"jsonrpc": "2.0", "id": request["id"],
                   "error": {"code": -32603, "message": str(error)}})


if __name__ == "__main__":
    main()
