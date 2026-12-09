"""Add Vincent's orderflow layouts to flowdepth's saved-state.json.

Keeps existing layouts, backs the file up first, and replaces layouts with the
same names on re-run. Run only while the app is closed.
"""
import copy
import json
import shutil
import sys
from datetime import datetime
from pathlib import Path

STATE = Path(sys.argv[1] if len(sys.argv) > 1 else r"D:\orderflow\test-data\saved-state.json")
TICKER = "BinanceLinear:BTCUSDT"

state = json.loads(STATE.read_text(encoding="utf-8"))
backup = STATE.with_name(f"saved-state.before-layouts-{datetime.now():%Y%m%d-%H%M%S}.json")
shutil.copy2(STATE, backup)

# Reuse the full visual config the app already wrote, so every field is valid.
base_visual = None
for layout in state["layout_manager"]["layouts"]:
    for pane, _ in layout["dashboard"].get("popout", []):
        kline = pane.get("KlineChart", {})
        visual = (kline.get("settings") or {}).get("visual_config")
        if visual and "Kline" in visual:
            base_visual = visual["Kline"]
if base_visual is None:
    sys.exit("No Kline visual config found to copy; open a candlestick chart once first.")


def candles(timeframe, indicators, splits, tweak=None):
    visual = copy.deepcopy(base_visual)
    if tweak:
        tweak(visual)
    return {
        "KlineChart": {
            "layout": {"splits": splits, "autoscale": None},
            "kind": "Candles",
            "drawings": [],
            "stream_type": [
                {"Kline": {"ticker": TICKER, "timeframe": timeframe}},
                {"Trades": {"ticker": TICKER}},
            ],
            "settings": {
                "tick_multiply": None,
                "visual_config": {"Kline": visual},
                "selected_basis": {"Time": timeframe},
            },
            "indicators": indicators,
            "link_group": None,
        }
    }


US_CASH = {
    "enabled": True,
    "start_minute": 9 * 60 + 30,
    "end_minute": 16 * 60,
    "timezone": "NewYork",
}


def context_profile(v):
    """Daily US cash-session profile with yesterday's levels projected."""
    v["session_volume_profile"].update(
        enabled=True,
        interval="Daily",
        placement="Left",
        # Daily cash-session profile: volume only. Delta | Volume is for the
        # anchored Fixed Range VP drawn by hand.
        mode="Volume",
        # BTC tick = 0.1: 200 ticks = 20 $ rows, thick enough to read on 15m.
        row_size_ticks=200,
        width_percent=60.0,
        custom_hours=US_CASH,
        show_bars=True,
        extend_levels=True,
    )
    v["vwap"]["anchor"] = "Daily"
    v["vwap"]["show_bands"] = True
    v["vwap"]["show_second_band"] = True
    # Per-candle delta histogram inside the CVD panel.
    v["cvd"]["show_change_bars"] = True


def execution(v):
    """Prior-session levels only, plus trade-count bubbles, for 1m entries."""
    v["session_volume_profile"].update(
        enabled=True,
        interval="Daily",
        mode="Volume",
        row_size_ticks=50,
        custom_hours=US_CASH,
        show_bars=False,
        extend_levels=True,
    )
    v["vwap"]["anchor"] = "Daily"
    v["cvd"]["show_change_bars"] = True
    v["volume_bubbles"].update(
        enabled=True,
        preset="Custom",
        # Trade count only in the biggest bubbles (top 10% by volume).
        label_mode="ExtremeOnly",
        label_percentile=90.0,
        label_content="TradeCount",
        max_labels_in_view=40,
        # Labels are only drawn in bubbles of at least 9 px radius.
        min_radius_px=9.0,
        max_radius_px=18.0,
    )


def split(axis, a, b, ratio=0.5):
    return {"Split": {"axis": axis, "ratio": ratio, "a": a, "b": b}}


CONTEXT = ["Volume", "SessionVolumeProfile", "Vwap"]
EXECUTION = ["Volume", "CumulativeDelta", "SessionVolumeProfile", "Vwap", "VolumeBubbles"]
MACRO = ["Volume", "CumulativeDelta", "SessionVolumeProfile", "Vwap"]


def template_execution(v):
    """1m execution: important bubbles only, each showing its trade count."""
    execution(v)
    v["volume_bubbles"].update(
        # Automatic threshold that follows the instrument: top 0.5 % of trade
        # clusters over the last 30 min (on BTC, 10 BTC fixed gave ~1.2
        # bubbles/min, about the same rate). The bubble editor shows the
        # current value and can freeze it as a fixed threshold.
        threshold_mode="AdaptivePercentile",
        # 99.5 gave ~1 bubble/min: unreadable (Vincent, 2026-12-09). Top
        # 0.15 % keeps only the real outliers.
        display_percentile=99.85,
        adaptive_window_minutes=30,
        min_qty=10.0,
        max_bubbles_per_bar=2,
        max_bubbles_in_view=500,
        # Radius follows volume over a wide range; only the very biggest
        # bubbles (top 0.05 % of clusters, and >= 9 px) carry a trade count.
        label_mode="ExtremeOnly",
        label_percentile=99.95,
        min_radius_px=6.0,
        max_radius_px=26.0,
        max_labels_in_view=40,
        min_center_distance_px=22.0,
        fill_intensity=0.55,
    )


def heatmap(timeframe="M1", tick_multiply=5):
    """Bookmap-style order book heatmap with trade bubbles."""
    return {
        "ShaderHeatmap": {
            "studies": [{"VolumeProfile": "VisibleRange"}],
            "stream_type": [
                {"Depth": {"ticker": TICKER, "depth_aggr": "Client", "push_freq": "ServerDefault"}},
                {"Trades": {"ticker": TICKER}},
            ],
            "settings": {
                "tick_multiply": tick_multiply,
                "visual_config": None,
                "selected_basis": {"Time": timeframe},
            },
            "indicators": ["Volume"],
            "link_group": None,
        }
    }


def footprint(timeframe="M5", tick_multiply=50):
    """Orderflow footprint: bid x ask numbers over the bar's delta (left) and
    volume (right) profiles, imbalances and absorption marked, CVD below.
    BTC tick 0.1 x 50 = 5 $ rows."""
    visual = copy.deepcopy(base_visual)
    visual["show_footprint_summary"] = True
    return {
        "KlineChart": {
            "layout": {"splits": [0.78, 0.9], "autoscale": None},
            "kind": {
                "Footprint": {
                    "clusters": "Orderflow",
                    "scaling": "VisibleRange",
                    "studies": [
                        {"Imbalance": {"threshold": 200, "color_scale": None, "ignore_zeros": True}}
                    ],
                }
            },
            "drawings": [],
            "stream_type": [
                {"Trades": {"ticker": TICKER}},
                {"Kline": {"ticker": TICKER, "timeframe": timeframe}},
            ],
            "settings": {
                "tick_multiply": tick_multiply,
                "visual_config": {"Kline": visual},
                "selected_basis": {"Time": timeframe},
            },
            "indicators": ["Volume", "CumulativeDelta"],
            "link_group": None,
        }
    }


# Vincent's 2x2 monitor grid (Windows adds an 8 px invisible border).
# Top-right: main window (Macro 15m). Top-left: Execution 1m.
# Bottom-left: Orderflow footprint 5m. Bottom-right (primary): TopstepX.
def window(x, y):
    return {"width": 1920.0, "height": 1009.0, "pos_x": x - 8.0, "pos_y": y - 8.0}


SCREEN_TOP_RIGHT = window(0, -1123)
SCREEN_TOP_LEFT = window(-1920, -1075)
SCREEN_BOTTOM_LEFT = window(-1920, 5)

TEMPLATE = "* Template Orderflow (4 ecrans)"

new_layouts = [
    {
        # Anchored delta|volume profiles: Fixed Range VP tool on the macro
        # chart, mode "Delta | Volume", "Anchored" ticked.
        "name": TEMPLATE,
        "dashboard": {
            "pane": candles("M15", MACRO, [0.65, 0.82], context_profile),
            "popout": [
                # Same 5m as the footprint, so each bubble candle maps onto one
                # footprint candle (Vincent, 2026-12-09). 1m later for execution.
                [candles("M5", EXECUTION, [0.65, 0.82], template_execution), SCREEN_TOP_LEFT],
                [footprint(), SCREEN_BOTTOM_LEFT],
            ],
        },
    },
    {
        "name": "1. Contexte - Session US 30m",
        "dashboard": {"pane": candles("M30", CONTEXT, [0.8], context_profile), "popout": []},
    },
    {
        "name": "2. Execution 1m",
        "dashboard": {
            "pane": candles("M1", EXECUTION, [0.7, 0.85], execution),
            "popout": [],
        },
    },
    {
        "name": "3. Contexte + Execution",
        "dashboard": {
            "pane": split(
                "Vertical",
                candles("M30", CONTEXT, [0.8], context_profile),
                candles("M1", EXECUTION, [0.7, 0.85], execution),
                ratio=0.4,
            ),
            "popout": [],
        },
    },
    {
        # Anchored delta|volume profiles are drawn on this chart with the
        # Fixed Range VP tool (mode "Delta | Volume", "Anchored" ticked).
        "name": "4. Macro 15m",
        "dashboard": {"pane": candles("M15", CONTEXT, [0.8], context_profile), "popout": []},
    },
    {
        "name": "Profil ancre + CVD",
        "dashboard": {
            "pane": candles("M5", ["Volume", "CumulativeDelta", "Vwap"], [0.7, 0.85]),
            "popout": [],
        },
    },
]

# Layouts from earlier versions of this script, replaced by the ones above.
RETIRED = {"Session US 30m", "Bulles 1m | 5m"}

TRADE_COUNT_BUBBLES = dict(
    label_mode="ExtremeOnly",
    label_percentile=90.0,
    label_content="TradeCount",
    max_labels_in_view=40,
    min_radius_px=9.0,
    max_radius_px=18.0,
)


def kline_panes(pane):
    """Every KlineChart pane inside a (possibly split) pane tree."""
    if "Split" in pane:
        yield from kline_panes(pane["Split"]["a"])
        yield from kline_panes(pane["Split"]["b"])
    elif "KlineChart" in pane:
        yield pane["KlineChart"]


# Show the trade count in every bubble of the user's existing charts too.
for layout in state["layout_manager"]["layouts"]:
    dashboard = layout["dashboard"]
    panes = [dashboard["pane"]] + [pane for pane, _ in dashboard.get("popout", [])]
    for pane in panes:
        for chart in kline_panes(pane):
            visual = (chart.get("settings") or {}).get("visual_config") or {}
            bubbles = visual.get("Kline", {}).get("volume_bubbles")
            if bubbles is not None:
                bubbles.update(TRADE_COUNT_BUBBLES, preset="Custom")

def chart_timeframe(chart):
    return chart["settings"]["selected_basis"].get("Time")


# Keep hand-drawn tools (anchored profiles, lines) of charts that survive a
# re-run: matched by layout name and timeframe.
for new in new_layouts:
    old = next((l for l in state["layout_manager"]["layouts"] if l["name"] == new["name"]), None)
    if old is None:
        continue
    old_panes = [old["dashboard"]["pane"]] + [p for p, _ in old["dashboard"].get("popout", [])]
    drawings = {}
    for pane in old_panes:
        for chart in kline_panes(pane):
            if chart.get("drawings"):
                drawings.setdefault(chart_timeframe(chart), chart["drawings"])
    new_panes = [new["dashboard"]["pane"]] + [p for p, _ in new["dashboard"].get("popout", [])]
    for pane in new_panes:
        for chart in kline_panes(pane):
            chart["drawings"] = drawings.pop(chart_timeframe(chart), chart["drawings"])

names = {layout["name"] for layout in new_layouts} | RETIRED
layouts = [l for l in state["layout_manager"]["layouts"] if l["name"] not in names]
state["layout_manager"]["layouts"] = layouts + new_layouts
state["layout_manager"]["active_layout"] = TEMPLATE
state["main_window"] = SCREEN_TOP_RIGHT


def rgb(r, g, b):
    return {"r": r / 255, "g": g / 255, "b": b / 255, "a": 1.0}


# The default Flowsurface theme on a pure black background.
BLACK_THEME = {
    "name": "custom",
    "palette": {
        "background": rgb(0, 0, 0),
        "text": rgb(197, 201, 197),
        "primary": rgb(200, 200, 200),
        "success": rgb(81, 205, 160),
        "danger": rgb(192, 80, 77),
        "warning": rgb(238, 216, 139),
    },
}
state["selected_theme"] = BLACK_THEME
state["custom_theme"] = BLACK_THEME

STATE.write_text(json.dumps(state, ensure_ascii=False), encoding="utf-8")
print(f"Backup: {backup}")
print("Layouts:", [l["name"] for l in state["layout_manager"]["layouts"]])
