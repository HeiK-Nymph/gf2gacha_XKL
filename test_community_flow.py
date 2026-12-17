import threading
import unittest
from unittest.mock import patch, Mock

from backend import community as c


class CommunityFlow(unittest.TestCase):
    def setUp(self):
        for name, value in (("ensure_account", {"token": "fake"}), ("load_account", {}),
                            ("auto_exchange", False)):
            self.enterContext(patch.object(c, name, return_value=value))
        self.enterContext(patch.object(c.requests.Session, "request", side_effect=AssertionError("offline")))

    def test_reuse_and_verify(self):
        def tasks(n):
            return {"daily_task": [dict(task_name=name, complete_count=n, max_complete_count=3)
                                   for name in ("浏览帖子", "点赞帖子")]}
        stages = []
        liked = set()

        def like(token, tid):
            stages.append(c.current_progress())
            liked.add(tid)

        with patch.multiple(c, sign_record=Mock(return_value={"normal": {"today_signed": True}}),
                            task_list=Mock(side_effect=[tasks(0), tasks(3)]),
                            _topic_list=Mock(return_value=[{"topic_id": i} for i in range(1, 4)]),
                            _topic_like=like, member_info=Mock(return_value={"score": 80}),
                            exchange_list=Mock(return_value=[]),
                            _topic_detail=Mock(side_effect=lambda token, tid: {"is_like": tid in liked})):
            result = c.one_click()
            self.assertTrue(result["ok"])
            self.assertEqual(c._topic_detail.call_count, 6)
            self.assertEqual(c.task_list.call_count, 2)
            self.assertEqual(c.sign_record.call_count, 1)
            self.assertEqual(stages, [f"点赞帖子 {n}/3" for n in range(1, 4)])
            self.assertEqual(c.current_progress(), "")
            self.assertEqual(len(result["steps"]), 2)

    def test_idle_flow(self):
        with patch.object(c, "_request", side_effect=[
            {"normal": {"today_signed": True}}, {}, {}, {}
        ]) as request:
            c.one_click()
            self.assertEqual(request.call_count, 4)

    def test_parallel_refresh(self):
        barrier = threading.Barrier(4, timeout=3)

        def respond(method, path, **kwargs):
            barrier.wait()
            if path.endswith("exchange_list"):
                raise c.CommunityError("unavailable")
            return {"user": {"score": 90}}

        with patch.object(c, "_request", side_effect=respond):
            data = c.snapshot("fake")
            self.assertEqual(data["score"], 90)
            self.assertEqual(data["exchange"], [])
            self.assertIn("unavailable", data["error"])

    def test_session_closed_after_failure(self):
        with patch.object(c.requests, "Session") as factory:
            client = factory.return_value.__enter__.return_value
            client.request.side_effect = RuntimeError("test")
            with self.assertRaises(RuntimeError):
                c.one_click()
            factory.return_value.__exit__.assert_called_once()
            self.assertFalse(hasattr(c._local, "client"))
            self.assertEqual(c.current_progress(), "")
