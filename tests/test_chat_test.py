import asyncio
from contextlib import redirect_stderr, redirect_stdout
import importlib.util
from io import StringIO
from pathlib import Path
from types import SimpleNamespace
import unittest
from unittest.mock import AsyncMock, MagicMock, patch


SCRIPT = Path(__file__).with_name("chat-test.py")
SPEC = importlib.util.spec_from_file_location("chat_test", SCRIPT)
chat_test = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(chat_test)


class ChatTestConfigTests(unittest.TestCase):
    def test_programming_example_is_valid_yaml(self):
        steps = chat_test.load_chat_test(Path(__file__).with_name("chat-test-programming.yaml"))
        self.assertEqual(len(steps), 5)
        self.assertEqual(steps[0]["expected_tool"], "load_data")
        self.assertTrue(steps[2]["take_screen_shot"])

    def test_star_wars_example_is_valid_yaml(self):
        steps = chat_test.load_chat_test(Path(__file__).with_name("chat-test-starwars.yaml"))
        user_prompts = {step["user"] for step in steps}

        self.assertEqual(len(steps), 32)
        self.assertEqual(
            steps[0]["user"],
            r"Load the Star Wars dataset from file sample-rdf-data\starwars-data_eng.ttl. What is this dataset about?",
        )
        self.assertEqual(steps[0]["expected_tool"], "load_data")
        self.assertIn("What is this dataset about?", user_prompts)
        self.assertIn("What are the main entity types and how are they connected?", user_prompts)

    def test_accepts_documentation_key_and_multiple_expected_tools(self):
        import tempfile

        with tempfile.TemporaryDirectory() as directory:
            config = Path(directory) / "chat.yaml"
            config.write_text(
                "chat-test:\n"
                "  - user: Ask a question\n"
                "    expected_tool: [load_data, get_dataset_profile]\n",
                encoding="utf-8",
            )
            steps = chat_test.load_chat_test(config)

        self.assertEqual(
            chat_test.expected_tool_names(steps[0]["expected_tool"]),
            ["load_data", "get_dataset_profile"],
        )

    def test_rejects_non_boolean_screenshot_request(self):
        import tempfile

        with tempfile.TemporaryDirectory() as directory:
            config = Path(directory) / "chat.yaml"
            config.write_text(
                "chat:\n  - user: Ask a question\n    take_screen_shot: \"yes\"\n",
                encoding="utf-8",
            )
            with self.assertRaisesRegex(ValueError, "must be a boolean"):
                chat_test.load_chat_test(config)

    def test_matches_server_prefixed_mcp_tool_names(self):
        self.assertTrue(chat_test.tool_name_matches("rdfglance-load_data", "load_data"))
        self.assertFalse(chat_test.tool_name_matches("rdfglance-load_data", "get_node_info"))

    def test_records_tool_arguments_and_result(self):
        recorder = chat_test.EventRecorder()
        step = recorder.begin_step()
        recorder.on_event(
            SimpleNamespace(
                type="tool.execution_start",
                data={
                    "tool_call_id": "call-1",
                    "tool_name": "rdfglance-load_data",
                    "arguments": {"file": "dataset.ttl"},
                },
            )
        )
        recorder.on_event(
            SimpleNamespace(
                type="tool.execution_complete",
                data={"tool_call_id": "call-1", "result": {"nodes": 42}},
            )
        )

        self.assertEqual(step["tools"][0]["arguments"], {"file": "dataset.ttl"})
        self.assertEqual(step["tools"][0]["result"], {"nodes": 42})

    def test_verbose_recorder_prints_screenshot_progress(self):
        recorder = chat_test.EventRecorder(verbose=True)
        recorder.begin_step()
        output = StringIO()
        with redirect_stdout(output):
            recorder.on_event(
                SimpleNamespace(
                    type="tool.execution_start",
                    data={"tool_name": "rdfglance-take_screen_shot"},
                )
            )

        self.assertIn("Taking screenshot through RDFGlance MCP", output.getvalue())

    def test_records_token_usage_per_question(self):
        recorder = chat_test.EventRecorder()
        first_step = recorder.begin_step()
        for data in (
            {"inputTokens": 100, "outputTokens": 20},
            {"input_tokens": 50, "output_tokens": 10},
        ):
            recorder.on_event(SimpleNamespace(type="assistant.usage", data=data))

        self.assertEqual(first_step["token_usage"], {"input": 150, "output": 30})
        second_step = recorder.begin_step()
        self.assertEqual(second_step["token_usage"], {})
        recorder.on_event(SimpleNamespace(type="assistant.usage", data={"inputTokens": 0}))
        self.assertEqual(second_step["token_usage"], {"input": 0})
        self.assertEqual(first_step["token_usage"], {"input": 150, "output": 30})

    def test_report_shows_token_usage_next_to_time(self):
        import tempfile

        with tempfile.TemporaryDirectory() as directory:
            report = chat_test.HtmlReport(Path(directory) / "index.html", SCRIPT, [
                {"user": "Measured", "duration_seconds": 1.25, "token_usage": {"input": 150, "output": 30}},
                {"user": "No usage"},
                {"user": "Partial usage", "token_usage": {"input": 0}},
            ])
            report.write()
            document = report.path.read_text(encoding="utf-8")

        self.assertIn("1.25 s | Tokens: 180 (input: 150, output: 30)", document)
        self.assertIn("Tokens: Unavailable</p>", document)
        self.assertIn("Tokens: Unavailable (input: 0, output: Unavailable)", document)
        self.assertIn("Total tokens: 180 (input: 150, output: 30) (partial: usage missing for 2 step(s))", document)

    def test_report_sums_token_usage_across_steps(self):
        import tempfile

        with tempfile.TemporaryDirectory() as directory:
            report = chat_test.HtmlReport(Path(directory) / "index.html", SCRIPT, [
                {"user": "First", "token_usage": {"input": 100, "output": 20}},
                {"user": "Second", "token_usage": {"input": 50, "output": 10}},
            ])
            report.write()
            document = report.path.read_text(encoding="utf-8")

        self.assertIn("Total tokens: 180 (input: 150, output: 30)</p>", document)

    def test_report_shows_unavailable_total_without_usage(self):
        import tempfile

        with tempfile.TemporaryDirectory() as directory:
            report = chat_test.HtmlReport(Path(directory) / "index.html", SCRIPT, [{"user": "Question"}])
            report.write()
            document = report.path.read_text(encoding="utf-8")

        self.assertIn("Total tokens: Unavailable</p>", document)

    def test_report_renders_markdown_without_raw_html(self):
        import tempfile

        with tempfile.TemporaryDirectory() as directory:
            report = chat_test.HtmlReport(Path(directory) / "index.html", SCRIPT, [{
                "user": "Question",
                "answer": "**Bold**\n\n| Name | Value |\n| --- | --- |\n| A | 1 |\n\n<script>alert(1)</script>",
            }])
            report.write()
            document = report.path.read_text(encoding="utf-8")

        self.assertIn("<strong>Bold</strong>", document)
        self.assertIn("<table>", document)
        self.assertIn("<td>A</td>", document)
        self.assertIn("&lt;script&gt;alert(1)&lt;/script&gt;", document)
        self.assertNotIn("<script>", document)

    def test_screenshot_prompt_requires_the_rdfglance_mcp_tool(self):
        step = {"user": "Show the graph"}
        prompt = chat_test.build_prompt(step, Path("screen.png"), chat_test.DEFAULT_DATASET)

        self.assertIn("rdfglance-take_screen_shot", prompt)
        self.assertIn("actual MCP tool call", prompt)

    def test_resolves_example_dataset_path_to_absolute_path(self):
        prompt = chat_test.build_prompt(
            {"user": "Load sample-rdf-data/programming_languages.ttl"},
            None,
            chat_test.DEFAULT_DATASET,
        )

        self.assertIn(str(chat_test.DEFAULT_DATASET.resolve()), prompt)

    def test_sdk_error_stops_questions_and_writes_report(self):
        import tempfile

        session = MagicMock()
        session.__aenter__ = AsyncMock(return_value=session)
        session.__aexit__ = AsyncMock(return_value=False)
        response = SimpleNamespace(data={"content": "First answer"})

        async def send(prompt, **kwargs):
            callback = session.on.call_args.args[0]
            callback(SimpleNamespace(type="assistant.usage", data={"inputTokens": 100, "outputTokens": 20}))
            if prompt == "First question":
                return response
            callback(SimpleNamespace(type="assistant.message", data={"content": "Partial answer"}))
            callback(SimpleNamespace(
                type="tool.execution_start",
                data={"tool_call_id": "call-1", "tool_name": "rdfglance-search"},
            ))
            raise RuntimeError("Token limit exceeded <limit>")

        session.send_and_wait = AsyncMock(side_effect=send)
        client = MagicMock()
        client.__aenter__ = AsyncMock(return_value=client)
        client.__aexit__ = AsyncMock(return_value=False)
        client.create_session = AsyncMock(return_value=session)
        copilot = SimpleNamespace(
            CopilotClient=MagicMock(return_value=client),
            RuntimeConnection=SimpleNamespace(for_default=lambda: None),
        )
        copilot_session = SimpleNamespace(PermissionHandler=SimpleNamespace(approve_all=object()))

        with tempfile.TemporaryDirectory() as directory:
            report = chat_test.HtmlReport(Path(directory) / "index.html", SCRIPT, [])
            with patch.dict("sys.modules", {"copilot": copilot, "copilot.session": copilot_session}):
                asyncio.run(chat_test.run_chat(
                    [{"user": prompt} for prompt in ["First question", "Second question", "Third question"]],
                    chat_test.DEFAULT_EXECUTABLE,
                    chat_test.DEFAULT_DATASET,
                    10,
                    None,
                    report,
                ))

            session_options = client.create_session.await_args.kwargs
            self.assertEqual(
                session_options["skills"]["directories"],
                [str(chat_test.ROOT / ".github" / "skills")],
            )
            self.assertIn(
                "RDFGlance skill and its reference files",
                session_options["system_message"]["content"],
            )
            document = report.path.read_text(encoding="utf-8")
            self.assertEqual(session.send_and_wait.await_count, 2)
            self.assertEqual(report.status, "Failed")
            self.assertEqual([step["status"] for step in report.steps], ["Passed", "Failed"])
            self.assertIn("First answer", document)
            self.assertIn("Partial answer", document)
            self.assertIn("rdfglance-search", document)
            self.assertEqual(report.steps[0]["token_usage"], {"input": 100, "output": 20})
            self.assertEqual(report.steps[1]["token_usage"], {"input": 100, "output": 20})
            self.assertIn("RuntimeError: Token limit exceeded &lt;limit&gt;", document)
            self.assertGreater(document.index('<section id="error">'), document.index('id="step-2"'))

    def test_main_returns_failure_and_preserves_report_error(self):
        import tempfile

        async def fail_chat(*args):
            report = args[-1]
            report.status = "Failed"
            report.error = "Chat step 2: RuntimeError: Token limit exceeded"

        with tempfile.TemporaryDirectory() as directory:
            report_path = Path(directory) / "index.html"
            with (
                patch.object(chat_test.sys, "argv", [
                    str(SCRIPT), "--executable", str(SCRIPT), "--report", str(report_path),
                ]),
                patch.object(chat_test, "load_chat_test", return_value=[{"user": "Question"}]),
                patch.object(chat_test, "run_chat", side_effect=fail_chat),
                redirect_stderr(StringIO()),
            ):
                self.assertEqual(chat_test.main(), 1)

            document = report_path.read_text(encoding="utf-8")
            self.assertIn("Token limit exceeded", document)
            self.assertIn('<p class="status">Failed</p>', document)


if __name__ == "__main__":
    unittest.main()
