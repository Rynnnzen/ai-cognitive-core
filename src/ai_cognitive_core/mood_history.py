"""Append-only daily mood history log (v0.7.2).

Each conversation turn appends one compact JSON line to
``mood_history.jsonl`` inside the state directory: timestamp, PAD
vector, the five neurochemicals, emotional nuance, energy, a compact
user-state estimate, and the main trigger label for the turn. Helpers
read the history back and summarise day-to-day trends.

Logging is best-effort: a failed append never breaks a turn.
"""

from __future__ import annotations

import json
from collections import defaultdict
from datetime import datetime, timezone
from pathlib import Path
from typing import Any, Dict, List, Optional

MOOD_HISTORY_FILENAME = "mood_history.jsonl"
_NEURO_KEYS = ("cortisol", "oxytocin", "dopamine", "serotonin", "noradrenaline")


def mood_history_path(state_dir: Path) -> Path:
    return Path(state_dir) / MOOD_HISTORY_FILENAME


def build_mood_entry(
    state: Any,
    emotional_nuance: str = "Calm",
    trigger: str = "",
    timestamp_utc: Optional[str] = None,
) -> Dict[str, Any]:
    """Build one compact mood-history entry from a HeartState-like object."""
    neuro = state.neuro
    pad = state.pad_current
    user_state = getattr(state, "user_state", None)
    return {
        "timestamp_utc": timestamp_utc or datetime.now(timezone.utc).isoformat(),
        "total_turns": int(getattr(state, "total_turns", 0)),
        "pad": {"P": pad.P, "A": pad.A, "D": pad.D},
        "neuro": {key: getattr(neuro, key) for key in _NEURO_KEYS},
        "energy": neuro.energy,
        "emotional_nuance": emotional_nuance,
        "mood_octant": pad.octant_label(),
        "user_state": {
            "energy": getattr(user_state, "energy", None),
            "stress": getattr(user_state, "stress", None),
            "fatigue": getattr(user_state, "fatigue", None),
            "sadness": getattr(user_state, "sadness", None),
            "focus_mode": getattr(user_state, "focus_mode", None),
            "mood_trend": getattr(user_state, "mood_trend", None),
        },
        "trigger": trigger,
    }


def append_mood_entry(state_dir: Path, entry: Dict[str, Any]) -> bool:
    """Append one entry as a JSON line. Returns False on any failure."""
    try:
        path = mood_history_path(state_dir)
        path.parent.mkdir(parents=True, exist_ok=True)
        with path.open("a", encoding="utf-8") as handle:
            handle.write(json.dumps(entry, ensure_ascii=False) + "\n")
        return True
    except Exception:
        return False


def replace_last_mood_entry(state_dir: Path, entry: Dict[str, Any]) -> bool:
    """Atomically replace the last history line (v0.7.3 appraisal refine).

    Used when a turn's appraisal is refined after the entry was logged,
    so one turn never produces two history rows. Falls back to append
    when the log is missing or empty. Best-effort: False on failure.
    """
    try:
        import os as _os

        path = mood_history_path(state_dir)
        lines = []
        if path.exists():
            lines = [ln for ln in path.read_text(encoding="utf-8").splitlines() if ln.strip()]
        new_line = json.dumps(entry, ensure_ascii=False)
        if lines:
            lines[-1] = new_line
        else:
            lines = [new_line]
        path.parent.mkdir(parents=True, exist_ok=True)
        tmp = path.with_name(path.name + ".tmp")
        tmp.write_text("\n".join(lines) + "\n", encoding="utf-8")
        _os.replace(str(tmp), str(path))
        return True
    except Exception:
        return False


def read_mood_history(state_dir: Path, limit: Optional[int] = None) -> List[Dict[str, Any]]:
    """Read mood-history entries, oldest first. Corrupt lines are skipped."""
    path = mood_history_path(state_dir)
    if not path.exists():
        return []
    entries: List[Dict[str, Any]] = []
    try:
        for line in path.read_text(encoding="utf-8").splitlines():
            line = line.strip()
            if not line:
                continue
            try:
                parsed = json.loads(line)
            except ValueError:
                continue
            if isinstance(parsed, dict):
                entries.append(parsed)
    except OSError:
        return []
    if limit is not None and limit >= 0:
        entries = entries[-limit:] if limit else []
    return entries


def _mean(values: List[float]) -> Optional[float]:
    return round(sum(values) / len(values), 4) if values else None


def daily_mood_summary(state_dir: Path, days: int = 7) -> Dict[str, Any]:
    """Summarise mood trend per UTC day for the most recent ``days`` days
    present in the log: entry count, mean PAD/energy, dominant nuance,
    and the pleasure change versus the previous recorded day."""
    entries = read_mood_history(state_dir)
    by_day: Dict[str, List[Dict[str, Any]]] = defaultdict(list)
    for entry in entries:
        stamp = str(entry.get("timestamp_utc", ""))
        day = stamp[:10]
        if len(day) == 10:
            by_day[day].append(entry)

    summaries = []
    prev_mean_p: Optional[float] = None
    for day in sorted(by_day)[-max(1, days):]:
        rows = by_day[day]
        nuances: Dict[str, int] = defaultdict(int)
        for row in rows:
            nuances[str(row.get("emotional_nuance", "Calm"))] += 1
        mean_p = _mean([float(r["pad"]["P"]) for r in rows if isinstance(r.get("pad"), dict)])
        summaries.append(
            {
                "date": day,
                "entries": len(rows),
                "mean_pad": {
                    axis: _mean(
                        [float(r["pad"][axis]) for r in rows if isinstance(r.get("pad"), dict)]
                    )
                    for axis in ("P", "A", "D")
                },
                "mean_energy": _mean(
                    [float(r["energy"]) for r in rows if isinstance(r.get("energy"), (int, float))]
                ),
                "dominant_nuance": max(nuances, key=nuances.get) if nuances else None,
                "pleasure_delta_vs_prev_day": (
                    round(mean_p - prev_mean_p, 4)
                    if mean_p is not None and prev_mean_p is not None
                    else None
                ),
            }
        )
        if mean_p is not None:
            prev_mean_p = mean_p
    return {"days": summaries, "total_entries": len(entries)}
