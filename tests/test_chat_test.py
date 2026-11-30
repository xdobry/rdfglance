from contextlib import redirect_stdout
import importlib.util
from io import StringIO
from pathlib import Path
from types import SimpleNamespace
import unittest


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

        self.assertEqual(len(steps), 42)
        self.assertEqual(steps[0]["user"], "Load the Star Wars dataset. What is this dataset about?")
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


if __name__ == "__main__":
    unittest.main()
