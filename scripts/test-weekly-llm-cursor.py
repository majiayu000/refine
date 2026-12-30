#!/usr/bin/env python3
"""Exercise the weekly Cursor wrapper as a subprocess with a synthetic agent."""

import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import tempfile
import unittest


WRAPPER = Path(__file__).resolve().parent / "examples" / "weekly-llm-cursor.py"
SUCCESS = 'print(\'{"type":"result","subtype":"success","result":"answer"}\', flush=True)'


class CursorWrapperTest(unittest.TestCase):
    def run_agent(self, body, idle="2"):
        with tempfile.TemporaryDirectory() as tmp:
            agent = Path(tmp) / "fake-cursor"
            agent.write_text(f"#!{sys.executable}\nimport os, sys, time\n{body}\n", encoding="utf-8")
            agent.chmod(0o700)
            with subprocess.Popen(
                [sys.executable, str(WRAPPER)],
                env={
                    "HOME": tmp,
                    "REFINE_CURSOR_BIN": str(agent),
                    "REFINE_CURSOR_IDLE_SECONDS": idle,
                },
                stdin=subprocess.PIPE,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                text=True,
                start_new_session=True,
            ) as wrapper:
                try:
                    out, err = wrapper.communicate(input="synthetic prompt", timeout=5)
                except subprocess.TimeoutExpired:
                    os.killpg(wrapper.pid, signal.SIGKILL)
                    wrapper.communicate()
                    self.fail("wrapper exceeded the test deadline")
                return wrapper.returncode, out, err

    def test_invalid_idle_timeout_is_rejected_before_launch(self):
        # A launch attempt would fail on the non-executable device. We should
        # instead see a configuration error without invoking the agent.
        for idle in ("", "bad", "-1", "0", "nan", "inf", "1e100"):
            with self.subTest(idle=idle):
                result = subprocess.run(
                    [sys.executable, str(WRAPPER)],
                    input="", capture_output=True, text=True, timeout=3,
                    env={
                        "REFINE_CURSOR_IDLE_SECONDS": idle,
                        "REFINE_CURSOR_WORKDIR": os.curdir,
                        "REFINE_CURSOR_BIN": os.devnull,
                    },
                )
                self.assertEqual(result.returncode, 2)
                self.assertEqual(result.stdout, "")
                self.assertIn("REFINE_CURSOR_IDLE_SECONDS must be positive", result.stderr)
                self.assertNotIn("Traceback", result.stderr)

    def test_non_text_diagnostics_do_not_block_a_valid_result(self):
        # Exceed pipe capacity so a reader that dies on the first byte
        # leaves the child blocked before it can emit its valid answer.
        body = ("sys.stderr.buffer.write(b'\\xff' + b'log line\\n' * 262144)\n"
                "sys.stderr.buffer.flush()\n" + SUCCESS)
        rc, out, err = self.run_agent(body, idle="2")
        self.assertEqual((rc, out, err), (0, "answer\n", ""))

    def test_success_requires_clean_exit(self):
        rc, out, err = self.run_agent(SUCCESS + "\nsys.exit(7)")
        self.assertNotEqual(rc, 0)
        self.assertEqual(out, "")
        self.assertIn("7", err)

    def test_result_followed_by_stall(self):
        rc, out, err = self.run_agent(SUCCESS + "\ntime.sleep(30)", idle="1")
        self.assertNotEqual(rc, 0)
        self.assertEqual(out, "")
        self.assertIn("idle", err)

    def test_closed_stdout_followed_by_stall(self):
        rc, out, err = self.run_agent("os.close(1)\ntime.sleep(30)", idle="1")
        self.assertNotEqual(rc, 0)
        self.assertEqual(out, "")
        self.assertIn("idle", err)

    def test_post_result_activity_resets_idle_timer(self):
        body = SUCCESS + "\nfor _ in range(12):\n    time.sleep(0.125)\n    print('{}', flush=True)"
        rc, out, err = self.run_agent(body, idle="1")
        self.assertEqual((rc, out, err), (0, "answer\n", ""))

    def test_success_requires_nonblank_text(self):
        for payload in [{}, {"result": None}, {"result": False}, {"result": 42},
                        {"result": {"text": "answer"}}, {"result": ["answer"]},
                        {"result": ""}, {"result": " \t\n"}]:
            with self.subTest(payload=payload):
                event = json.dumps({"type": "result", "subtype": "success", **payload})
                rc, out, err = self.run_agent(f"print({event!r})")
                self.assertNotEqual(rc, 0)
                self.assertEqual(out, "")
                self.assertIn("text answer", err)

    def test_valid_multiline_answer_is_preserved(self):
        answer = "  first line\n第二行  "
        event = json.dumps({"type": "result", "subtype": "success", "result": answer})
        rc, out, err = self.run_agent(f"print({event!r})")
        self.assertEqual((rc, out, err), (0, answer + "\n", ""))

    def test_missing_and_error_results_still_fail(self):
        for line, marker in [("{}", "without a result"),
                             ('{"type":"result","subtype":"error","result":"bad"}', "bad")]:
            with self.subTest(line=line):
                rc, out, err = self.run_agent(f"print({line!r})")
                self.assertNotEqual(rc, 0)
                self.assertEqual(out, "")
                self.assertIn(marker, err)


if __name__ == "__main__":
    unittest.main()
