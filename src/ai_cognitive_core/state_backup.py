"""State snapshot backup and cold-start restore helpers (v0.7.2).

The backup target is a plain directory. It can be a local folder, a
mounted/synced cloud-drive folder, or a mock directory in tests. Remote
sync itself stays with the existing drive bridge; this module only
creates and restores consistent snapshots of the local state files.

Configuration is environment-driven and optional:
- ``COGNITIVE_BACKUP_ENABLED``: "1"/"true"/"yes"/"on" enables periodic
  snapshots (default: enabled only when a backup directory is set).
- ``COGNITIVE_BACKUP_DIR``: snapshot directory. When unset, snapshots go
  to ``<state_dir>/backups`` if explicitly enabled.
- ``COGNITIVE_BACKUP_INTERVAL_TURNS``: turns between snapshots (default 20).
- ``COGNITIVE_STATE_DIR``: state directory override used by helpers that
  are not given an explicit path.

Everything here is best-effort: backup/restore failures are reported in
the returned dict and never raise into the main conversation path, so
the module stays safe offline and in test environments.
"""

from __future__ import annotations

import json
import os
import shutil
import sqlite3
import threading
from datetime import datetime, timezone
from pathlib import Path
from typing import Any, Dict, Optional

STATE_FILES = ("heart_state.json", "cognitive_memory.db", "mood_history.jsonl")
_LATEST_MANIFEST = "latest.json"


def _env_bool(name: str) -> Optional[bool]:
    raw = os.environ.get(name)
    if raw is None:
        return None
    return raw.strip().lower() in ("1", "true", "yes", "on")


def backup_enabled() -> bool:
    """Periodic backup is on when explicitly enabled, or when a backup
    directory is configured (setting a target implies intent)."""
    explicit = _env_bool("COGNITIVE_BACKUP_ENABLED")
    if explicit is not None:
        return explicit
    return bool(os.environ.get("COGNITIVE_BACKUP_DIR"))


def backup_interval_turns() -> int:
    try:
        return max(1, int(os.environ.get("COGNITIVE_BACKUP_INTERVAL_TURNS", "20")))
    except ValueError:
        return 20


def default_state_dir() -> Path:
    raw = os.environ.get("COGNITIVE_STATE_DIR")
    if raw:
        return Path(raw).expanduser()
    return Path.home() / ".ai_cognitive_state"


def backup_dir_for(state_dir: Path) -> Path:
    raw = os.environ.get("COGNITIVE_BACKUP_DIR")
    if raw:
        return Path(raw).expanduser()
    return Path(state_dir) / "backups"


def _copy_db_consistent(src: Path, dst: Path) -> None:
    """Copy a SQLite database through the backup API when possible so a
    snapshot never captures a torn write; fall back to a file copy."""
    try:
        src_conn = sqlite3.connect(f"file:{src}?mode=ro", uri=True)
        try:
            dst_conn = sqlite3.connect(str(dst))
            try:
                src_conn.backup(dst_conn)
            finally:
                dst_conn.close()
        finally:
            src_conn.close()
    except Exception:
        shutil.copy2(str(src), str(dst))


def snapshot_state(
    state_dir: Path,
    backup_dir: Optional[Path] = None,
) -> Dict[str, Any]:
    """Copy the state files into a timestamped snapshot directory and
    update the ``latest.json`` pointer. Returns a result dict."""
    state_dir = Path(state_dir)
    target_root = Path(backup_dir) if backup_dir else backup_dir_for(state_dir)
    stamp = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%S%f")
    snapshot_dir = target_root / f"snapshot-{stamp}"
    copied = []
    try:
        snapshot_dir.mkdir(parents=True, exist_ok=True)
        for name in STATE_FILES:
            src = state_dir / name
            if not src.exists() or src.stat().st_size == 0:
                continue
            dst = snapshot_dir / name
            if name.endswith(".db"):
                _copy_db_consistent(src, dst)
            else:
                shutil.copy2(str(src), str(dst))
            copied.append(name)
        manifest = {
            "snapshot": snapshot_dir.name,
            "created_utc": datetime.now(timezone.utc).isoformat(),
            "files": copied,
        }
        tmp = target_root / f"{_LATEST_MANIFEST}.tmp"
        tmp.write_text(json.dumps(manifest, indent=2), encoding="utf-8")
        os.replace(str(tmp), str(target_root / _LATEST_MANIFEST))
        return {"ok": True, "snapshot_dir": str(snapshot_dir), "files": copied}
    except Exception as exc:  # best-effort: never break the caller
        return {"ok": False, "error": str(exc), "files": copied}


def _latest_snapshot_dir(backup_dir: Path) -> Optional[Path]:
    manifest_path = backup_dir / _LATEST_MANIFEST
    if manifest_path.exists():
        try:
            manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
            candidate = backup_dir / str(manifest.get("snapshot", ""))
            if candidate.is_dir():
                return candidate
        except Exception:
            pass
    if backup_dir.is_dir():
        snapshots = sorted(
            (p for p in backup_dir.iterdir() if p.is_dir() and p.name.startswith("snapshot-")),
            key=lambda p: p.name,
        )
        if snapshots:
            return snapshots[-1]
    return None


def restore_latest_snapshot(
    state_dir: Path,
    backup_dir: Optional[Path] = None,
    *,
    only_if_missing: bool = True,
) -> Dict[str, Any]:
    """Restore the newest snapshot into ``state_dir``.

    With ``only_if_missing`` (the cold-start default) this is a no-op
    when a non-empty ``heart_state.json`` already exists locally.
    """
    state_dir = Path(state_dir)
    heart = state_dir / "heart_state.json"
    if only_if_missing and heart.exists() and heart.stat().st_size > 0:
        return {"ok": False, "restored": [], "reason": "local_state_present"}
    target_root = Path(backup_dir) if backup_dir else backup_dir_for(state_dir)
    snapshot_dir = _latest_snapshot_dir(target_root)
    if snapshot_dir is None:
        return {"ok": False, "restored": [], "reason": "no_snapshot"}
    restored = []
    try:
        state_dir.mkdir(parents=True, exist_ok=True)
        for name in STATE_FILES:
            src = snapshot_dir / name
            if not src.exists() or src.stat().st_size == 0:
                continue
            dst = state_dir / name
            if only_if_missing and dst.exists() and dst.stat().st_size > 0:
                continue
            tmp = state_dir / f"{name}.restore.tmp"
            shutil.copy2(str(src), str(tmp))
            os.replace(str(tmp), str(dst))
            restored.append(name)
        return {"ok": bool(restored), "restored": restored, "snapshot_dir": str(snapshot_dir)}
    except Exception as exc:
        return {"ok": False, "restored": restored, "error": str(exc)}


def maybe_backup_async(state_dir: Path) -> Optional[threading.Thread]:
    """Kick off a snapshot in a daemon thread so the main response is
    never blocked. Returns the thread, or None when backup is disabled."""
    if not backup_enabled():
        return None
    thread = threading.Thread(
        target=snapshot_state, args=(Path(state_dir),), daemon=True
    )
    thread.start()
    return thread
