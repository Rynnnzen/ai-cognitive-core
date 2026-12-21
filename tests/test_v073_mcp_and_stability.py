"""v0.7.3 — MCP upgrade, async sync, and state stability tests.

Covers: user_state.energy recovery/floor, novelty_need unlock,
single-step appraisal refine (no double counters or mood rows),
Drive sync metadata + COGNITIVE_STATE_DIR, cold-start pull/reload,
async commit push, compact/full status, the three new MCP tools,
MCP resources, and the fallback server (inputSchema generation,
notification handling, isError). Runs fully offline in a temp HOME.
"""

import io
import json
import os
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "src"))

# Isolate MCP server state before importing it.
_STATE_TMP = tempfile.mkdtemp(prefix="cognitive_v073_state_")
os.environ["COGNITIVE_STATE_DIR"] = _STATE_TMP
os.environ.pop("GDRIVE_OAUTH_TOKEN_JSON", None)
os.environ.pop("GDRIVE_SERVICE_ACCOUNT_JSON", None)

from ai_cognitive_core import __version__, mood_history  # noqa: E402
from ai_cognitive_core.drive_bridge import DriveSyncBridge  # noqa: E402
from ai_cognitive_core.heart.engine import HeartEngine  # noqa: E402
from ai_cognitive_core.heart.layers.l4_appraisal import update_user_state  # noqa: E402
from ai_cognitive_core.heart.layers.l6_relational import (  # noqa: E402
    update_psychological_drives,
)
from ai_cognitive_core.memory.manager import MemoryManager  # noqa: E402
from ai_cognitive_core.schemas import (  # noqa: E402
    PsychologicalDrives,
    StimulusAppraisal,
    UserState,
)
import ai_cognitive_core.mcp_server as mcp_server  # noqa: E402


def _appraisal(**kw):
    base = dict(
        novelty=0.1, goal_conduciveness=0.0, coping_potential=0.5,
        norm_compatibility=0.0,
    )
    base.update(kw)
    return StimulusAppraisal(**base)


class TestUserStateEnergyRecovery(unittest.TestCase):
    def test_elapsed_seconds_recovers_toward_baseline(self):
        prev = UserState(energy=0.10)
        out = update_user_state(
            prev, "hello there, how is your day going today?",
            _appraisal(goal_conduciveness=0.4), local_hour=10,
            elapsed_seconds=8 * 3600,
        )
        self.assertGreater(out.energy, 0.55)
        self.assertLessEqual(out.energy, 0.90)

    def test_no_permanent_leak_to_near_zero(self):
        state = UserState(energy=0.50)
        for _ in range(60):
            state = update_user_state(
                state, "capek lelah ngantuk", _appraisal(goal_conduciveness=-0.2),
                local_hour=2, elapsed_seconds=0,
            )
        self.assertGreaterEqual(state.energy, 0.05)
        self.assertGreater(state.energy, 0.0002)
        # And it recovers once the fatigue signals stop + time passes.
        recovered = update_user_state(
            state, "hello, feeling much better now, let us chat",
            _appraisal(goal_conduciveness=0.5), local_hour=10,
            elapsed_seconds=12 * 3600,
        )
        self.assertGreater(recovered.energy, state.energy + 0.2)

    def test_casual_pull_and_focus_returns_to_chat(self):
        prev = UserState(energy=0.30, focus_mode="work")
        out = update_user_state(
            prev, "santai ngobrol cerita lucu ya",
            _appraisal(goal_conduciveness=0.4,
                       texting_style_detected="expressive_affectionate"),
            local_hour=14, elapsed_seconds=0,
        )
        self.assertEqual(out.focus_mode, "chat")
        self.assertGreater(out.energy, 0.30)


class TestNoveltyNeedUnlock(unittest.TestCase):
    def test_decreases_at_moderate_novelty(self):
        drives = PsychologicalDrives(novelty_need=1.0)
        out = update_psychological_drives(drives, _appraisal(novelty=0.20))
        self.assertLess(out.novelty_need, 1.0)
        out2 = update_psychological_drives(out, _appraisal(novelty=0.25))
        self.assertLess(out2.novelty_need, out.novelty_need)

    def test_monotonous_rise_is_smooth_not_locked(self):
        drives = PsychologicalDrives(novelty_need=0.90)
        for _ in range(10):
            drives = update_psychological_drives(
                drives, _appraisal(novelty=0.05))
        self.assertLess(drives.novelty_need, 1.0)
        # A single moderately novel turn unlocks it again.
        out = update_psychological_drives(drives, _appraisal(novelty=0.30))
        self.assertLess(out.novelty_need, drives.novelty_need)


class TestRefineLastAppraisal(unittest.TestCase):
    def test_no_double_counters_or_mood_rows(self):
        with tempfile.TemporaryDirectory() as tmp:
            heart = HeartEngine(Path(tmp) / "heart_state.json")
            heart.state.total_turns += 1  # cycle increments before step
            heart.step("hello, nice to see you today")
            turns = heart.state.total_turns
            pattern_turns = heart.state.user_state.pattern_turns
            trust = heart.state.trust_score
            rows_before = mood_history.read_mood_history(Path(tmp))
            self.assertEqual(len(rows_before), 1)

            directive = heart.refine_last_appraisal(
                "hello, nice to see you today",
                _appraisal(novelty=0.6, goal_conduciveness=0.8),
            )
            self.assertEqual(heart.state.total_turns, turns)
            self.assertEqual(heart.state.user_state.pattern_turns, pattern_turns)
            # Trust applied once from the snapshot, not twice.
            self.assertLessEqual(heart.state.trust_score, trust + 0.0041)
            rows_after = mood_history.read_mood_history(Path(tmp))
            self.assertEqual(len(rows_after), 1)
            self.assertTrue(directive.tone_instruction)


class TestDriveBridgeSync(unittest.TestCase):
    def test_respects_cognitive_state_dir_env(self):
        with tempfile.TemporaryDirectory() as tmp:
            with mock.patch.dict(os.environ, {"COGNITIVE_STATE_DIR": tmp}):
                bridge = DriveSyncBridge()
            self.assertEqual(str(bridge.local_dir), tmp)
            self.assertEqual(bridge.mood_history_path.name, "mood_history.jsonl")

    def test_mood_history_in_sync_meta_and_push_pull_lists(self):
        with tempfile.TemporaryDirectory() as tmp:
            bridge = DriveSyncBridge(local_state_dir=tmp)
            bridge.heart_path.write_text("{}", encoding="utf-8")
            bridge.mood_history_path.write_text('{"a": 1}\n', encoding="utf-8")
            bridge._write_sync_meta()
            meta = json.loads(bridge.meta_path.read_text(encoding="utf-8"))
            self.assertIn("mood_history.jsonl", meta["checksums"])
            self.assertTrue(meta["checksums"]["mood_history.jsonl"])

            uploaded = []
            bridge.service = object()  # pretend connected
            with mock.patch.object(
                bridge, "_ensure_remote_state_folder", return_value="folder1"
            ), mock.patch.object(
                bridge, "_upload_file",
                side_effect=lambda p, fid, mime_type="": uploaded.append(Path(p).name),
            ):
                self.assertTrue(bridge.push_state(include_memory_db=False))
            self.assertIn("mood_history.jsonl", uploaded)

    def test_httplib2_env_typo_fixed(self):
        src = Path(DriveSyncBridge.__module__.replace(".", "/") + ".py")
        text = (Path(__file__).resolve().parent.parent / "src" / src).read_text(
            encoding="utf-8")
        self.assertNotIn('" HTTPLIB2_CA_CERTS"', text)
        self.assertIn('"HTTPLIB2_CA_CERTS"', text)


class TestColdStartAndReload(unittest.TestCase):
    def test_memory_reload_from_disk(self):
        with tempfile.TemporaryDirectory() as tmp:
            db = Path(tmp) / "cognitive_memory.db"
            memory = MemoryManager(db)
            memory.ingest_sensory_input("a remembered working chunk", role="user")
            memory.working.active_pages.clear()
            memory._last_node_id = "stale"
            memory.reload_from_disk()
            self.assertTrue(memory.working.active_pages)
            self.assertNotEqual(memory._last_node_id, "stale")

    def test_heart_reload_state(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "heart_state.json"
            heart = HeartEngine(path)
            heart.state.trust_score = 0.42
            heart.save()
            heart.state.trust_score = 0.01  # stale RAM value
            heart.reload_state()
            self.assertEqual(heart.state.trust_score, 0.42)

    def test_mcp_cold_start_pulls_before_default(self):
        src = (Path(__file__).resolve().parent.parent
               / "src/ai_cognitive_core/mcp_server.py").read_text(encoding="utf-8")
        pull_pos = src.index("bridge.pull_if_newer(force=True)")
        heart_pos = src.index("heart = HeartEngine(bridge.heart_path)")
        self.assertLess(pull_pos, heart_pos)
        self.assertIn("_reload_after_restore", src)


class TestMcpTools(unittest.TestCase):
    def test_version_is_073(self):
        self.assertEqual(__version__, "0.7.3")

    def test_status_compact_and_full_have_directive(self):
        compact = json.loads(mcp_server.cognitive_get_status())
        self.assertEqual(compact["detail_level"], "compact")
        for key in ("version", "energy", "pad", "emotional_nuance",
                    "relationship", "circadian", "drives", "user_state",
                    "tone_instruction", "bubble_style"):
            self.assertIn(key, compact)
        self.assertIn("trust", compact["relationship"])
        self.assertIn("stage", compact["relationship"])
        for key in ("phase", "active", "energy_threshold"):
            self.assertIn(key, compact["circadian"])
        self.assertEqual(compact["circadian"]["energy_threshold"], 0.30)

        full = json.loads(mcp_server.cognitive_get_status(detail_level="full"))
        self.assertEqual(full["detail_level"], "full")
        self.assertIn("tone_instruction", full)
        self.assertIn("bubble_style", full)
        for block in ("v040", "v050", "v060", "v072"):
            self.assertIn(block, full)
        self.assertIn("neuro", full)
        self.assertIn("primary_affects", full)

    def test_commit_push_is_async(self):
        calls = {}

        def fake_push(include_memory_db=True, async_mode=False):
            calls["async_mode"] = async_mode
            calls["include_memory_db"] = include_memory_db
            return True

        mcp_server.cognitive_perceive_and_think(
            "hello async push test", turn_id="t_v073_async")
        with mock.patch.object(mcp_server.bridge, "push_state", fake_push):
            out = json.loads(mcp_server.cognitive_commit_turn(
                "hello async push test", "hi there",
                turn_id="t_v073_async"))
        self.assertEqual(out["status"], "committed")
        self.assertTrue(calls["async_mode"])

    def test_new_tools(self):
        history = json.loads(mcp_server.cognitive_get_mood_history(days=7, limit=5))
        self.assertIn("summary", history)
        self.assertIn("recent_entries", history)
        self.assertLessEqual(len(history["recent_entries"]), 5)

        status = json.loads(mcp_server.cognitive_sync_state("status"))
        self.assertEqual(status["status"], "ok")
        self.assertIn("drive_connected", status)
        bad = json.loads(mcp_server.cognitive_sync_state("bogus"))
        self.assertEqual(bad["status"], "error")
        snap = json.loads(mcp_server.cognitive_sync_state("snapshot"))
        self.assertIn(snap["status"], ("snapshot_created", "snapshot_failed"))

        resting_before = mcp_server.heart.state.is_resting
        stats = json.loads(mcp_server.cognitive_consolidate_memory())
        self.assertEqual(stats["is_resting"], resting_before)
        self.assertEqual(mcp_server.heart.state.is_resting, resting_before)

    def test_resources(self):
        current = json.loads(mcp_server.cognitive_state_current_resource())
        self.assertEqual(current["detail_level"], "compact")
        daily = json.loads(mcp_server.cognitive_mood_daily_resource())
        self.assertIn("days", daily)
        self.assertIn("total_entries", daily)


class TestFallbackMCP(unittest.TestCase):
    def _make_server(self):
        # Rebuild the fallback class without fastmcp by exec-ing its
        # definition from the module source.
        src = (Path(__file__).resolve().parent.parent
               / "src/ai_cognitive_core/mcp_server.py").read_text(encoding="utf-8")
        start = src.index("    class _FallbackMCP:")
        end = src.index('    mcp = _FallbackMCP("ai_cognitive_core")')
        block = "\n".join(
            line[4:] if line.startswith("    ") else line
            for line in src[start:end].splitlines()
        )
        namespace = {"json": json, "sys": sys, "inspect": __import__("inspect"),
                     "__version__": __version__}
        exec(block, namespace)
        return namespace["_FallbackMCP"]("test_server")

    def test_input_schema_generation(self):
        server = self._make_server()

        @server.tool()
        def sample_tool(name: str, count: int = 3, ratio: float = 0.5,
                        payload: dict = None) -> str:
            """Sample."""
            return name

        schema = server._input_schema(sample_tool)
        self.assertEqual(schema["type"], "object")
        self.assertEqual(schema["required"], ["name"])
        self.assertEqual(schema["properties"]["name"]["type"], "string")
        self.assertEqual(schema["properties"]["count"]["type"], "integer")
        self.assertEqual(schema["properties"]["ratio"]["type"], "number")
        self.assertEqual(schema["properties"]["payload"]["type"], "object")

    def test_notification_ignored_and_is_error(self):
        server = self._make_server()

        @server.tool()
        def ok_tool() -> str:
            return "fine"

        @server.tool()
        def boom_tool() -> str:
            raise RuntimeError("kaput")

        @server.resource("cognitive://state/current")
        def state_resource() -> str:
            """Current state."""
            return '{"ok": true}'

        requests = "\n".join([
            json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            json.dumps({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}),
            json.dumps({"jsonrpc": "2.0", "id": 2, "method": "tools/call",
                        "params": {"name": "boom_tool", "arguments": {}}}),
            json.dumps({"jsonrpc": "2.0", "id": 3, "method": "resources/list"}),
            json.dumps({"jsonrpc": "2.0", "id": 4, "method": "resources/read",
                        "params": {"uri": "cognitive://state/current"}}),
        ]) + "\n"
        out = io.StringIO()
        with mock.patch.object(sys, "stdin", io.StringIO(requests)), \
                mock.patch.object(sys, "stdout", out):
            server.run()
        responses = [json.loads(line) for line in out.getvalue().splitlines()]
        # Notification produced no response: exactly 4 replies, ids 1-4.
        self.assertEqual([r["id"] for r in responses], [1, 2, 3, 4])
        tools = responses[0]["result"]["tools"]
        self.assertTrue(all("properties" in t["inputSchema"] for t in tools))
        self.assertTrue(responses[1]["result"]["isError"])
        self.assertEqual(
            responses[2]["result"]["resources"][0]["uri"],
            "cognitive://state/current")
        self.assertIn('"ok": true',
                      responses[3]["result"]["contents"][0]["text"])


if __name__ == "__main__":
    unittest.main()
