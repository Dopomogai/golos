"""Isolated one-pass contracts. No real microphone, screenshots, network or paste."""
from unittest.mock import Mock

import pytest
from dictate.helium import Helium, capture_window, reference, runtime_backend
from dictate.history import load_history
from tests.test_pipeline import _controller, SyncAppHelper


def test_runtime_disables_extra_requests(monkeypatch):
    monkeypatch.setenv("GOLOS_HELIUM", "dummy")
    cfg = {"learning": {"reviewer_enabled": True, "live_cues": True},
           "formatting": {"enabled": True, "send_audio": True}}
    assert isinstance(runtime_backend(cfg, None), Helium)
    assert not cfg["learning"]["reviewer_enabled"]
    assert cfg["learning"]["live_cues"]
    assert not cfg["formatting"]["enabled"] and not cfg["formatting"]["send_audio"]


def test_context_privacy_and_bounds():
    context = {"pid": 7, "window_title": "private", "visible_text": "a"*4200,
               "current_page_url": "private", "focused_field_text": "private"}
    cfg = {"context": {"app_info": False, "focused_field_text": False}}
    data = reference(cfg, context, ["Golos"], [("голос", "Golos")])
    assert data["context"] == {"visible_text": "a"*4000}
    assert data["terms"] == ["Golos"] and data["corrections"] == [["голос", "Golos"]]
    cfg["context"]["enabled"] = False
    assert reference(cfg, context, [], [])["context"] == {}


def test_image_requires_opt_in_and_missing_text(monkeypatch):
    target = {"pid": 12, "window_title": "window"}
    monkeypatch.delenv("GOLOS_WINDOW", raising=False)
    assert capture_window({}, target, {}) is None
    monkeypatch.setenv("GOLOS_WINDOW", "1")
    assert capture_window({}, target, {"visible_text": "enough"}) is None
    assert capture_window({"context": {"visible_text": False}}, target, {}) is None


@pytest.mark.parametrize("pid", [1, 2, None])
def test_helium_once_and_destination_guard(monkeypatch, tmp_path, pid):
    backend = Helium("unused")
    backend.dictate = Mock(return_value="Перевір Golos.")
    c = _controller(tmp_path, stt=backend, cfg_extra={"formatting": {"send_audio": True}})
    monkeypatch.setattr("dictate.helium.current_pid", lambda: pid)
    monkeypatch.setattr("dictate.permissions.check_accessibility", lambda: True)
    insert = Mock(return_value=True)
    c._set_state("processing")
    c._pipeline_body(SyncAppHelper, insert)
    backend.dictate.assert_called_once()
    assert not c.formatter.calls
    assert insert.call_count == int(pid == 1)
    row = load_history(c.history_path)[0]
    assert row["final"] == row["raw"] == "Перевір Golos."
    if pid != 1:
        assert row["stage"] == "insert" and row["status"] == "failed"


def test_retry_reuses_single_pass_without_image(tmp_path):
    backend = Helium("unused")
    backend.dictate = Mock(return_value="Поясни, як це працює.")
    c = _controller(tmp_path, stt=backend)
    from pathlib import Path
    sample = Path(__file__).resolve().parents[1] / "samples/quickfox.wav"
    result = c.retry_failed_stage({"stage": "stt", "status": "failed",
                                   "audio": str(sample), "app": "Test"}, stage="stt")
    assert result["ok"] and result["text"] == backend.dictate.return_value
    assert not result["inserted"] and not c.formatter.calls
    assert len(backend.dictate.call_args.args) == 5


def test_helium_error_does_not_insert_or_fallback(tmp_path):
    backend = Helium("unused")
    backend.dictate = Mock(side_effect=RuntimeError("Helium unavailable"))
    c = _controller(tmp_path, stt=backend)
    insert = Mock()
    c._pipeline_body(SyncAppHelper, insert)
    insert.assert_not_called()
    assert not c.formatter.calls
    assert load_history(c.history_path)[0]["stage"] == "stt"


def test_tap_cancels_prepared_process(tmp_path):
    backend = Helium("unused")
    backend.cancel = Mock()
    backend.dictate = Mock()
    c = _controller(tmp_path, stt=backend, audio_len=1200)
    c._pipeline_body(SyncAppHelper, Mock())
    backend.cancel.assert_called_once()
    backend.dictate.assert_not_called()


def test_chat_context_skips_offscreen_text_and_input_subtree():
    from dictate.helium import _messages
    roles = {"root": "AXWindow", "chat": "AXScrollArea", "draft": "AXGroup"}
    children = {"root": ["chat"], "chat": ["old", "a", "b", "draft"], "draft": ["secret"]}

    def attr(node, key):
        return {"AXRole": roles.get(node, "AXStaticText"), "AXChildren": children.get(node),
                "AXValue": node}.get(key)

    def rect(node):
        return (1, 120, 10, 130) if node == "old" else (0, 0, 100, 100)

    assert _messages("root", "draft", attr, rect) == "a\nb"
