import inspect
import json
import sys
from datetime import datetime, timezone
from typing import Optional
from ai_cognitive_core import __version__, config
from ai_cognitive_core.drive_bridge import DriveSyncBridge
from ai_cognitive_core.heart.engine import HeartEngine
from ai_cognitive_core.heart.layers.l1_neurochemical import current_local_hour, get_circadian_phase
from ai_cognitive_core.heart.layers.l3_mood_space import (
    classify_emotional_nuance,
    compute_pad_intensity,
    compute_pad_trajectory,
    detect_coactivation,
)
from ai_cognitive_core.heart import phrase_bank
from ai_cognitive_core.memory.manager import MemoryManager
from ai_cognitive_core.memory.consolidation import run_sleep_consolidation
from ai_cognitive_core.memory import migration
from ai_cognitive_core.conscious.cycle import CognitiveCycleRunner
from ai_cognitive_core.schemas import StimulusAppraisal
from ai_cognitive_core import mood_history as mood_history_mod
from ai_cognitive_core import state_backup

try:
    from mcp.server.fastmcp import FastMCP
    mcp = FastMCP("ai_cognitive_core")
except ImportError:
    class _FallbackMCP:
        """Minimal JSON-RPC MCP server used when fastmcp is unavailable.

        v0.7.3: generates inputSchema from inspect.signature + type
        hints, ignores JSON-RPC notifications (no id), returns tool
        errors with isError, and serves read-only resources.
        """

        _JSON_TYPES = {
            str: "string", int: "integer", float: "number",
            bool: "boolean", dict: "object", list: "array",
        }

        def __init__(self, name: str):
            self.name = name
            self.tools = {}
            self.resources = {}

        def tool(self):
            def decorator(fn):
                self.tools[fn.__name__] = fn
                return fn
            return decorator

        def resource(self, uri, **_kwargs):
            def decorator(fn):
                self.resources[uri] = fn
                return fn
            return decorator

        @classmethod
        def _input_schema(cls, fn) -> dict:
            hints = {}
            try:
                hints = inspect.get_annotations(fn, eval_str=False)
            except Exception:
                hints = getattr(fn, "__annotations__", {}) or {}
            properties, required = {}, []
            for pname, param in inspect.signature(fn).parameters.items():
                if param.kind in (param.VAR_POSITIONAL, param.VAR_KEYWORD):
                    continue
                ann = hints.get(pname, param.annotation)
                json_type = "string"
                # Unwrap Optional[X] / X | None to the inner type.
                args = [a for a in getattr(ann, "__args__", ()) if a is not type(None)]
                inner = args[0] if args else ann
                if inner in cls._JSON_TYPES:
                    json_type = cls._JSON_TYPES[inner]
                elif isinstance(inner, str):
                    lowered = inner.lower()
                    for py_name, jt in (("int", "integer"), ("float", "number"),
                                        ("bool", "boolean"), ("dict", "object"),
                                        ("list", "array")):
                        if py_name in lowered:
                            json_type = jt
                            break
                prop = {"type": json_type}
                if param.default is not inspect.Parameter.empty:
                    if isinstance(param.default, (str, int, float, bool)) or param.default is None:
                        prop["default"] = param.default
                else:
                    required.append(pname)
                properties[pname] = prop
            schema = {"type": "object", "properties": properties}
            if required:
                schema["required"] = required
            return schema

        def _send(self, payload: dict) -> None:
            sys.stdout.write(json.dumps(payload) + "\n")
            sys.stdout.flush()

        def run(self):
            for line in sys.stdin:
                line = line.strip()
                if not line:
                    continue
                req_id = None
                try:
                    req = json.loads(line)
                    method = req.get("method")
                    req_id = req.get("id")
                    # v0.7.3: JSON-RPC notifications carry no id and must
                    # never receive a response (not even an error).
                    if req_id is None:
                        continue
                    if method == "initialize":
                        self._send({
                            "jsonrpc": "2.0", "id": req_id,
                            "result": {
                                "protocolVersion": "2024-11-05",
                                "capabilities": {"tools": {}, "resources": {}},
                                "serverInfo": {"name": self.name, "version": __version__},
                            },
                        })
                    elif method == "tools/list":
                        self._send({
                            "jsonrpc": "2.0", "id": req_id,
                            "result": {"tools": [
                                {
                                    "name": k,
                                    "description": (v.__doc__ or "").strip(),
                                    "inputSchema": self._input_schema(v),
                                }
                                for k, v in self.tools.items()
                            ]},
                        })
                    elif method == "tools/call":
                        params = req.get("params", {})
                        tname = params.get("name")
                        targs = params.get("arguments", {}) or {}
                        if tname not in self.tools:
                            self._send({
                                "jsonrpc": "2.0", "id": req_id,
                                "error": {"code": -32601, "message": f"Unknown tool: {tname}"},
                            })
                            continue
                        try:
                            out = self.tools[tname](**targs)
                            self._send({
                                "jsonrpc": "2.0", "id": req_id,
                                "result": {
                                    "content": [{"type": "text", "text": str(out)}],
                                    "isError": False,
                                },
                            })
                        except Exception as exc:
                            self._send({
                                "jsonrpc": "2.0", "id": req_id,
                                "result": {
                                    "content": [{"type": "text", "text": f"Error: {exc}"}],
                                    "isError": True,
                                },
                            })
                    elif method == "resources/list":
                        self._send({
                            "jsonrpc": "2.0", "id": req_id,
                            "result": {"resources": [
                                {
                                    "uri": uri,
                                    "name": fn.__name__,
                                    "description": (fn.__doc__ or "").strip(),
                                    "mimeType": "application/json",
                                }
                                for uri, fn in self.resources.items()
                            ]},
                        })
                    elif method == "resources/read":
                        uri = (req.get("params", {}) or {}).get("uri", "")
                        if uri not in self.resources:
                            self._send({
                                "jsonrpc": "2.0", "id": req_id,
                                "error": {"code": -32602, "message": f"Unknown resource: {uri}"},
                            })
                            continue
                        try:
                            text = str(self.resources[uri]())
                            self._send({
                                "jsonrpc": "2.0", "id": req_id,
                                "result": {"contents": [{
                                    "uri": uri,
                                    "mimeType": "application/json",
                                    "text": text,
                                }]},
                            })
                        except Exception as exc:
                            self._send({
                                "jsonrpc": "2.0", "id": req_id,
                                "error": {"code": -32603, "message": str(exc)},
                            })
                    else:
                        self._send({
                            "jsonrpc": "2.0", "id": req_id,
                            "error": {"code": -32601, "message": f"Unknown method: {method}"},
                        })
                except Exception as exc:
                    sys.stderr.write(f"[MCP Fallback Error] {exc}\n")
                    if req_id is not None:
                        try:
                            self._send({
                                "jsonrpc": "2.0", "id": req_id,
                                "error": {"code": -32603, "message": str(exc)},
                            })
                        except Exception:
                            pass

    mcp = _FallbackMCP("ai_cognitive_core")

bridge = DriveSyncBridge()
# v0.7.3 cold-start: on a fresh machine/VM (local state missing or
# empty) pull/restore remote state BEFORE HeartEngine creates an empty
# default state, so the restored state is what gets loaded.
try:
    if not bridge.heart_path.exists() or bridge.heart_path.stat().st_size == 0:
        bridge.pull_if_newer(force=True)
except Exception:
    pass
heart = HeartEngine(bridge.heart_path)
memory = MemoryManager(bridge.db_path)
runner = CognitiveCycleRunner(heart, memory)


def _reload_after_restore() -> None:
    """Reload heart + memory RAM caches after files were replaced."""
    heart.reload_state()
    memory.reload_from_disk()


@mcp.tool()
def cognitive_perceive_and_think(user_input: str, turn_id: str = "") -> str:
    """
    Jalankan Fase 1 Siklus Kognitif Tertutup (Smart Pull Drive -> Time-Based Energy Recharge ->
    Texting Micro-Cues Appraisal -> Conscious GWT -> Bubble Chat Style Directive).
    Panggil tool ini SEBELUM menyusun jawaban ke pengguna, dan patuhi `bubble_style`!

    v0.4.0: turn_id opsional mengaitkan perceive<->commit; retry perceive dengan
    turn_id yang sama tidak menguras energi dua kali. Hasil dapat memuat
    curiosity_prompt, proactive_intent, dream_idea, photo_reference (maks 1
    masing-masing) dan diagnostics.
    """
    local_elapsed = heart.compute_local_elapsed_seconds()
    restored, drive_delta = bridge.pull_if_newer()
    if restored:
        # v0.7.3: reload heart AND memory caches, not just heart.
        _reload_after_restore()
    delta_sec = max(local_elapsed, drive_delta)

    recharged_energy = 0.0
    if delta_sec > 0:
        recharged_energy = heart.apply_elapsed_time(delta_sec)
        # v0.4.0: telemetri isi ulang (tanpa konten percakapan).
        if recharged_energy != 0.0:
            memory.record_energy_telemetry(
                turn_id=turn_id or None,
                recharge=recharged_energy,
                energy_after=heart.state.neuro.energy,
                noradrenaline=heart.state.neuro.noradrenaline,
                cortisol=heart.state.neuro.cortisol,
            )

    result = runner.perceive_and_think(user_input, elapsed_seconds=delta_sec, turn_id=turn_id or None)
    result["sync_info"] = {
        "restored_from_gdrive": restored,
        "elapsed_seconds_since_last_turn": round(delta_sec, 1),
        "time_based_energy_recharged": recharged_energy,
        "current_energy": heart.state.neuro.energy,
        "device_id": bridge.device_id,
    }
    return json.dumps(result, ensure_ascii=False, indent=2)


@mcp.tool()
def cognitive_commit_turn(
    user_input: str,
    agent_response: str,
    inner_monologue: str = "",
    novelty: Optional[float] = None,
    goal_conduciveness: Optional[float] = None,
    coping_potential: Optional[float] = None,
    norm_compatibility: Optional[float] = None,
    # --- v0.4.0: semua parameter baru opsional (kompatibel ke belakang) ---
    turn_id: str = "",
    propose_question: Optional[dict] = None,
    create_reminder: Optional[dict] = None,
    photo_moment: Optional[dict] = None,
    curiosity_asked_id: str = "",
    dismiss_curiosity_id: str = "",
    dismiss_dream_id: str = "",
    reminder_id: str = "",
    reminder_action: str = "",
    snooze_until: str = "",
    photo_moment_id: str = "",
    photo_moment_action: str = "",
    photo_moment_correction: Optional[dict] = None,
    # --- v0.4.1/v0.5.0: parameter opsional (100% kompatibel ke belakang) ---
    learn_habit: Optional[dict] = None,
    habit_feedback: Optional[dict] = None,
    worker_task: Optional[dict] = None,
    add_inside_joke: Optional[dict] = None,
) -> str:
    """
    Jalankan Fase 2 Siklus Kognitif Tertutup (Koreksi Appraisal SEC/OCC tanpa Double Energy Drain ->
    Simpan Episode + Somatic Tag PAD -> Backup Sinkron ke Google Drive).

    v0.4.0: turn_id yang sama dengan perceive mengaitkan giliran; commit duplikat
    ditolak tanpa menulis ulang. Parameter opsional lain menggerakkan fitur baru:
    propose_question {text, topic, priority, context_tags, expires_at},
    create_reminder {text, due_at, trigger_condition, priority, repeat_policy},
    photo_moment {caption, people, place, event_tags, source_ref,
    consent_status, timestamp} — caption eksplisit saja, modul tidak melihat gambar.
    Aksi: curiosity_asked_id, dismiss_curiosity_id, dismiss_dream_id,
    reminder_id + reminder_action (complete|snooze|dismiss) + snooze_until,
    photo_moment_id + photo_moment_action (correct|delete) + photo_moment_correction.
    """
    # v0.4.0: tolak commit duplikat SEBELUM heart.step agar appraisal tidak
    # dikoreksi dua kali untuk giliran yang sama.
    if turn_id:
        marker = memory.get_turn_marker(turn_id)
        if marker and marker["phase"] == "committed":
            return json.dumps(
                {
                    "status": "duplicate_commit",
                    "encoded_episode_id": marker["episode_id"],
                    "current_energy": heart.state.neuro.energy,
                    "mood_octant": heart.state.pad_current.octant_label(),
                    "gdrive_synced": False,
                },
                ensure_ascii=False,
                indent=2,
            )

    has_explicit_appraisal = any(
        v is not None for v in (novelty, goal_conduciveness, coping_potential, norm_compatibility)
    )
    if has_explicit_appraisal:
        appraisal = StimulusAppraisal(
            novelty=max(-1.0, min(1.0, float(0.0 if novelty is None else novelty))),
            goal_conduciveness=max(-1.0, min(1.0, float(0.0 if goal_conduciveness is None else goal_conduciveness))),
            coping_potential=max(0.0, min(1.0, float(0.5 if coping_potential is None else coping_potential))),
            norm_compatibility=max(-1.0, min(1.0, float(0.0 if norm_compatibility is None else norm_compatibility))),
        )
        # v0.7.3: refine the turn perceive already stepped instead of a
        # second full step (no double counters/drives/trust/mood rows).
        directive = heart.refine_last_appraisal(user_input, appraisal)
    else:
        dom, sec = detect_coactivation(heart.state.primary_affects)
        directive = heart.build_directive(dom, sec)
    memory.ingest_sensory_input(agent_response, role="assistant")

    summary = f"User: {user_input[:160]} | AI ({directive.mood_octant}): {agent_response[:160]}"
    if inner_monologue:
        summary += f" [Monologue: {inner_monologue[:100]}]"

    # v0.4.0: episode + penanda giliran + aksi v0.4.0 dalam SATU transaksi.
    actions = {
        "propose_question": propose_question,
        "create_reminder": create_reminder,
        "photo_moment": photo_moment,
        "curiosity_asked_id": curiosity_asked_id,
        "dismiss_curiosity_id": dismiss_curiosity_id,
        "dismiss_dream_id": dismiss_dream_id,
        "reminder_id": reminder_id,
        "reminder_action": reminder_action,
        "snooze_until": snooze_until,
        "photo_moment_id": photo_moment_id,
        "photo_moment_action": photo_moment_action,
        "photo_moment_correction": photo_moment_correction,
    }
    bundle = memory.commit_turn_bundle(
        summary, heart.state.pad_current, turn_id=turn_id or None, actions=actions
    )
    if bundle.get("duplicate"):
        return json.dumps(
            {
                "status": "duplicate_commit",
                "encoded_episode_id": bundle.get("episode_id"),
                "current_energy": heart.state.neuro.energy,
                "mood_octant": directive.mood_octant,
                "gdrive_synced": False,
            },
            ensure_ascii=False,
            indent=2,
        )

    # v0.4.1/v0.5.0: adaptasi L5, worker blackboard, & inside jokes
    v050_outcomes = {}
    if isinstance(learn_habit, dict) and learn_habit.get("trigger_pattern") and learn_habit.get("action_template"):
        v050_outcomes["habit_learned"] = memory.learn_procedural_habit(
            learn_habit.get("trigger_pattern", ""),
            learn_habit.get("action_template", ""),
        )
    if isinstance(habit_feedback, dict) and habit_feedback.get("habit_id"):
        v050_outcomes["habit_reinforced"] = memory.reinforce_procedural_habit(
            habit_feedback["habit_id"],
            delta=int(habit_feedback.get("delta", 1)),
        )
    if isinstance(worker_task, dict) and worker_task.get("worker_name"):
        wt_res = memory.upsert_worker_task(
            worker_name=worker_task.get("worker_name", ""),
            description=worker_task.get("description", ""),
            status=worker_task.get("status", "pending"),
            result_summary=worker_task.get("result_summary", ""),
            task_id=worker_task.get("task_id"),
        )
        v050_outcomes["worker_task"] = wt_res
        if wt_res.get("stored") and wt_res.get("status") in {"done", "failed"}:
            heart.apply_worker_outcome(wt_res["status"])
    if isinstance(add_inside_joke, dict) and add_inside_joke.get("phrase"):
        v050_outcomes["inside_joke"] = memory.add_inside_joke(
            phrase=add_inside_joke.get("phrase", ""),
            meaning=add_inside_joke.get("meaning", ""),
            trigger_keywords=add_inside_joke.get("trigger_keywords"),
        )

    critical_energy = heart.state.neuro.energy <= getattr(config, "DRIVE_CRITICAL_ENERGY_THRESHOLD", 0.10)
    push_db = getattr(config, "DRIVE_PUSH_DB_ON_COMMIT", False) or critical_energy
    # v0.7.3: routine commit push is non-blocking; synchronous only when
    # energy is critical (shutdown risk). Sleep cycle / manual sync
    # stay synchronous.
    synced = bridge.push_state(
        include_memory_db=push_db, async_mode=not critical_energy
    )

    return json.dumps(
        {
            "status": "committed",
            "encoded_episode_id": bundle["episode_id"],
            "updated_pad": heart.state.pad_current.model_dump(),
            "current_energy": heart.state.neuro.energy,
            "mood_octant": directive.mood_octant,
            "bubble_style": directive.bubble_style,
            # v0.6.0: ekspansi PAD ikut dikembalikan di commit_turn.
            "mood_intensity": directive.mood_intensity,
            "emotional_nuance": directive.emotional_nuance,
            "pad_trajectory": directive.pad_trajectory,
            "gdrive_synced": synced,
            "gdrive_db_included": push_db,
            "v040_outcomes": bundle.get("outcomes", {}),
            "v050_outcomes": v050_outcomes,
        },
        ensure_ascii=False,
        indent=2,
    )


@mcp.tool()
def cognitive_sleep_cycle(workspace_dir: str = "") -> str:
    """
    Jalankan Siklus Tidur & Istirahat Berbasis Waktu:
    - Mengaktifkan mode `is_resting = True` + micro-nap awal (+0.08 energy), lalu energi akan
      terus mengisi otomatis sesuai lama waktu tidur nyata (tau=40m menuju 0.92).
    - Konsolidasi memori SQLite (SWR Replay & Ebbinghaus Pruning).
    - Backup incremental file .md workspace ke `ai_cognitive_system/workspace_md`.
    """
    # Hitung dulu jika sudah ada jeda waktu sebelum tidur dipanggil
    elapsed = heart.compute_local_elapsed_seconds()
    if elapsed > 0:
        heart.apply_elapsed_time(elapsed)

    sleep_state = heart.enter_sleep_mode()
    stats = run_sleep_consolidation(str(bridge.db_path))
    md_sync = bridge.sync_workspace_markdown(
        workspace_dir=workspace_dir or None,
        promoted_summaries=stats.get("promoted_summaries", []),
    )
    synced = bridge.push_state(include_memory_db=True, async_mode=False)

    stats["sleep_energy_status"] = sleep_state
    stats["workspace_md_sync"] = md_sync
    stats["gdrive_synced"] = synced
    return json.dumps(stats, ensure_ascii=False, indent=2)


def _current_directive():
    dom, sec = detect_coactivation(heart.state.primary_affects)
    return heart.build_directive(dom, sec)


def _circadian_block() -> dict:
    local_hour = current_local_hour()
    phase = get_circadian_phase(local_hour)
    threshold = float(getattr(config, "CIRCADIAN_ENERGY_THRESHOLD", 0.30))
    return {
        "local_hour": local_hour,
        "phase": phase,
        "active": not (phase == "late_night" and heart.state.neuro.energy > threshold),
        "energy_threshold": threshold,
    }


def _status_compact() -> dict:
    """Token-light status summary (v0.7.3 default)."""
    directive = _current_directive()
    state = heart.state
    return {
        "version": __version__,
        "detail_level": "compact",
        "energy": state.neuro.energy,
        "pad": state.pad_current.model_dump(),
        "mood_octant": state.pad_current.octant_label(),
        "emotional_nuance": directive.emotional_nuance,
        "relationship": {
            "trust": state.trust_score,
            "trust_score": state.trust_score,
            "stage": state.relationship_stage,
        },
        "circadian": _circadian_block(),
        "drives": state.drives.model_dump(),
        "user_state": state.user_state.model_dump(),
        "tone_instruction": directive.tone_instruction,
        "bubble_style": directive.bubble_style,
        "total_turns": state.total_turns,
        "is_resting": state.is_resting,
    }


@mcp.tool()
def cognitive_get_status(detail_level: str = "compact") -> str:
    """Lihat status inti kognitif.

    v0.7.3: ``detail_level="compact"`` (default, hemat token) berisi
    ringkasan krusial; ``detail_level="full"`` berisi snapshot lengkap
    HeartState + blok v040/v050/v060/v072. Keduanya memuat
    ``tone_instruction`` dan ``bubble_style`` yang sedang aktif.
    Nilai lain diperlakukan sebagai "compact".
    """
    if str(detail_level).lower() != "full":
        elapsed = heart.compute_local_elapsed_seconds()
        if elapsed > 30:
            heart.apply_elapsed_time(elapsed)
        return json.dumps(_status_compact(), ensure_ascii=False, indent=2)
    elapsed = heart.compute_local_elapsed_seconds()
    if elapsed > 30:
        heart.apply_elapsed_time(elapsed)
    snapshot = heart.state.model_dump()
    snapshot["v040"] = {
        "counts": memory.v040_counts(),
        "energy_telemetry": memory.telemetry_summary(),
        "schema_version": migration.get_schema_version(str(bridge.db_path)),
        "phrase_bank_version": phrase_bank.PHRASE_BANK_VERSION,
        "features_enabled": {
            "curiosity": config.ENABLE_CURIOSITY,
            "reminders": config.ENABLE_REMINDERS,
            "dreams": config.ENABLE_DREAMS,
            "photo_memory": config.ENABLE_PHOTO_MEMORY,
            "phrase_bank": config.ENABLE_PHRASE_BANK,
            "energy_telemetry": config.ENABLE_ENERGY_TELEMETRY,
        },
    }
    local_hour = current_local_hour()
    # v0.5.1 (P1): status Drive terlihat di get_status — connected,
    # stempel sync terakhir, error init terakhir, + peringatan bila
    # offline atau sync terakhir sudah > 6 jam.
    drive_meta = bridge._read_local_meta() or {}
    last_sync = drive_meta.get("last_sync_utc")
    drive_status = {
        "connected": bool(bridge.service),
        "last_sync_utc": last_sync,
        "last_init_error": getattr(bridge, "last_init_error", None),
    }
    last_sync_dt = DriveSyncBridge._parse_iso(last_sync) if last_sync else None
    if last_sync_dt is not None and last_sync_dt.tzinfo is None:
        last_sync_dt = last_sync_dt.replace(tzinfo=timezone.utc)
    stale = last_sync_dt is None or (
        datetime.now(timezone.utc) - last_sync_dt
    ).total_seconds() > 6 * 3600
    if not bridge.service:
        drive_status["warning"] = "drive offline — backups not running"
    elif stale:
        drive_status["warning"] = "last successful sync over 6h ago"
    _circ_phase = get_circadian_phase(local_hour)
    _circ_threshold = float(getattr(config, "CIRCADIAN_ENERGY_THRESHOLD", 0.30))
    _circ_active = not (
        _circ_phase == "late_night" and heart.state.neuro.energy > _circ_threshold
    )
    snapshot["v050"] = {
        "core_version": __version__,
        "drive_status": drive_status,
        "circadian": {
            "local_hour": local_hour,
            "phase": _circ_phase,
            "active": _circ_active,
            "energy_threshold": _circ_threshold,
        },
        "relationship": {
            "trust_score": heart.state.trust_score,
            "stage": heart.state.relationship_stage,
        },
        "working_memory_chunks": len(memory.working.active_pages),
        "worker_blackboard": memory.list_worker_tasks(limit=10, only_active=False),
        "proactive_heartbeat": memory.evaluate_idle_heartbeat(
            elapsed_seconds=elapsed,
            energy=heart.state.neuro.energy,
            is_resting=heart.state.is_resting,
            local_hour=local_hour,
            # v0.7.0 (tahap 2): social_need ikut menentukan ambang idle.
            social_need=heart.state.drives.social_need,
        ),
    }
    # v0.6.0: blok ekspansi PAD — magnitudo, intensitas, nuansa, trayektori, streak.
    if getattr(config, "ENABLE_PAD_EXPANSION", True):
        _mag, _intensity = compute_pad_intensity(heart.state.pad_current)
        _dom, _sec = detect_coactivation(heart.state.primary_affects)
        _nuance = classify_emotional_nuance(
            heart.state.pad_current, _intensity, _dom,
            heart.state.neuro.energy, get_circadian_phase(local_hour),
        )
        _trajectory = compute_pad_trajectory(heart.state.prev_pad, heart.state.pad_current)
    else:
        _mag, _intensity = 0.0, "mild"
        _nuance = "Calm"
        _trajectory = {"dp": 0.0, "da": 0.0, "dd": 0.0, "direction": "steady"}
    # v0.7.2: ringkasan ringan tren mood harian + status backup snapshot.
    snapshot["v072"] = {
        "core_version": __version__,
        "mood_history": mood_history_mod.daily_mood_summary(bridge.local_dir, days=7),
        "backup": {
            "enabled": state_backup.backup_enabled(),
            "interval_turns": state_backup.backup_interval_turns(),
        },
        "user_patterns": {
            "fatigue": heart.state.user_state.fatigue,
            "sadness": heart.state.user_state.sadness,
        },
    }
    snapshot["v060"] = {
        "core_version": __version__,
        "pad_expansion": {
            "pad_magnitude": _mag,
            "mood_intensity": _intensity,
            "emotional_nuance": _nuance,
            "pad_trajectory": _trajectory,
            "high_pleasure_streak": heart.state.high_pleasure_streak,
        },
    }
    # v0.7.3: full mode also surfaces the active directive verbatim.
    _directive = _current_directive()
    snapshot["version"] = __version__
    snapshot["detail_level"] = "full"
    snapshot["energy"] = heart.state.neuro.energy
    snapshot["pad"] = heart.state.pad_current.model_dump()
    snapshot["emotional_nuance"] = _directive.emotional_nuance
    snapshot["tone_instruction"] = _directive.tone_instruction
    snapshot["bubble_style"] = _directive.bubble_style
    return json.dumps(snapshot, ensure_ascii=False, indent=2)


@mcp.tool()
def cognitive_get_mood_history(days: int = 7, limit: int = 20) -> str:
    """Ringkasan tren mood harian + entri mood_history terakhir (v0.7.3)."""
    days = max(1, min(90, int(days)))
    limit = max(0, min(500, int(limit)))
    return json.dumps(
        {
            "summary": mood_history_mod.daily_mood_summary(bridge.local_dir, days=days),
            "recent_entries": mood_history_mod.read_mood_history(
                bridge.local_dir, limit=limit
            ),
        },
        ensure_ascii=False,
        indent=2,
    )


@mcp.tool()
def cognitive_sync_state(action: str = "status") -> str:
    """Pantau/picau sinkronisasi state (v0.7.3).

    action: "status" | "push" | "pull" | "snapshot" | "restore".
    Aman saat offline / Drive tidak dikonfigurasi: mengembalikan
    status terstruktur, tidak melempar exception.
    """
    action = str(action or "status").strip().lower()
    meta = bridge._read_local_meta() or {}
    result = {
        "action": action,
        "drive_connected": bool(bridge.service),
        "last_sync_utc": meta.get("last_sync_utc"),
        "last_init_error": getattr(bridge, "last_init_error", None),
        "state_dir": str(bridge.local_dir),
        "backup": {
            "enabled": state_backup.backup_enabled(),
            "interval_turns": state_backup.backup_interval_turns(),
        },
    }
    try:
        if action == "status":
            result["status"] = "ok"
        elif action == "push":
            result["synced"] = bridge.push_state(
                include_memory_db=True, async_mode=False
            )
            result["status"] = "pushed" if result["synced"] else "push_failed_or_offline"
        elif action == "pull":
            restored, delta = bridge.pull_if_newer(force=True)
            if restored:
                _reload_after_restore()
            result.update(
                {"restored": restored, "elapsed_seconds": round(delta, 1),
                 "status": "pulled" if restored else "already_current_or_offline"}
            )
        elif action == "snapshot":
            snap = state_backup.snapshot_state(bridge.local_dir)
            result.update({"snapshot": snap, "status": "snapshot_created" if snap.get("ok") else "snapshot_failed"})
        elif action == "restore":
            snap = state_backup.restore_latest_snapshot(
                bridge.local_dir, only_if_missing=False
            )
            if snap.get("restored"):
                _reload_after_restore()
            result.update({"restore": snap, "status": "restored" if snap.get("restored") else "nothing_restored"})
        else:
            result["status"] = "error"
            result["message"] = (
                "invalid action: use status|push|pull|snapshot|restore"
            )
    except Exception as exc:  # offline-safe: never raise into the chat
        result["status"] = "error"
        result["message"] = str(exc)[:300]
    return json.dumps(result, ensure_ascii=False, indent=2)


@mcp.tool()
def cognitive_consolidate_memory() -> str:
    """Konsolidasi memori jangka panjang tanpa mode istirahat (v0.7.3).

    Menjalankan konsolidasi episodik -> semantik yang sama seperti
    sleep cycle, tetapi TIDAK mengaktifkan is_resting dan tidak
    mengubah energi.
    """
    stats = run_sleep_consolidation(str(bridge.db_path))
    stats["is_resting"] = heart.state.is_resting
    stats["energy"] = heart.state.neuro.energy
    return json.dumps(stats, ensure_ascii=False, indent=2)


@mcp.resource("cognitive://state/current")
def cognitive_state_current_resource() -> str:
    """Current compact cognitive status as JSON (read-only)."""
    return json.dumps(_status_compact(), ensure_ascii=False, indent=2)


@mcp.resource("cognitive://mood/daily")
def cognitive_mood_daily_resource() -> str:
    """Daily mood trend summary for the last 7 days as JSON (read-only)."""
    return json.dumps(
        mood_history_mod.daily_mood_summary(bridge.local_dir, days=7),
        ensure_ascii=False,
        indent=2,
    )


@mcp.tool()
def cognitive_configure_persona(
    attachment_style: Optional[str] = None,
    baseline_p: Optional[float] = None,
    baseline_a: Optional[float] = None,
    baseline_d: Optional[float] = None,
    inertia_pi1: Optional[float] = None,
) -> str:
    """Sesuaikan cetak biru kepribadian dasar (Attachment Style, PAD_0, dan inersia pi_1).

    v0.5.1 (P5): semua parameter default None = pertahankan nilai yang ada.
    Hanya field yang secara eksplisit diberikan yang diubah, jadi panggilan
    tanpa argumen tidak lagi menimpa kalibrasi (dulu default Avoidant/0.45).
    """
    from ai_cognitive_core.schemas import AttachmentStyle, PADVector
    if attachment_style is not None:
        try:
            heart.state.attachment_style = AttachmentStyle(attachment_style)
        except ValueError:
            return json.dumps(
                {
                    "status": "error",
                    "message": f"invalid attachment_style: {attachment_style!r}",
                },
                ensure_ascii=False,
                indent=2,
            )
    if baseline_p is not None or baseline_a is not None or baseline_d is not None:
        cur = heart.state.pad_baseline
        heart.state.pad_baseline = PADVector(
            P=baseline_p if baseline_p is not None else cur.P,
            A=baseline_a if baseline_a is not None else cur.A,
            D=baseline_d if baseline_d is not None else cur.D,
        ).clamp()
    if inertia_pi1 is not None:
        heart.state.emotional_inertia_pi1 = max(0.05, min(0.90, float(inertia_pi1)))
    heart.save()
    synced = bridge.push_state(include_memory_db=False, async_mode=False)
    return json.dumps(
        {
            "status": "persona_updated",
            "attachment_style": heart.state.attachment_style.value,
            "pad_baseline": heart.state.pad_baseline.model_dump(),
            "emotional_inertia_pi1": heart.state.emotional_inertia_pi1,
            "gdrive_synced": synced,
        },
        ensure_ascii=False,
        indent=2,
    )


def main():
    mcp.run()


if __name__ == "__main__":
    main()
